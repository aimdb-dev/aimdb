//! `aimdb mcp`: serves MCP over stdio; `mcp install` writes client configs.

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
fn mcp_install_writes_vscode_config() {
    let dir = tempfile::tempdir().unwrap();
    let path = dir.path().join("mcp.json");
    let out = Command::new(AIMDB)
        .args(["mcp", "--allow-writes", "install", "--vscode", "--path"])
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
    let entry = &v["servers"]["aimdb"];
    assert_eq!(entry["type"], "stdio");
    assert_eq!(entry["args"], serde_json::json!(["mcp", "--allow-writes"]));
    assert!(entry["command"].as_str().unwrap().ends_with("aimdb"));
}

#[test]
fn mcp_install_needs_a_client() {
    let out = Command::new(AIMDB)
        .args(["mcp", "install"])
        .output()
        .unwrap();
    assert!(!out.status.success());
}
