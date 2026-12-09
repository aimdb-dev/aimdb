//! `aimdb mcp`: serves MCP over stdio; `mcp install` writes Claude Code's `.mcp.json`.

use std::io::Write;
use std::process::{Command, Stdio};

const AIMDB: &str = env!("CARGO_BIN_EXE_aimdb");

#[test]
fn mcp_answers_initialize_on_stdio() {
    let mut child = Command::new(AIMDB)
        .arg("mcp")
        .stdin(Stdio::piped())
        .stdout(Stdio::piped())
        .stderr(Stdio::null())
        .spawn()
        .unwrap();
    child
        .stdin
        .take()
        .unwrap()
        .write_all(
            br#"{"jsonrpc":"2.0","id":1,"method":"initialize","params":{"protocolVersion":"2025-06-18","capabilities":{},"clientInfo":{"name":"t","version":"1"}}}
"#,
        )
        .unwrap();
    let out = child.wait_with_output().unwrap();
    let text = String::from_utf8(out.stdout).unwrap();
    let reply = text
        .lines()
        .map(|l| serde_json::from_str::<serde_json::Value>(l).unwrap())
        .find(|v| v["id"] == 1)
        .expect("initialize reply");
    assert_eq!(reply["result"]["protocolVersion"], "2025-06-18");
}

#[test]
fn mcp_install_writes_claude_code_config() {
    let dir = tempfile::tempdir().unwrap();
    let path = dir.path().join(".mcp.json");
    let out = Command::new(AIMDB)
        .args([
            "mcp",
            "--allow-writes",
            "install",
            "--claude-code",
            "--path",
        ])
        .arg(&path)
        .output()
        .unwrap();
    assert!(
        out.status.success(),
        "{}",
        String::from_utf8_lossy(&out.stderr)
    );
    let v: serde_json::Value =
        serde_json::from_str(&std::fs::read_to_string(&path).unwrap()).unwrap();
    let entry = &v["mcpServers"]["aimdb"];
    assert_eq!(entry["type"], "stdio");
    assert_eq!(entry["args"], serde_json::json!(["mcp", "--allow-writes"]));
    assert!(entry["command"].as_str().unwrap().ends_with("aimdb"));
}

#[test]
fn mcp_install_needs_claude_code() {
    for args in [
        &["mcp", "install"][..],
        &["mcp", "install", "--claude"],
        &["mcp", "install", "--dry-run"],
    ] {
        let out = Command::new(AIMDB).args(args).output().unwrap();
        assert!(!out.status.success(), "{args:?} was accepted");
    }
}

/// The installing shell's AIMDB_CONNECT is not written into the client
/// config; an explicit --connect is.
#[test]
fn mcp_install_writes_only_an_explicit_connect() {
    let dir = tempfile::tempdir().unwrap();
    let path = dir.path().join(".mcp.json");
    let install = |extra: &[&str]| {
        let out = Command::new(AIMDB)
            .env("AIMDB_CONNECT", "unix:///tmp/staging.sock")
            .args(extra)
            .args(["mcp", "install", "--claude-code", "--path"])
            .arg(&path)
            .output()
            .unwrap();
        assert!(
            out.status.success(),
            "{}",
            String::from_utf8_lossy(&out.stderr)
        );
        let v: serde_json::Value =
            serde_json::from_str(&std::fs::read_to_string(&path).unwrap()).unwrap();
        v["mcpServers"]["aimdb"]["args"].clone()
    };
    assert_eq!(install(&[]), serde_json::json!(["mcp"]));
    assert_eq!(
        install(&["--connect", "unix:///tmp/prod.sock"]),
        serde_json::json!(["mcp", "--connect", "unix:///tmp/prod.sock"])
    );
}

/// `--dry-run` prints the `aimdb` entry only, not other servers' settings.
#[test]
fn mcp_install_dry_run_hides_other_servers() {
    let dir = tempfile::tempdir().unwrap();
    let path = dir.path().join(".mcp.json");
    let original =
        r#"{"mcpServers": {"github-server": {"command": "x", "env": {"TOKEN": "secret-123"}}}}"#;
    std::fs::write(&path, original).unwrap();
    let out = Command::new(AIMDB)
        .args(["mcp", "install", "--claude-code", "--dry-run", "--path"])
        .arg(&path)
        .output()
        .unwrap();
    assert!(out.status.success());
    let stdout = String::from_utf8(out.stdout).unwrap();
    assert!(stdout.contains("\"aimdb\""), "{stdout}");
    assert!(!stdout.contains("secret-123"), "{stdout}");
    assert!(!stdout.contains("github-server"), "{stdout}");
    assert_eq!(std::fs::read_to_string(&path).unwrap(), original);
}
