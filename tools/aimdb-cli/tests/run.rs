//! `aimdb run` (#585): builds and runs a local Cargo project or a Git
//! repository at a chosen revision, forwarding arguments, stdin and the exit
//! status.

use std::io::Write;
use std::path::{Path, PathBuf};
use std::process::{Command, Output, Stdio};

const AIMDB: &str = env!("CARGO_BIN_EXE_aimdb");

/// A Cargo project whose binary prints its version and arguments, echoes one
/// stdin line on `--echo-stdin`, and exits with `--exit=N`.
fn write_project(dir: &Path, version: &str) {
    std::fs::create_dir_all(dir.join("src")).unwrap();
    std::fs::write(
        dir.join("Cargo.toml"),
        "[package]\nname = \"app\"\nversion = \"0.1.0\"\nedition = \"2021\"\n\n[workspace]\n",
    )
    .unwrap();
    std::fs::write(
        dir.join("src/main.rs"),
        format!(
            r#"fn main() {{
    let args: Vec<String> = std::env::args().skip(1).collect();
    println!("version={version}");
    println!("args={{args:?}}");
    if args.iter().any(|a| a == "--echo-stdin") {{
        let mut line = String::new();
        std::io::stdin().read_line(&mut line).unwrap();
        println!("stdin={{}}", line.trim_end());
    }}
    if let Some(code) = args.iter().find_map(|a| a.strip_prefix("--exit=")) {{
        std::process::exit(code.parse().unwrap());
    }}
}}
"#
        ),
    )
    .unwrap();
}

fn git(dir: &Path, args: &[&str]) -> String {
    let out = Command::new("git")
        .current_dir(dir)
        .args(["-c", "user.name=t", "-c", "user.email=t@example.com"])
        .args(args)
        .output()
        .unwrap();
    assert!(out.status.success(), "git {args:?}: {out:?}");
    String::from_utf8(out.stdout).unwrap().trim().to_string()
}

/// A Git repository with commit `v1` (tagged `v1`), then `v2` on its default
/// branch. Returns the repository and the `v1` commit.
fn git_repo(root: &Path) -> (PathBuf, String) {
    let repo = root.join("repo");
    write_project(&repo, "v1");
    git(&repo, &["init", "--quiet"]);
    git(&repo, &["add", "."]);
    git(&repo, &["commit", "--quiet", "-m", "first"]);
    git(&repo, &["tag", "v1"]);
    let v1 = git(&repo, &["rev-parse", "HEAD"]);
    write_project(&repo, "v2");
    git(&repo, &["commit", "--quiet", "-am", "second"]);
    (repo, v1)
}

/// Run `aimdb run ARGS` with `stdin`, a private cache and target directory.
fn aimdb_run(root: &Path, args: &[&str], stdin: &str) -> Output {
    let mut child = Command::new(AIMDB)
        .arg("run")
        .args(args)
        .env("AIMDB_CACHE_DIR", root.join("cache"))
        .env("CARGO_TARGET_DIR", root.join("target"))
        .stdin(Stdio::piped())
        .stdout(Stdio::piped())
        .stderr(Stdio::piped())
        .spawn()
        .unwrap();
    // The process may exit before reading all of it.
    let _ = child.stdin.take().unwrap().write_all(stdin.as_bytes());
    child.wait_with_output().unwrap()
}

fn stdout(out: &Output) -> String {
    String::from_utf8_lossy(&out.stdout).into_owned()
}

fn stderr(out: &Output) -> String {
    String::from_utf8_lossy(&out.stderr).into_owned()
}

