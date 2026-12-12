//! The `aimdb` binary's exit code per failure class (issue #334).

use std::process::Command;

fn aimdb(args: &[&str]) -> i32 {
    let output = Command::new(env!("CARGO_BIN_EXE_aimdb"))
        .args(args)
        .env_remove("AIMDB_CONNECT")
        .output()
        .expect("run aimdb");
    output.status.code().expect("aimdb exited with a code")
}

#[test]
fn unreachable_instance_exits_3() {
    let dir = tempfile::tempdir().unwrap();
    let socket = dir.path().join("missing.sock");
    let endpoint = format!("unix://{}", socket.display());
    assert_eq!(aimdb(&["--connect", &endpoint, "instance", "ping"]), 3);
}

#[test]
fn unsupported_endpoint_exits_2() {
    assert_eq!(aimdb(&["--connect", "bogus://x", "instance", "ping"]), 2);
}

#[test]
fn invalid_json_value_exits_2() {
    assert_eq!(aimdb(&["record", "set", "r", "{not json", "--dry-run"]), 2);
}

#[test]
fn clap_usage_error_exits_2() {
    assert_eq!(aimdb(&["no-such-command"]), 2);
}

#[test]
fn unreadable_history_range_exits_2() {
    // Refused before any connection is made.
    for args in [
        &["record", "history", "r", "--since", "yesterday"][..],
        &["record", "history", "r", "--since", "1h", "--until", "2h"],
        &["record", "history", "r", "--limit", "0"],
    ] {
        assert_eq!(aimdb(args), 2, "{args:?}");
    }
}

#[test]
fn watch_resource_names_remain_valid_record_keys() {
    let dir = tempfile::tempdir().unwrap();
    let socket = dir.path().join("missing.sock");
    let endpoint = socket.to_str().unwrap();
    for key in ["record", "instance"] {
        // Alone, each is an incomplete command; a record so named is still watchable.
        assert_eq!(aimdb(&["--connect", endpoint, "watch", key]), 2);
        assert_eq!(aimdb(&["--connect", endpoint, "watch", "record", key]), 3);
    }
    assert_eq!(aimdb(&["watch", "instance", endpoint, "--new"]), 2);
    assert_eq!(aimdb(&["watch", "instance", endpoint, endpoint]), 2);
    let unix = format!("unix://{endpoint}");
    assert_eq!(aimdb(&["watch", "instance", endpoint, &unix]), 2);
    let many: Vec<String> = (0..17).map(|i| format!("/tmp/aimdb-{i}.sock")).collect();
    let mut args = vec!["watch", "instance"];
    args.extend(many.iter().map(String::as_str));
    assert_eq!(aimdb(&args), 2);
}

#[cfg(unix)]
#[test]
fn watch_instance_counts_changes_after_json_baseline() {
    let dir = tempfile::tempdir().unwrap();
    let socket = dir.path().join("missing.sock");
    let endpoint = socket.to_str().unwrap();
    let output = Command::new(env!("CARGO_BIN_EXE_aimdb"))
        .args([
            "watch",
            "instance",
            endpoint,
            "--format",
            "json",
            "--count",
            "1",
            "--timeout",
            "5",
        ])
        .env("AIMDB_CONNECT", "@ignored")
        .output()
        .unwrap();
    assert!(output.status.success(), "{:?}", output.stderr);
    let lines: Vec<serde_json::Value> = std::str::from_utf8(&output.stdout)
        .unwrap()
        .lines()
        .map(|line| serde_json::from_str(line).unwrap())
        .collect();
    assert_eq!(lines.len(), 2);
    assert_eq!(lines[0]["status"], "baseline");
    assert_eq!(lines[0]["instances"][0]["status"], "unknown");
    assert_eq!(lines[1]["endpoint"], endpoint);
    assert_eq!(lines[1]["event"], "unreachable");
}
