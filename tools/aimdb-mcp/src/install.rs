//! `aimdb mcp install --claude-code`: register `aimdb mcp` with Claude Code.
//!
//! Writes an `aimdb` entry to `.mcp.json` in the current directory (Claude
//! Code, project scope), or to the file given with `--path`:
//!
//! ```json
//! {"mcpServers": {"aimdb": {"type": "stdio", "command": "/path/to/aimdb", "args": ["mcp"]}}}
//! ```
//!
//! The entry runs the given executable (normally the running `aimdb`) with
//! `mcp` and the server flags. Other clients are configured by hand (see the
//! README).
//!
//! - Other servers and settings in the file are kept; a file that is not a
//!   JSON object is left alone and reported. The file is rewritten as
//!   pretty-printed JSON with keys in sorted order, which carries no meaning
//!   in `.mcp.json`.
//! - `--dry-run` prints the destination and the `aimdb` entry only, never the
//!   rest of the file: other servers' entries can hold tokens (`env`,
//!   `headers`), and the output may end up in logs.
//! - The new file is written next to the old one and renamed over it, so an
//!   interrupted or failed write leaves the old config in place. The old
//!   file's permissions are kept; a new file gets the usual mode (`0o666`
//!   less the umask).
//! - A symbolic link is refused and left unchanged: renaming over it would
//!   replace the link with a regular file.

use std::io::Write;
use std::path::{Path, PathBuf};

use serde_json::{json, Map, Value};

use crate::serve::McpArgs;

/// The server name written to the config.
pub const SERVER_NAME: &str = "aimdb";

/// The key holding the servers in `.mcp.json`.
const SERVERS_KEY: &str = "mcpServers";

/// Flags of `aimdb mcp install`.
#[derive(Debug, Clone, clap::Args)]
pub struct InstallArgs {
    /// Claude Code: `.mcp.json` in the current directory (project scope).
    #[arg(long, required = true)]
    pub claude_code: bool,
    /// Print the destination and the `aimdb` entry, write nothing.
    #[arg(long)]
    pub dry_run: bool,
    /// Write to this file instead of `.mcp.json` in the current directory.
    #[arg(long, value_name = "FILE")]
    pub path: Option<PathBuf>,
}

/// The arguments after the executable: `mcp` and the server flags.
pub fn server_args(args: &McpArgs) -> Vec<String> {
    let mut v = vec!["mcp".to_string()];
    if args.public {
        v.push("--public".into());
    }
    if args.allow_writes {
        v.push("--allow-writes".into());
    }
    if let Some(c) = &args.connect {
        v.push("--connect".into());
        v.push(c.clone());
    }
    v
}

/// The `aimdb` server entry: run `command` with `args` over stdio.
pub fn entry(command: &Path, args: &[String]) -> Value {
    json!({ "type": "stdio", "command": command.to_string_lossy(), "args": args })
}

/// Merge the `aimdb` entry into the config text `existing` (empty or absent
/// for a new file). Returns the new text and whether an entry was replaced.
pub fn merge(existing: Option<&str>, entry: Value) -> Result<(String, bool), String> {
    let mut root = match existing.map(str::trim) {
        None | Some("") => Value::Object(Map::new()),
        Some(text) => {
            serde_json::from_str::<Value>(text).map_err(|e| format!("not valid JSON: {e}"))?
        }
    };
    let obj = root.as_object_mut().ok_or("not a JSON object")?;
    let servers = obj
        .entry(SERVERS_KEY)
        .or_insert_with(|| Value::Object(Map::new()))
        .as_object_mut()
        .ok_or_else(|| format!("`{SERVERS_KEY}` is not an object"))?;
    let replaced = servers.insert(SERVER_NAME.to_string(), entry).is_some();
    let mut text = serde_json::to_string_pretty(&root).map_err(|e| e.to_string())?;
    text.push('\n');
    Ok((text, replaced))
}

/// Run `install`: write (or with `dry_run`, print) the entry running
/// `command` with `server`'s flags. Returns the message for the user.
pub fn install(opts: &InstallArgs, command: &Path, server: &McpArgs) -> Result<String, String> {
    let path = opts
        .path
        .clone()
        .unwrap_or_else(|| PathBuf::from(".mcp.json"));
    let not_changed = |e: &dyn std::fmt::Display| format!("{}: {e}; not changed", path.display());

    if is_symlink(&path).map_err(|e| not_changed(&e))? {
        return Err(not_changed(
            &"is a symbolic link. Pass --path with the file it points to, \
              or add the entry there by hand",
        ));
    }
    let existing = match std::fs::read_to_string(&path) {
        Ok(t) => Some(t),
        Err(e) if e.kind() == std::io::ErrorKind::NotFound => None,
        Err(e) => return Err(not_changed(&e)),
    };
    let entry = entry(command, &server_args(server));
    let (text, replaced) =
        merge(existing.as_deref(), entry.clone()).map_err(|e| not_changed(&e))?;

    if opts.dry_run {
        let shown = json!({ SERVERS_KEY: { SERVER_NAME: entry } });
        let shown = serde_json::to_string_pretty(&shown).map_err(|e| e.to_string())?;
        return Ok(format!(
            "would {} `{SERVER_NAME}` in {} (other entries unchanged, not shown):\n{shown}",
            if replaced { "update" } else { "add" },
            path.display(),
        ));
    }
    if let Some(dir) = path.parent().filter(|d| !d.as_os_str().is_empty()) {
        std::fs::create_dir_all(dir).map_err(|e| format!("{}: {e}", dir.display()))?;
    }
    write_atomic(&path, &text).map_err(|e| not_changed(&e))?;
    Ok(format!(
        "{} `{SERVER_NAME}` in {}; restart Claude Code to load it",
        if replaced { "updated" } else { "added" },
        path.display(),
    ))
}