#[test]
fn a_local_project_gets_its_arguments_stdin_and_exit_status() {
    let root = tempfile::tempdir().unwrap();
    let project = root.path().join("app");
    write_project(&project, "local");
    let out = aimdb_run(
        root.path(),
        &[
            "--path",
            project.to_str().unwrap(),
            "--",
            "--echo-stdin",
            "two words",
            "",
            "--",
            "--exit=7",
        ],
        "hello\n",
    );
    assert_eq!(out.status.code(), Some(7), "{}", stderr(&out));
    let text = stdout(&out);
    assert!(text.contains("version=local"), "{text}");
    assert!(
        text.contains(r#"args=["--echo-stdin", "two words", "", "--", "--exit=7"]"#),
        "{text}"
    );
    assert!(text.contains("stdin=hello"), "{text}");
}

#[test]
fn a_git_source_runs_the_chosen_revision_after_confirmation() {
    let root = tempfile::tempdir().unwrap();
    let (repo, v1) = git_repo(root.path());
    let url = repo.to_str().unwrap();

    // Default branch; the confirmation line is not passed on, the rest is.
    let out = aimdb_run(
        root.path(),
        &["--git", url, "--", "--echo-stdin"],
        "y\nnext\n",
    );
    assert!(out.status.success(), "{}", stderr(&out));
    assert!(stdout(&out).contains("version=v2"), "{}", stdout(&out));
    assert!(stdout(&out).contains("stdin=next"), "{}", stdout(&out));
    let err = stderr(&out);
    assert!(err.contains(&format!("Repository: {url}")), "{err}");
    assert!(err.contains("Build and run it? [y/N]"), "{err}");

    let runs = [
        vec!["--tag", "v1"],
        vec!["--rev", &v1],
        vec!["--rev", &v1[..10]],
    ];
    for revision in runs {
        let mut args = vec!["--git", url, "--yes"];
        args.extend(&revision);
        let out = aimdb_run(root.path(), &args, "");
        assert!(out.status.success(), "{revision:?}: {}", stderr(&out));
        assert!(
            stdout(&out).contains("version=v1"),
            "{revision:?}: {}",
            stdout(&out)
        );
        assert!(stderr(&out).contains(&v1), "{revision:?}: {}", stderr(&out));
    }
}

#[test]
fn git_checkout_ignores_inherited_work_tree() {
    let root = tempfile::tempdir().unwrap();
    let (repo, _) = git_repo(root.path());
    let other = root.path().join("other");
    std::fs::create_dir(&other).unwrap();
    git(&other, &["init", "--quiet"]);
    let untracked = other.join("keep");
    std::fs::write(&untracked, "keep").unwrap();

    let out = Command::new(AIMDB)
        .args(["run", "--git", repo.to_str().unwrap()])
        .env("AIMDB_CACHE_DIR", root.path().join("cache"))
        .env("GIT_DIR", other.join(".git"))
        .env("GIT_WORK_TREE", &other)
        .stdin(Stdio::null())
        .output()
        .unwrap();
    let err = stderr(&out);
    assert!(err.contains("confirmation declined"), "{err}");
    assert!(untracked.exists());
    assert!(!other.join("Cargo.toml").exists());
}

#[test]
fn a_tag_cannot_redirect_an_abbreviated_commit() {
    let root = tempfile::tempdir().unwrap();
    let (repo, v1) = git_repo(root.path());
    let short = &v1[..10];
    git(&repo, &["tag", short]);
    let args = ["--git", repo.to_str().unwrap(), "--rev", short];
    let out = aimdb_run(root.path(), &args, "");
    assert_eq!(out.status.code(), Some(2), "{}", stderr(&out));
    assert!(!stderr(&out).contains("Build and run it?"));
}

#[test]
fn declining_builds_and_runs_nothing() {
    let root = tempfile::tempdir().unwrap();
    let (repo, _) = git_repo(root.path());
    for answer in ["n\n", "\n", ""] {
        let out = aimdb_run(root.path(), &["--git", repo.to_str().unwrap()], answer);
        assert_eq!(out.status.code(), Some(1), "{answer:?}: {}", stderr(&out));
        assert!(
            stderr(&out).contains("confirmation declined"),
            "{}",
            stderr(&out)
        );
        assert!(!stdout(&out).contains("version="), "{}", stdout(&out));
    }
    // Nothing was built.
    let entries = std::fs::read_dir(root.path().join("cache/run")).unwrap();
    for entry in entries {
        assert!(!entry.unwrap().path().join("target").exists());
    }
}

#[test]
fn unknown_revisions_and_repositories_fail() {
    let root = tempfile::tempdir().unwrap();
    let (repo, _) = git_repo(root.path());
    let url = repo.to_str().unwrap();

    let out = aimdb_run(root.path(), &["--git", url, "--tag", "nope"], "");
    assert_eq!(out.status.code(), Some(2), "{}", stderr(&out));
    assert!(
        stderr(&out).contains("tag `nope` not found"),
        "{}",
        stderr(&out)
    );

    let out = aimdb_run(root.path(), &["--git", url, "--rev", "deadbeef"], "");
    assert_eq!(out.status.code(), Some(2), "{}", stderr(&out));
    assert!(
        stderr(&out).contains("commit `deadbeef` not found"),
        "{}",
        stderr(&out)
    );

    // An unreachable repository is a fetch failure, with or without a tag.
    let missing = root.path().join("missing");
    let missing = missing.to_str().unwrap();
    for args in [&["--git", missing][..], &["--git", missing, "--tag", "v1"]] {
        let out = aimdb_run(root.path(), args, "");
        assert_eq!(out.status.code(), Some(3), "{args:?}: {}", stderr(&out));
    }
}

#[test]
fn local_project_failures() {
    let root = tempfile::tempdir().unwrap();

    // No such directory, and a directory without Cargo.toml.
    let missing = root.path().join("missing");
    let out = aimdb_run(root.path(), &["--path", missing.to_str().unwrap()], "");
    assert_eq!(out.status.code(), Some(2), "{}", stderr(&out));
    let out = aimdb_run(root.path(), &["--path", root.path().to_str().unwrap()], "");
    assert_eq!(out.status.code(), Some(2), "{}", stderr(&out));
    assert!(stderr(&out).contains("no Cargo.toml"), "{}", stderr(&out));

    // Two binaries and no default-run: ambiguous; --bin picks one.
    let project = root.path().join("two");
    write_project(&project, "two");
    std::fs::create_dir_all(project.join("src/bin")).unwrap();
    std::fs::write(project.join("src/bin/other.rs"), "fn main() {}\n").unwrap();
    let path = project.to_str().unwrap();
    let out = aimdb_run(root.path(), &["--path", path], "");
    assert_eq!(out.status.code(), Some(2), "{}", stderr(&out));
    assert!(
        stderr(&out).contains("cannot tell which binary"),
        "{}",
        stderr(&out)
    );
    let out = aimdb_run(root.path(), &["--path", path, "--bin", "app"], "");
    assert!(out.status.success(), "{}", stderr(&out));
    assert!(stdout(&out).contains("version=two"), "{}", stdout(&out));

    // A build error.
    std::fs::write(project.join("src/bin/other.rs"), "fn main() { nope }\n").unwrap();
    let out = aimdb_run(root.path(), &["--path", path, "--bin", "other"], "");
    assert_eq!(out.status.code(), Some(1), "{}", stderr(&out));
    assert!(
        stderr(&out).contains("Build of `other` failed"),
        "{}",
        stderr(&out)
    );
}

#[test]
fn exactly_one_source_and_revisions_only_for_git() {
    let root = tempfile::tempdir().unwrap();
    for args in [
        &[][..],
        &["--git", "x", "--path", "y"],
        &["--path", "y", "--tag", "v1"],
        &["--path", "y", "--rev", "abc"],
        &["--git", "x", "--tag", "v1", "--rev", "abc"],
    ] {
        let out = aimdb_run(root.path(), args, "");
        assert_eq!(out.status.code(), Some(2), "{args:?}: {}", stderr(&out));
    }
}
