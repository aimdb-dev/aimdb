//! `aimdb mcp install`: register `aimdb mcp` with Claude.
//!
//! | Flag | File | Shape |
//! |---|---|---|
//! | `--claude` | Claude Desktop: `~/Library/Application Support/Claude/claude_desktop_config.json` (macOS), `$XDG_CONFIG_HOME/Claude/claude_desktop_config.json` (Linux), `%APPDATA%\Claude\claude_desktop_config.json` (Windows) | `{"mcpServers": {"aimdb": {"command", "args"}}}` |
//! | `--claude-code` | `.mcp.json` in the current directory (Claude Code, project scope) | `{"mcpServers": {"aimdb": {"type": "stdio", "command", "args"}}}` |
//!
//! Other MCP clients are configured by hand (see the README).
//!
//! The entry runs the given executable (normally the running `aimdb`) with
//! `mcp` and the server flags. Other servers and settings in the file are
//! kept; a file that is not a JSON object is left alone and reported. The
//! file is rewritten as pretty-printed JSON with keys in sorted order; key
//! order carries no meaning in either file.
//!
//! - `--dry-run` prints the destination and the `aimdb` entry only, never the
//!   rest of the file: other servers' entries can hold tokens (`env`,
//!   `headers`), and the output may end up in logs.
//! - The new file is written next to the file it replaces and renamed over
//!   it, so an interrupted or failed write leaves the old config in place.
//!   The old file's permissions are kept. A symlinked config stays a
//!   symlink: the file at the end of the link is written, even if it does
//!   not exist yet, and a link whose target directory is missing is an
//!   error that changes nothing.

use std::io::Write;
use std::path::{Path, PathBuf};

use serde_json::{json, Map, Value};

use crate::serve::McpArgs;

/// The server name written to client configs.
pub const SERVER_NAME: &str = "aimdb";

/// Symlinks followed before giving up, as a loop guard.
const MAX_SYMLINKS: usize = 40;

/// A client `install` can write the config of.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Client {
    /// Claude Desktop.
    ClaudeDesktop,
    /// Claude Code, project scope (`.mcp.json`).
    ClaudeCode,
}

/// Flags of `aimdb mcp install`.
///
/// At least one client flag is required; `--dry-run` and `--path` alone are
/// not enough.
#[derive(Debug, Clone, clap::Args)]
#[group(skip)]
#[command(group = clap::ArgGroup::new("client").required(true).multiple(true))]
pub struct InstallArgs {
    /// Claude Desktop (user config file).
    #[arg(long, group = "client")]
    pub claude: bool,
    /// Claude Code (`.mcp.json` in the current directory).
    #[arg(long, group = "client")]
    pub claude_code: bool,
    /// Print the destination and the `aimdb` entry, write nothing.
    #[arg(long)]
    pub dry_run: bool,
    /// Write to this file instead of the client's default (one client only).
    #[arg(long, value_name = "FILE")]
    pub path: Option<PathBuf>,
}

impl InstallArgs {
    /// The clients selected.
    pub fn clients(&self) -> Vec<Client> {
        let mut v = Vec::new();
        if self.claude {
            v.push(Client::ClaudeDesktop);
        }
        if self.claude_code {
            v.push(Client::ClaudeCode);
        }
        v
    }
}

impl Client {
    /// The client's config file, by default.
    pub fn default_path(self) -> Option<PathBuf> {
        match self {
            Client::ClaudeDesktop => {
                claude_desktop_dir().map(|d| d.join("claude_desktop_config.json"))
            }
            Client::ClaudeCode => Some(PathBuf::from(".mcp.json")),
        }
    }

    /// Name for messages.
    pub fn label(self) -> &'static str {
        match self {
            Client::ClaudeDesktop => "Claude Desktop",
            Client::ClaudeCode => "Claude Code",
        }
    }

    /// The top-level key holding the client's servers.
    pub fn servers_key(self) -> &'static str {
        "mcpServers"
    }

    /// The server entry for this client.
    pub fn entry(self, command: &Path, args: &[String]) -> Value {
        let command = command.to_string_lossy();
        match self {
            Client::ClaudeDesktop => json!({ "command": command, "args": args }),
            Client::ClaudeCode => json!({ "type": "stdio", "command": command, "args": args }),
        }
    }
}