fn is_symlink(path: &Path) -> std::io::Result<bool> {
    match std::fs::symlink_metadata(path) {
        Ok(m) => Ok(m.file_type().is_symlink()),
        Err(e) if e.kind() == std::io::ErrorKind::NotFound => Ok(false),
        Err(e) => Err(e),
    }
}

/// Replace `path` with `text` without a moment where the file is truncated:
/// write a temporary file in the same directory, flush it to disk, give it
/// the old file's permissions, and rename it over the old file.
///
/// A new file gets the mode any newly written file gets (`0o666` less the
/// umask), not the owner-only mode temporary files are created with.
fn write_atomic(path: &Path, text: &str) -> std::io::Result<()> {
    let dir = match path.parent() {
        Some(d) if !d.as_os_str().is_empty() => d,
        _ => Path::new("."),
    };
    let permissions = match std::fs::metadata(path) {
        Ok(m) => Some(m.permissions()),
        Err(e) if e.kind() == std::io::ErrorKind::NotFound => None,
        Err(e) => return Err(e),
    };
    #[cfg_attr(not(unix), allow(unused_mut))]
    let mut builder = tempfile::Builder::new();
    #[cfg(unix)]
    {
        use std::os::unix::fs::PermissionsExt;
        // Passed to open(2), so the umask applies, as for std::fs::write.
        builder.permissions(std::fs::Permissions::from_mode(0o666));
    }
    let mut tmp = builder.tempfile_in(dir)?;
    tmp.write_all(text.as_bytes())?;
    tmp.as_file().sync_all()?;
    if let Some(permissions) = permissions {
        tmp.as_file().set_permissions(permissions)?;
    }
    tmp.persist(path).map_err(|e| e.error)?;
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;

    fn opts(dry_run: bool, path: &Path) -> InstallArgs {
        InstallArgs {
            claude_code: true,
            dry_run,
            path: Some(path.to_path_buf()),
        }
    }

    #[test]
    fn merge_keeps_other_servers() {
        let existing = r#"{"mcpServers": {"other": {"command": "x"}}, "theme": "dark"}"#;
        let (text, replaced) = merge(
            Some(existing),
            entry(Path::new("/bin/aimdb"), &["mcp".into()]),
        )
        .unwrap();
        let v: Value = serde_json::from_str(&text).unwrap();
        assert!(!replaced);
        assert_eq!(v["mcpServers"]["other"]["command"], "x");
        assert_eq!(v["mcpServers"]["aimdb"]["type"], "stdio");
        assert_eq!(v["mcpServers"]["aimdb"]["command"], "/bin/aimdb");
        assert_eq!(v["mcpServers"]["aimdb"]["args"], json!(["mcp"]));
        assert_eq!(v["theme"], "dark");
    }

    #[test]
    fn refuses_invalid_json() {
        let e = entry(Path::new("aimdb"), &[]);
        assert!(merge(Some("{oops"), e.clone()).is_err());
        assert!(merge(Some("[]"), e.clone()).is_err());
        assert!(merge(Some(r#"{"mcpServers": []}"#), e).is_err());
    }

    #[derive(Debug, clap::Parser)]
    struct Cli {
        #[command(flatten)]
        install: InstallArgs,
    }

    #[test]
    fn claude_code_flag_is_required() {
        use clap::Parser;
        assert!(Cli::try_parse_from(["install"]).is_err());
        assert!(Cli::try_parse_from(["install", "--dry-run"]).is_err());
        assert!(Cli::try_parse_from(["install", "--claude"]).is_err());
        assert!(Cli::try_parse_from(["install", "--claude-code", "--dry-run"]).is_ok());
    }

    #[test]
    fn writes_and_replaces() {
        let dir = tempfile::tempdir().unwrap();
        let path = dir.path().join("sub/.mcp.json");
        let server = McpArgs {
            allow_writes: true,
            ..Default::default()
        };
        let msg = install(&opts(false, &path), Path::new("/usr/bin/aimdb"), &server).unwrap();
        assert!(msg.starts_with("added"), "{msg}");
        let msg = install(&opts(false, &path), Path::new("/usr/bin/aimdb"), &server).unwrap();
        assert!(msg.starts_with("updated"), "{msg}");
        let v: Value = serde_json::from_str(&std::fs::read_to_string(&path).unwrap()).unwrap();
        assert_eq!(
            v["mcpServers"]["aimdb"]["args"],
            json!(["mcp", "--allow-writes"])
        );
    }

    #[test]
    fn dry_run_shows_only_the_aimdb_entry() {
        let dir = tempfile::tempdir().unwrap();
        let path = dir.path().join(".mcp.json");
        let original = r#"{"mcpServers": {"github-server": {"command": "x", "env": {"API_TOKEN": "secret-123"}, "headers": {"Authorization": "Bearer hidden-456"}}}}"#;
        std::fs::write(&path, original).unwrap();
        let out = install(
            &opts(true, &path),
            Path::new("/usr/bin/aimdb"),
            &McpArgs::default(),
        )
        .unwrap();
        assert!(out.contains("would add `aimdb`"), "{out}");
        assert!(out.contains("/usr/bin/aimdb"), "{out}");
        for leaked in ["secret-123", "hidden-456", "API_TOKEN", "github-server"] {
            assert!(!out.contains(leaked), "dry run printed {leaked}: {out}");
        }
        assert_eq!(std::fs::read_to_string(&path).unwrap(), original);
    }

    #[test]
    fn failed_merge_leaves_the_file_unchanged() {
        let dir = tempfile::tempdir().unwrap();
        let path = dir.path().join(".mcp.json");
        std::fs::write(&path, "{oops").unwrap();
        let err =
            install(&opts(false, &path), Path::new("aimdb"), &McpArgs::default()).unwrap_err();
        assert!(err.contains("not changed"), "{err}");
        assert_eq!(std::fs::read_to_string(&path).unwrap(), "{oops");
        let entries: Vec<_> = std::fs::read_dir(dir.path()).unwrap().collect();
        assert_eq!(entries.len(), 1, "temporary file left behind");
    }

    #[test]
    fn write_replaces_atomically_and_keeps_permissions() {
        let dir = tempfile::tempdir().unwrap();
        let path = dir.path().join(".mcp.json");
        std::fs::write(&path, "{}").unwrap();
        #[cfg(unix)]
        {
            use std::os::unix::fs::PermissionsExt;
            std::fs::set_permissions(&path, std::fs::Permissions::from_mode(0o640)).unwrap();
        }
        write_atomic(&path, "{\"a\": 1}\n").unwrap();
        assert_eq!(std::fs::read_to_string(&path).unwrap(), "{\"a\": 1}\n");
        #[cfg(unix)]
        {
            use std::os::unix::fs::PermissionsExt;
            let mode = std::fs::metadata(&path).unwrap().permissions().mode() & 0o777;
            assert_eq!(mode, 0o640);
        }
        let entries: Vec<_> = std::fs::read_dir(dir.path()).unwrap().collect();
        assert_eq!(entries.len(), 1, "temporary file left behind");
    }

    /// A new file gets `0o666` less the umask, like `std::fs::write`, not the
    /// owner-only mode of a temporary file.
    #[cfg(unix)]
    #[test]
    fn new_file_gets_the_umask_mode() {
        use std::os::unix::fs::PermissionsExt;
        let dir = tempfile::tempdir().unwrap();
        let reference = dir.path().join("reference");
        std::fs::write(&reference, "").unwrap();
        let path = dir.path().join(".mcp.json");
        write_atomic(&path, "{}\n").unwrap();
        let mode = |p: &Path| std::fs::metadata(p).unwrap().permissions().mode() & 0o777;
        assert_eq!(mode(&path), mode(&reference));
    }

    /// A symlink is refused, whether its target exists or not, also with
    /// `--dry-run`; the link and its target are left as they were.
    #[cfg(unix)]
    #[test]
    fn refuses_a_symlink() {
        let dir = tempfile::tempdir().unwrap();
        let real = dir.path().join("real.json");
        std::fs::write(&real, "{}").unwrap();
        let link = dir.path().join(".mcp.json");
        let dangling = dir.path().join("dangling.json");
        std::os::unix::fs::symlink(&real, &link).unwrap();
        std::os::unix::fs::symlink(dir.path().join("missing.json"), &dangling).unwrap();

        for (path, dry_run) in [(&link, false), (&link, true), (&dangling, false)] {
            let err = install(
                &opts(dry_run, path),
                Path::new("aimdb"),
                &McpArgs::default(),
            )
            .unwrap_err();
            assert!(err.contains("is a symbolic link"), "{err}");
            assert!(err.contains("not changed"), "{err}");
            assert!(std::fs::symlink_metadata(path)
                .unwrap()
                .file_type()
                .is_symlink());
        }
        assert_eq!(std::fs::read_to_string(&real).unwrap(), "{}");
        assert!(!dir.path().join("missing.json").exists());
    }
}
