//! `aimdb mcp install`: register `aimdb mcp` with an MCP client.
//!
//! | Flag | File | Shape |
//! |---|---|---|
//! | `--claude` | Claude Desktop: `~/Library/Application Support/Claude/claude_desktop_config.json` (macOS), `$XDG_CONFIG_HOME/Claude/claude_desktop_config.json` (Linux), `%APPDATA%\Claude\claude_desktop_config.json` (Windows) | `{"mcpServers": {"aimdb": {"command", "args"}}}` |
//! | `--claude-code` | `.mcp.json` in the current directory (Claude Code, project scope) | `{"mcpServers": {"aimdb": {"type": "stdio", "command", "args"}}}` |
//! | `--vscode` | `.vscode/mcp.json` in the current directory (workspace) | `{"servers": {"aimdb": {"type": "stdio", "command", "args"}}}` |
//! | `--opencode` | `opencode.json` in the current directory (project) | `{"mcp": {"aimdb": {"type": "local", "command": [command, args…], "enabled": true}}}` |
//!
//! The entry runs the given executable (normally the running `aimdb`) with
//! `mcp` and the server flags. Other servers in the file are kept; a file
//! that is not a JSON object is left alone and reported.
//!
//! - `--dry-run` prints the destination and the `aimdb` entry only, never the
//!   rest of the file: other servers' entries can hold tokens (`env`,
//!   `headers`), and the output may end up in logs.
//! - The new file is written next to the old one and renamed over it, so an
//!   interrupted or failed write leaves the old config in place. The old
//!   file's permissions are kept, and a symlinked config stays a symlink.

use std::io::Write;
use std::path::{Path, PathBuf};

use serde_json::{json, Map, Value};

use crate::serve::McpArgs;

/// The server name written to client configs.
pub const SERVER_NAME: &str = "aimdb";