fn claude_desktop_dir() -> Option<PathBuf> {
    let var = |k: &str| {
        std::env::var_os(k)
            .filter(|v| !v.is_empty())
            .map(PathBuf::from)
    };
    if cfg!(target_os = "macos") {
        var("HOME").map(|h| h.join("Library/Application Support/Claude"))
    } else if cfg!(windows) {
        var("APPDATA").map(|a| a.join("Claude"))
    } else {
        var("XDG_CONFIG_HOME")
            .or_else(|| var("HOME").map(|h| h.join(".config")))
            .map(|c| c.join("Claude"))
    }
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

/// Merge the `aimdb` entry into the config text `existing` (empty or absent
/// for a new file). Returns the new text and whether an entry was replaced.
pub fn merge(
    client: Client,
    existing: Option<&str>,
    entry: Value,
) -> Result<(String, bool), String> {
    let mut root = match existing.map(str::trim) {
        None | Some("") => Value::Object(Map::new()),
        Some(text) => {
            serde_json::from_str::<Value>(text).map_err(|e| format!("not valid JSON: {e}"))?
        }
    };
    let obj = root.as_object_mut().ok_or("not a JSON object")?;
    let servers = obj
        .entry(client.servers_key())
        .or_insert_with(|| Value::Object(Map::new()))
        .as_object_mut()
        .ok_or_else(|| format!("`{}` is not an object", client.servers_key()))?;
    let replaced = servers.insert(SERVER_NAME.to_string(), entry).is_some();
    let mut text = serde_json::to_string_pretty(&root).map_err(|e| e.to_string())?;
    text.push('\n');
    Ok((text, replaced))
}

/// Run `install`: for each client, write (or with `dry_run`, print) the
/// entry running `command` with `server`'s flags. Returns one line per
/// client for the user.
pub fn install(
    opts: &InstallArgs,
    command: &Path,
    server: &McpArgs,
) -> Result<Vec<String>, String> {
    let clients = opts.clients();
    if opts.path.is_some() && clients.len() != 1 {
        return Err("--path needs exactly one client".into());
    }
    let args = server_args(server);
    let mut out = Vec::new();
    for client in clients {
        let path = match (&opts.path, client.default_path()) {
            (Some(p), _) => p.clone(),
            (None, Some(p)) => p,
            (None, None) => {
                return Err(format!(
                    "no config location for {}; pass --path",
                    client.label()
                ))
            }
        };
        let existing = match std::fs::read_to_string(&path) {
            Ok(t) => Some(t),
            Err(e) if e.kind() == std::io::ErrorKind::NotFound => None,
            Err(e) => return Err(format!("{}: {e}", path.display())),
        };
        let entry = client.entry(command, &args);
        let (text, replaced) = merge(client, existing.as_deref(), entry.clone())
            .map_err(|e| format!("{}: {e}; not changed", path.display()))?;
        if opts.dry_run {
            out.push(dry_run_report(client, &path, replaced, &entry));
            continue;
        }
        if let Some(dir) = path.parent().filter(|d| !d.as_os_str().is_empty()) {
            std::fs::create_dir_all(dir).map_err(|e| format!("{}: {e}", dir.display()))?;
        }
        write_atomic(&path, &text).map_err(|e| format!("{}: {e}; not changed", path.display()))?;
        out.push(format!(
            "{} {} `{SERVER_NAME}` in {}; restart {} to load it",
            if replaced { "updated" } else { "added" },
            client.label(),
            path.display(),
            client.label()
        ));
    }
    Ok(out)
}

/// What `--dry-run` prints: the destination and the `aimdb` entry only.
fn dry_run_report(client: Client, path: &Path, replaced: bool, entry: &Value) -> String {
    let shown = json!({ client.servers_key(): { SERVER_NAME: entry } });
    let shown = serde_json::to_string_pretty(&shown).unwrap_or_else(|_| entry.to_string());
    format!(
        "{}: would {} `{SERVER_NAME}` in {} (other entries unchanged, not shown):\n{shown}",
        client.label(),
        if replaced { "update" } else { "add" },
        path.display(),
    )
}

/// Replace `path` with `text` without a moment where the file is truncated:
/// write a temporary file next to the file being replaced, flush it to disk,
/// give it the old file's permissions, and rename it over that file.
///
/// A symlink is never replaced: the file at the end of the link chain is
/// written instead, whether or not it exists yet (see [`resolve_target`]).
fn write_atomic(path: &Path, text: &str) -> std::io::Result<()> {
    let target = resolve_target(path)?;
    let dir = match target.parent() {
        Some(d) if !d.as_os_str().is_empty() => d,
        _ => Path::new("."),
    };
    let permissions = match std::fs::metadata(&target) {
        Ok(m) => Some(m.permissions()),
        Err(e) if e.kind() == std::io::ErrorKind::NotFound => None,
        Err(e) => return Err(e),
    };
    // Fails, changing nothing, when the target's directory does not exist.
    let mut tmp = tempfile::NamedTempFile::new_in(dir)?;
    tmp.write_all(text.as_bytes())?;
    tmp.as_file().sync_all()?;
    if let Some(permissions) = permissions {
        tmp.as_file().set_permissions(permissions)?;
    }
    tmp.persist(&target).map_err(|e| e.error)?;
    Ok(())
}

/// The file a write to `path` must replace: `path` itself, or, when `path`
/// is a symlink, the path the chain of links ends at. That last path may not
/// exist yet (a dangling link to a file a dotfiles setup has not created);
/// it is still returned, so the link is kept and its target is created.
fn resolve_target(path: &Path) -> std::io::Result<PathBuf> {
    let mut current = path.to_path_buf();
    for _ in 0..MAX_SYMLINKS {
        match std::fs::symlink_metadata(&current) {
            Ok(m) if m.file_type().is_symlink() => {
                let next = std::fs::read_link(&current)?;
                current = match current.parent() {
                    Some(dir) if next.is_relative() => dir.join(next),
                    _ => next,
                };
            }
            Ok(_) => return Ok(current),
            Err(e) if e.kind() == std::io::ErrorKind::NotFound => return Ok(current),
            Err(e) => return Err(e),
        }
    }
    Err(std::io::Error::other(format!(
        "{}: more than {MAX_SYMLINKS} symbolic links",
        path.display()
    )))
}

#[cfg(test)]
mod tests {
    use super::*;

    fn opts(claude_code: bool, dry_run: bool, path: &Path) -> InstallArgs {
        InstallArgs {
            claude: !claude_code,
            claude_code,
            dry_run,
            path: Some(path.to_path_buf()),
        }
    }

    #[test]
    fn merge_keeps_other_servers() {
        let existing = r#"{"mcpServers": {"other": {"command": "x"}}, "theme": "dark"}"#;
        let entry = Client::ClaudeDesktop.entry(Path::new("/bin/aimdb"), &["mcp".into()]);
        let (text, replaced) = merge(Client::ClaudeDesktop, Some(existing), entry).unwrap();
        let v: Value = serde_json::from_str(&text).unwrap();
        assert!(!replaced);
        assert_eq!(v["mcpServers"]["other"]["command"], "x");
        assert_eq!(v["mcpServers"]["aimdb"]["command"], "/bin/aimdb");
        assert_eq!(v["mcpServers"]["aimdb"]["args"], json!(["mcp"]));
        assert!(v["mcpServers"]["aimdb"].get("type").is_none());
        assert_eq!(v["theme"], "dark");
    }

    #[test]
    fn claude_code_uses_stdio() {
        let entry = Client::ClaudeCode.entry(Path::new("aimdb"), &["mcp".into()]);
        let (text, _) = merge(Client::ClaudeCode, None, entry).unwrap();
        let v: Value = serde_json::from_str(&text).unwrap();
        assert_eq!(v["mcpServers"]["aimdb"]["type"], "stdio");
        assert_eq!(v["mcpServers"]["aimdb"]["args"], json!(["mcp"]));
    }

    #[derive(Debug, clap::Parser)]
    struct Cli {
        #[command(flatten)]
        install: InstallArgs,
    }

    #[test]
    fn a_client_flag_is_required() {
        use clap::Parser;
        assert!(Cli::try_parse_from(["install", "--dry-run"]).is_err());
        assert!(Cli::try_parse_from(["install", "--path", "x.json"]).is_err());
        assert!(Cli::try_parse_from(["install", "--vscode"]).is_err());
        let cli = Cli::try_parse_from(["install", "--claude-code", "--dry-run"]).unwrap();
        assert_eq!(cli.install.clients(), vec![Client::ClaudeCode]);
        let cli = Cli::try_parse_from(["install", "--claude", "--claude-code"]).unwrap();
        assert_eq!(
            cli.install.clients(),
            vec![Client::ClaudeDesktop, Client::ClaudeCode]
        );
    }

    #[test]
    fn dry_run_shows_only_the_aimdb_entry() {
        let dir = tempfile::tempdir().unwrap();
        let path = dir.path().join(".mcp.json");
        let original = r#"{"mcpServers": {"github-server": {"command": "x", "env": {"API_TOKEN": "secret-123"}, "headers": {"Authorization": "Bearer hidden-456"}}}}"#;
        std::fs::write(&path, original).unwrap();
        let out = install(
            &opts(true, true, &path),
            Path::new("/usr/bin/aimdb"),
            &McpArgs::default(),
        )
        .unwrap();
        let out = out.join("\n");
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
        let err = install(
            &opts(true, false, &path),
            Path::new("aimdb"),
            &McpArgs::default(),
        )
        .unwrap_err();
        assert!(err.contains("not changed"), "{err}");
        assert_eq!(std::fs::read_to_string(&path).unwrap(), "{oops");
        let leftovers: Vec<_> = std::fs::read_dir(dir.path()).unwrap().collect();
        assert_eq!(leftovers.len(), 1, "temporary files left behind");
    }

    #[test]
    fn write_replaces_atomically_and_keeps_permissions() {
        let dir = tempfile::tempdir().unwrap();
        let path = dir.path().join("cfg.json");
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

    #[cfg(unix)]
    fn assert_is_link_to(link: &Path, target: &Path) {
        let meta = std::fs::symlink_metadata(link).unwrap();
        assert!(
            meta.file_type().is_symlink(),
            "{} is no longer a link",
            link.display()
        );
        assert_eq!(std::fs::read_link(link).unwrap(), target);
    }

    #[cfg(unix)]
    #[test]
    fn write_through_a_symlink_keeps_the_link() {
        let dir = tempfile::tempdir().unwrap();
        let real = dir.path().join("real.json");
        let link = dir.path().join("link.json");
        std::fs::write(&real, "{}").unwrap();
        std::os::unix::fs::symlink(&real, &link).unwrap();
        write_atomic(&link, "{\"b\": 2}\n").unwrap();
        assert_is_link_to(&link, &real);
        assert_eq!(std::fs::read_to_string(&real).unwrap(), "{\"b\": 2}\n");
    }

    /// A link to a file that does not exist yet (dotfiles managed elsewhere):
    /// the link stays and its target is created, also through a relative link
    /// and a chain of two links.
    #[cfg(unix)]
    #[test]
    fn write_through_a_dangling_symlink_creates_the_target() {
        let dir = tempfile::tempdir().unwrap();
        let dotfiles = dir.path().join("dotfiles");
        std::fs::create_dir(&dotfiles).unwrap();
        let real = dotfiles.join("mcp.json");
        let middle = dir.path().join("middle.json");
        let link = dir.path().join(".mcp.json");
        std::os::unix::fs::symlink("dotfiles/mcp.json", &middle).unwrap();
        std::os::unix::fs::symlink(&middle, &link).unwrap();

        let msg = install(
            &opts(true, false, &link),
            Path::new("/usr/bin/aimdb"),
            &McpArgs::default(),
        )
        .unwrap();
        assert!(msg[0].starts_with("added"), "{msg:?}");
        assert_is_link_to(&link, &middle);
        assert_is_link_to(&middle, Path::new("dotfiles/mcp.json"));
        let v: Value = serde_json::from_str(&std::fs::read_to_string(&real).unwrap()).unwrap();
        assert_eq!(v["mcpServers"]["aimdb"]["command"], "/usr/bin/aimdb");
    }

    /// A dangling link whose target directory is missing: an error, and the
    /// link is left exactly as it was.
    #[cfg(unix)]
    #[test]
    fn dangling_symlink_to_a_missing_directory_is_an_error() {
        let dir = tempfile::tempdir().unwrap();
        let target = dir.path().join("missing-dir/mcp.json");
        let link = dir.path().join(".mcp.json");
        std::os::unix::fs::symlink(&target, &link).unwrap();
        let err = install(
            &opts(true, false, &link),
            Path::new("aimdb"),
            &McpArgs::default(),
        )
        .unwrap_err();
        assert!(err.contains("not changed"), "{err}");
        assert_is_link_to(&link, &target);
        assert!(!target.exists());
    }

    #[cfg(unix)]
    #[test]
    fn symlink_loop_is_an_error() {
        let dir = tempfile::tempdir().unwrap();
        let a = dir.path().join("a.json");
        let b = dir.path().join("b.json");
        std::os::unix::fs::symlink(&b, &a).unwrap();
        std::os::unix::fs::symlink(&a, &b).unwrap();
        assert!(write_atomic(&a, "{}").is_err());
        assert_is_link_to(&a, &b);
        assert_is_link_to(&b, &a);
    }

    #[test]
    fn refuses_invalid_json() {
        let e = Client::ClaudeCode.entry(Path::new("aimdb"), &[]);
        assert!(merge(Client::ClaudeCode, Some("{oops"), e.clone()).is_err());
        assert!(merge(Client::ClaudeCode, Some("[]"), e).is_err());
    }

    #[test]
    fn writes_and_replaces() {
        let dir = tempfile::tempdir().unwrap();
        let path = dir.path().join("sub/claude_desktop_config.json");
        let server = McpArgs {
            allow_writes: true,
            ..Default::default()
        };
        let o = opts(false, false, &path);
        let msg = install(&o, Path::new("/usr/bin/aimdb"), &server).unwrap();
        assert!(msg[0].starts_with("added"));
        let msg = install(&o, Path::new("/usr/bin/aimdb"), &server).unwrap();
        assert!(msg[0].starts_with("updated"));
        let v: Value = serde_json::from_str(&std::fs::read_to_string(&path).unwrap()).unwrap();
        assert_eq!(
            v["mcpServers"]["aimdb"]["args"],
            json!(["mcp", "--allow-writes"])
        );
    }
}