/// An MCP client `install` can write the config of.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Client {
    /// Claude Desktop.
    ClaudeDesktop,
    /// Claude Code, project scope (`.mcp.json`).
    ClaudeCode,
    /// VS Code, workspace scope (`.vscode/mcp.json`).
    VsCode,
    /// opencode, project scope (`opencode.json`).
    OpenCode,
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
    /// VS Code (`.vscode/mcp.json` in the current directory).
    #[arg(long, group = "client")]
    pub vscode: bool,
    /// opencode (`opencode.json` in the current directory).
    #[arg(long, group = "client")]
    pub opencode: bool,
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
        if self.vscode {
            v.push(Client::VsCode);
        }
        if self.opencode {
            v.push(Client::OpenCode);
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
            Client::VsCode => Some(PathBuf::from(".vscode").join("mcp.json")),
            Client::OpenCode => Some(PathBuf::from("opencode.json")),
        }
    }

    /// Name for messages.
    pub fn label(self) -> &'static str {
        match self {
            Client::ClaudeDesktop => "Claude Desktop",
            Client::ClaudeCode => "Claude Code",
            Client::VsCode => "VS Code",
            Client::OpenCode => "opencode",
        }
    }

    /// The top-level key holding the client's servers.
    pub fn servers_key(self) -> &'static str {
        match self {
            Client::VsCode => "servers",
            Client::OpenCode => "mcp",
            Client::ClaudeDesktop | Client::ClaudeCode => "mcpServers",
        }
    }

    /// The server entry for this client.
    pub fn entry(self, command: &Path, args: &[String]) -> Value {
        let command = command.to_string_lossy();
        match self {
            Client::ClaudeDesktop => json!({ "command": command, "args": args }),
            Client::ClaudeCode | Client::VsCode => {
                json!({ "type": "stdio", "command": command, "args": args })
            }
            // opencode takes the command and its arguments as one array.
            Client::OpenCode => {
                let mut cmd = vec![Value::from(command.into_owned())];
                cmd.extend(args.iter().cloned().map(Value::from));
                json!({ "type": "local", "command": cmd, "enabled": true })
            }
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
/// write a temporary file in the same directory, flush it to disk, give it
/// the old file's permissions, and rename it over the old file. A symlink is
/// followed, so the link stays and its target is replaced.
fn write_atomic(path: &Path, text: &str) -> std::io::Result<()> {
    let target = match std::fs::canonicalize(path) {
        Ok(p) => p,
        Err(e) if e.kind() == std::io::ErrorKind::NotFound => path.to_path_buf(),
        Err(e) => return Err(e),
    };
    let dir = match target.parent() {
        Some(d) if !d.as_os_str().is_empty() => d,
        _ => Path::new("."),
    };
    let permissions = match std::fs::metadata(&target) {
        Ok(m) => Some(m.permissions()),
        Err(e) if e.kind() == std::io::ErrorKind::NotFound => None,
        Err(e) => return Err(e),
    };
    let mut tmp = tempfile::NamedTempFile::new_in(dir)?;
    tmp.write_all(text.as_bytes())?;
    tmp.as_file().sync_all()?;
    if let Some(permissions) = permissions {
        tmp.as_file().set_permissions(permissions)?;
    }
    tmp.persist(&target).map_err(|e| e.error)?;
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;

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
        assert_eq!(v["theme"], "dark");
    }

    #[test]
    fn vscode_uses_servers_and_stdio() {
        let entry = Client::VsCode.entry(Path::new("aimdb"), &["mcp".into()]);
        let (text, _) = merge(Client::VsCode, None, entry).unwrap();
        let v: Value = serde_json::from_str(&text).unwrap();
        assert_eq!(v["servers"]["aimdb"]["type"], "stdio");
    }

    #[test]
    fn opencode_uses_mcp_and_one_command_array() {
        let entry = Client::OpenCode.entry(
            Path::new("/bin/aimdb"),
            &["mcp".into(), "--allow-writes".into()],
        );
        let existing = r#"{"$schema": "https://opencode.ai/config.json", "mcp": {"other": {"type": "remote"}}}"#;
        let (text, _) = merge(Client::OpenCode, Some(existing), entry).unwrap();
        let v: Value = serde_json::from_str(&text).unwrap();
        assert_eq!(v["$schema"], "https://opencode.ai/config.json");
        assert_eq!(v["mcp"]["other"]["type"], "remote");
        assert_eq!(v["mcp"]["aimdb"]["type"], "local");
        assert_eq!(
            v["mcp"]["aimdb"]["command"],
            json!(["/bin/aimdb", "mcp", "--allow-writes"])
        );
        assert_eq!(v["mcp"]["aimdb"]["enabled"], true);
        assert!(v["mcp"]["aimdb"].get("args").is_none());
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
        let cli = Cli::try_parse_from(["install", "--opencode", "--dry-run"]).unwrap();
        assert_eq!(cli.install.clients(), vec![Client::OpenCode]);
        let cli = Cli::try_parse_from(["install", "--claude", "--vscode"]).unwrap();
        assert_eq!(
            cli.install.clients(),
            vec![Client::ClaudeDesktop, Client::VsCode]
        );
    }

    #[test]
    fn dry_run_shows_only_the_aimdb_entry() {
        let dir = tempfile::tempdir().unwrap();
        let path = dir.path().join(".mcp.json");
        let original = r#"{"mcpServers": {"github-server": {"command": "x", "env": {"API_TOKEN": "secret-123"}, "headers": {"Authorization": "Bearer hidden-456"}}}}"#;
        std::fs::write(&path, original).unwrap();
        let opts = InstallArgs {
            claude: false,
            claude_code: true,
            vscode: false,
            opencode: false,
            dry_run: true,
            path: Some(path.clone()),
        };
        let out = install(&opts, Path::new("/usr/bin/aimdb"), &McpArgs::default()).unwrap();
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
        let path = dir.path().join("mcp.json");
        std::fs::write(&path, "{oops").unwrap();
        let opts = InstallArgs {
            claude: false,
            claude_code: false,
            vscode: true,
            opencode: false,
            dry_run: false,
            path: Some(path.clone()),
        };
        let err = install(&opts, Path::new("aimdb"), &McpArgs::default()).unwrap_err();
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
    #[test]
    fn write_through_a_symlink_keeps_the_link() {
        let dir = tempfile::tempdir().unwrap();
        let real = dir.path().join("real.json");
        let link = dir.path().join("link.json");
        std::fs::write(&real, "{}").unwrap();
        std::os::unix::fs::symlink(&real, &link).unwrap();
        write_atomic(&link, "{\"b\": 2}\n").unwrap();
        assert!(std::fs::symlink_metadata(&link)
            .unwrap()
            .file_type()
            .is_symlink());
        assert_eq!(std::fs::read_to_string(&real).unwrap(), "{\"b\": 2}\n");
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
        let path = dir.path().join("sub/mcp.json");
        let opts = InstallArgs {
            claude: false,
            claude_code: false,
            vscode: true,
            opencode: false,
            dry_run: false,
            path: Some(path.clone()),
        };
        let server = McpArgs {
            allow_writes: true,
            ..Default::default()
        };
        let msg = install(&opts, Path::new("/usr/bin/aimdb"), &server).unwrap();
        assert!(msg[0].starts_with("added"));
        let msg = install(&opts, Path::new("/usr/bin/aimdb"), &server).unwrap();
        assert!(msg[0].starts_with("updated"));
        let v: Value = serde_json::from_str(&std::fs::read_to_string(&path).unwrap()).unwrap();
        assert_eq!(
            v["servers"]["aimdb"]["args"],
            json!(["mcp", "--allow-writes"])
        );
    }
}
