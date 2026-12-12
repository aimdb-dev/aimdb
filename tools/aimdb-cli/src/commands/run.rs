//! `aimdb run`: fetch, build and run an AimDB application in the foreground.
//!
//! The source is a local Cargo project (`--path`) or a Git repository
//! (`--git`, optionally at `--tag` or `--rev`). A Git checkout is cached under
//! the AimDB cache directory, one per repository URL, with its own target
//! directory, so a second run only fetches and rebuilds what changed.
//!
//! The binary is picked the way `cargo run` picks one, from `cargo metadata`:
//! `--bin`, else the one `default-run`, else the only binary. It is built with
//! `cargo build` in the project directory (so its `rust-toolchain.toml` and
//! `.cargo/config.toml` apply), then run with the caller's working directory,
//! standard streams and the arguments after `--`, unchanged. On Unix the
//! application replaces this process, so signals and the exit status are the
//! application's own.

use std::ffi::OsString;
#[cfg(unix)]
use std::io::Read;
use std::io::Write;
use std::path::{Path, PathBuf};
use std::process::{Command, Stdio};

use clap::{ArgGroup, Args};
use serde::Deserialize;

use crate::error::{CliError, CliResult};

/// Environment variable that overrides the cache directory.
pub const CACHE_DIR_ENV: &str = "AIMDB_CACHE_DIR";

/// Build and run an AimDB application from a Git repository or a local
/// Cargo project, in the foreground.
#[derive(Debug, Args)]
#[command(group(ArgGroup::new("source").required(true).args(["git", "path"])))]
pub struct RunCommand {
    /// Git repository URL (or path) to fetch, build and run
    #[arg(long, value_name = "URL")]
    pub git: Option<String>,

    /// Local Cargo project directory to build and run
    #[arg(long, value_name = "DIRECTORY")]
    pub path: Option<PathBuf>,

    /// Git tag to check out (default: the repository's default branch)
    #[arg(long, value_name = "TAG", requires = "git", conflicts_with = "rev")]
    pub tag: Option<String>,

    /// Git commit to check out
    #[arg(long, value_name = "COMMIT", requires = "git")]
    pub rev: Option<String>,

    /// Binary to run, when the project has more than one
    #[arg(long, value_name = "NAME")]
    pub bin: Option<String>,

    /// Build with the release profile
    #[arg(long)]
    pub release: bool,

    /// Build and run fetched code without asking first
    #[arg(short, long)]
    pub yes: bool,

    /// Arguments for the application, after `--`
    #[arg(last = true, value_name = "APP_ARGS")]
    pub args: Vec<OsString>,
}

impl RunCommand {
    pub async fn execute(self) -> CliResult<()> {
        let (project, target_dir) = match (&self.git, &self.path) {
            (Some(url), _) => {
                let checkout = fetch(url, self.revision())?;
                eprintln!("Repository: {url}");
                eprintln!("Commit:     {}", checkout.describe());
                if !self.yes && !confirm()? {
                    return Err(CliError::RunDeclined);
                }
                let target = checkout.dir.join("target");
                (checkout.dir.join("src"), Some(target))
            }
            (None, Some(path)) => (local_project(path)?, None),
            (None, None) => unreachable!("clap requires a source"),
        };

        let binary = select_binary(&project, self.bin.as_deref())?;
        let exe = build(&project, &binary, self.release, target_dir.as_deref())?;
        run(&exe, &self.args)
    }

    fn revision(&self) -> Revision<'_> {
        match (&self.tag, &self.rev) {
            (Some(tag), _) => Revision::Tag(tag),
            (_, Some(rev)) => Revision::Commit(rev),
            _ => Revision::Default,
        }
    }
}

/// What to check out of a Git repository.
#[derive(Debug, Clone, Copy)]
enum Revision<'a> {
    /// The remote's `HEAD`: its default branch.
    Default,
    Tag(&'a str),
    Commit(&'a str),
}

/// A fetched, checked-out commit.
struct Checkout {
    /// The cache entry: `src/` holds the work tree, `target/` the build.
    dir: PathBuf,
    commit: String,
    revision: String,
    subject: String,
}

impl Checkout {
    fn describe(&self) -> String {
        let mut s = format!("{} ({})", self.commit, self.revision);
        if !self.subject.is_empty() {
            s.push_str(&format!("\n            {}", self.subject));
        }
        s
    }
}

// ---------------------------------------------------------------------------
// Sources
// ---------------------------------------------------------------------------

/// The project directory for `--path`: must hold a `Cargo.toml`.
fn local_project(path: &Path) -> CliResult<PathBuf> {
    let dir = path.canonicalize().map_err(|e| {
        CliError::RunTarget(format!("cannot open project `{}`: {e}", path.display()))
    })?;
    if !dir.join("Cargo.toml").is_file() {
        return Err(CliError::RunTarget(format!(
            "`{}` is not a Cargo project: it has no Cargo.toml",
            path.display()
        )));
    }
    Ok(dir)
}

/// Fetch `revision` of `url` into its cache entry and check it out.
fn fetch(url: &str, revision: Revision<'_>) -> CliResult<Checkout> {
    let dir = cache_dir()?.join("run").join(cache_key(url));
    let src = dir.join("src");
    std::fs::create_dir_all(&src)?;
    if !src.join(".git").exists() {
        git(&src, ["init", "--quiet"])?;
    }

    eprintln!("Fetching {url} ...");
    let commit = match revision {
        Revision::Default => fetch_ref(&src, url, "HEAD")?,
        Revision::Tag(tag) => {
            fetch_ref(&src, url, &format!("refs/tags/{tag}")).map_err(|e| match e {
                // Only a missing ref; a network failure stays one.
                CliError::RunSource(reason)
                    if reason
                        .to_ascii_lowercase()
                        .contains("couldn't find remote ref") =>
                {
                    unknown_revision(CliError::RunSource(reason), &format!("tag `{tag}`"))
                }
                other => other,
            })?
        }
        Revision::Commit(rev) => fetch_commit(&src, url, rev)?,
    };
    git(
        &src,
        [
            "-c",
            "advice.detachedHead=false",
            "checkout",
            "--quiet",
            "--force",
            "--detach",
            &commit,
        ],
    )?;
    git(&src, ["clean", "--quiet", "-ffdx"])?;
    let subject = git(&src, ["log", "-1", "--format=%s", &commit])?;

    let revision = match revision {
        Revision::Default => "default branch".to_string(),
        Revision::Tag(tag) => format!("tag {tag}"),
        Revision::Commit(rev) => format!("rev {rev}"),
    };
    Ok(Checkout {
        dir,
        commit,
        revision,
        subject,
    })
}

/// Fetch one ref of `url`, shallowly, and return its commit.
fn fetch_ref(src: &Path, url: &str, refname: &str) -> CliResult<String> {
    git(src, ["fetch", "--quiet", "--depth", "1", url, refname])?;
    git(src, ["rev-parse", "--verify", "FETCH_HEAD^{commit}"])
}

/// Fetch commit `rev` of `url`: by its full hash where the server allows it,
/// else the whole repository, where an abbreviated hash also resolves.
fn fetch_commit(src: &Path, url: &str, rev: &str) -> CliResult<String> {
    if !(4..=40).contains(&rev.len()) || !rev.bytes().all(|b| b.is_ascii_hexdigit()) {
        return Err(CliError::RunRevision(format!(
            "invalid commit hash `{rev}`"
        )));
    }
    let commit = resolve_commit(src, url, rev)?;
    // Git can prefer a tag named like an abbreviated hash over the object ID.
    if !commit.starts_with(&rev.to_ascii_lowercase()) {
        return Err(CliError::RunRevision(format!(
            "commit `{commit}` does not match requested hash `{rev}`"
        )));
    }
    Ok(commit)
}

fn resolve_commit(src: &Path, url: &str, rev: &str) -> CliResult<String> {
    let full_hash = rev.len() == 40;
    if full_hash && git(src, ["fetch", "--quiet", "--depth", "1", url, rev]).is_ok() {
        return git(src, ["rev-parse", "--verify", "FETCH_HEAD^{commit}"]);
    }
    let mut args = vec!["fetch", "--quiet", "--tags"];
    if src.join(".git").join("shallow").exists() {
        args.push("--unshallow");
    }
    args.extend([url, "+refs/heads/*:refs/remotes/origin/*"]);
    git(src, args)?;
    git(
        src,
        [
            "rev-parse",
            "--verify",
            "--quiet",
            &format!("{rev}^{{commit}}"),
        ],
    )
    .map_err(|e| unknown_revision(e, &format!("commit `{rev}`")))
}

/// A failed fetch or lookup of a named revision: say which revision.
fn unknown_revision(e: CliError, what: &str) -> CliError {
    match e {
        CliError::RunSource(reason) => CliError::RunRevision(format!(
            "{what} not found in the repository{}",
            if reason.is_empty() {
                String::new()
            } else {
                format!("\n  {reason}")
            }
        )),
        other => other,
    }
}

/// Run `git` in `dir`; its trimmed stdout, or its stderr as the error.
fn git<I, S>(dir: &Path, args: I) -> CliResult<String>
where
    I: IntoIterator<Item = S>,
    S: AsRef<std::ffi::OsStr>,
{
    let out = Command::new("git")
        .current_dir(dir)
        .args(args)
        // Keep checkout and clean inside the cache even when invoked by a Git hook.
        .env_remove("GIT_DIR")
        .env_remove("GIT_WORK_TREE")
        .env_remove("GIT_COMMON_DIR")
        .env_remove("GIT_INDEX_FILE")
        .env_remove("GIT_OBJECT_DIRECTORY")
        .env_remove("GIT_ALTERNATE_OBJECT_DIRECTORIES")
        .env("GIT_TERMINAL_PROMPT", "0")
        .stdin(Stdio::null())
        .output()
        .map_err(|e| tool_missing("git", e))?;
    if out.status.success() {
        Ok(String::from_utf8_lossy(&out.stdout).trim().to_string())
    } else {
        Err(CliError::RunSource(
            String::from_utf8_lossy(&out.stderr).trim().to_string(),
        ))
    }
}

fn tool_missing(tool: &str, e: std::io::Error) -> CliError {
    CliError::RunSource(format!(
        "cannot run `{tool}`: {e} (is it installed and on PATH?)"
    ))
}

/// The AimDB cache directory: `$AIMDB_CACHE_DIR` if set, else
/// `$XDG_CACHE_HOME/aimdb` or `~/.cache/aimdb` on Unix, and
/// `%LOCALAPPDATA%\aimdb` on Windows.
fn cache_dir() -> CliResult<PathBuf> {
    let var = |name: &str| std::env::var_os(name).filter(|v| !v.is_empty());
    if let Some(dir) = var(CACHE_DIR_ENV) {
        return Ok(PathBuf::from(dir));
    }
    let base = if cfg!(windows) {
        var("LOCALAPPDATA").map(PathBuf::from)
    } else {
        var("XDG_CACHE_HOME")
            .map(PathBuf::from)
            .or_else(|| var("HOME").map(|h| PathBuf::from(h).join(".cache")))
    };
    base.map(|b| b.join("aimdb")).ok_or_else(|| {
        CliError::RunSource(format!("no cache directory: set {CACHE_DIR_ENV} (or HOME)"))
    })
}

/// The cache entry name for `url`: its last path segment, made file-name
/// safe, and a stable hash of the whole URL.
fn cache_key(url: &str) -> String {
    let trimmed = url.trim_end_matches('/');
    let trimmed = trimmed.strip_suffix(".git").unwrap_or(trimmed);
    let name: String = trimmed
        .rsplit(['/', '\\', ':'])
        .next()
        .unwrap_or("")
        .chars()
        .map(|c| match c {
            'a'..='z' | 'A'..='Z' | '0'..='9' | '-' | '_' | '.' => c,
            _ => '_',
        })
        .take(40)
        .collect();
    // FNV-1a: stable across Rust releases, unlike `DefaultHasher`.
    let hash = url.bytes().fold(0xcbf2_9ce4_8422_2325_u64, |h, b| {
        (h ^ u64::from(b)).wrapping_mul(0x0100_0000_01b3)
    });
    let name = if name.is_empty() || name.starts_with('.') {
        "repo".to_string()
    } else {
        name
    };
    format!("{name}-{hash:016x}")
}

/// Ask on stderr whether to build and run the fetched code; read the answer
/// from stdin.
fn confirm() -> CliResult<bool> {
    eprint!(
        "Building runs this repository's build scripts, then the program, with your \
         permissions.\nBuild and run it? [y/N] "
    );
    std::io::stderr().flush()?;
    let line = read_line_unbuffered()?;
    let answer = String::from_utf8_lossy(&line).trim().to_ascii_lowercase();
    Ok(matches!(answer.as_str(), "y" | "yes"))
}

/// One line of stdin, read a byte at a time straight from the file
/// descriptor: `std::io::stdin()` buffers, and would swallow input meant for
/// the application.
#[cfg(unix)]
fn read_line_unbuffered() -> std::io::Result<Vec<u8>> {
    use std::os::fd::{AsFd, AsRawFd, FromRawFd};
    // A `File` over fd 0 that must not close it when dropped.
    let fd = std::io::stdin().as_fd().as_raw_fd();
    // SAFETY: fd 0 stays open for the life of the process, and `ManuallyDrop`
    // keeps the `File` from closing it.
    let mut stdin = std::mem::ManuallyDrop::new(unsafe { std::fs::File::from_raw_fd(fd) });
    let mut line = Vec::new();
    let mut byte = [0u8; 1];
    loop {
        match stdin.read(&mut byte) {
            Ok(0) => break,
            Ok(_) if byte[0] == b'\n' => break,
            Ok(_) => line.push(byte[0]),
            Err(e) if e.kind() == std::io::ErrorKind::Interrupted => continue,
            Err(e) => return Err(e),
        }
    }
    Ok(line)
}

/// One line of stdin. Piped input after it may be buffered here and lost to
/// the application; a console is line-based and unaffected.
#[cfg(not(unix))]
fn read_line_unbuffered() -> std::io::Result<Vec<u8>> {
    let mut line = String::new();
    std::io::stdin().read_line(&mut line)?;
    Ok(line.into_bytes())
}

// ---------------------------------------------------------------------------
// Binary selection
// ---------------------------------------------------------------------------

#[derive(Debug, Deserialize)]
struct Metadata {
    packages: Vec<Package>,
    workspace_root: PathBuf,
    #[serde(default)]
    workspace_members: Vec<String>,
    /// Absent before Cargo 1.71.
    workspace_default_members: Option<Vec<String>>,
}

#[derive(Debug, Deserialize)]
struct Package {
    id: String,
    name: String,
    manifest_path: PathBuf,
    default_run: Option<String>,
    targets: Vec<Target>,
}

#[derive(Debug, Deserialize)]
struct Target {
    name: String,
    kind: Vec<String>,
}

/// The binary to build: a package id spec and a binary name.
#[derive(Debug, Clone, PartialEq, Eq)]
struct Binary {
    package: String,
    name: String,
}

fn select_binary(project: &Path, bin: Option<&str>) -> CliResult<Binary> {
    let out = Command::new("cargo")
        .current_dir(project)
        .args(["metadata", "--format-version", "1", "--no-deps"])
        .stdin(Stdio::null())
        .stderr(Stdio::inherit())
        .output()
        .map_err(|e| tool_missing("cargo", e))?;
    if !out.status.success() {
        return Err(CliError::RunTarget(format!(
            "`cargo metadata` failed in `{}`",
            project.display()
        )));
    }
    let metadata: Metadata = serde_json::from_slice(&out.stdout)?;
    choose_binary(&metadata, &project.join("Cargo.toml"), bin)
}

/// `cargo run`'s choice: the packages are the manifest's own package, or the
/// workspace's default members for the workspace root; then `bin`, else the
/// one `default-run`, else the only binary of those packages.
fn choose_binary(metadata: &Metadata, manifest: &Path, bin: Option<&str>) -> CliResult<Binary> {
    let same = |a: &Path, b: &Path| {
        a == b || matches!((a.canonicalize(), b.canonicalize()), (Ok(a), Ok(b)) if a == b)
    };
    let is_root = same(manifest, &metadata.workspace_root.join("Cargo.toml"));
    let packages: Vec<&Package> = match metadata
        .packages
        .iter()
        .find(|p| !is_root && same(&p.manifest_path, manifest))
    {
        Some(own) => vec![own],
        None => {
            let ids = metadata
                .workspace_default_members
                .as_ref()
                .unwrap_or(&metadata.workspace_members);
            metadata
                .packages
                .iter()
                .filter(|p| ids.contains(&p.id))
                .collect()
        }
    };

    let binaries: Vec<(&Package, &str)> = packages
        .iter()
        .flat_map(|p| {
            p.targets
                .iter()
                .filter(|t| t.kind.iter().any(|k| k == "bin"))
                .map(move |t| (*p, t.name.as_str()))
        })
        .collect();
    let listing = || {
        binaries
            .iter()
            .map(|(p, b)| format!("{b} ({})", p.name))
            .collect::<Vec<_>>()
            .join(", ")
    };

    let default_runs: Vec<&str> = packages
        .iter()
        .filter_map(|p| p.default_run.as_deref())
        .collect();
    let wanted = bin.or(match default_runs[..] {
        [one] => Some(one),
        _ => None,
    });

    let matching: Vec<&(&Package, &str)> = match wanted {
        Some(name) => binaries.iter().filter(|(_, b)| *b == name).collect(),
        None => binaries.iter().collect(),
    };
    match (matching.as_slice(), wanted) {
        ([(package, name)], _) => Ok(Binary {
            package: package.id.clone(),
            name: name.to_string(),
        }),
        ([], _) if binaries.is_empty() => Err(CliError::RunTarget(format!(
            "`{}` has no binary target to run",
            manifest.display()
        ))),
        ([], Some(name)) => Err(CliError::RunTarget(format!(
            "no binary `{name}`; available: {}",
            listing()
        ))),
        (_, Some(name)) => Err(CliError::RunTarget(format!(
            "more than one package has a binary `{name}`: {}",
            listing()
        ))),
        (_, None) => Err(CliError::RunTarget(format!(
            "cannot tell which binary to run; available: {}\n  Hint: pass --bin NAME, \
             or set `default-run` in the package's Cargo.toml",
            listing()
        ))),
    }
}

// ---------------------------------------------------------------------------
// Build and run
// ---------------------------------------------------------------------------

/// `cargo build` the binary in the project directory; return its path.
fn build(
    project: &Path,
    binary: &Binary,
    release: bool,
    target_dir: Option<&Path>,
) -> CliResult<PathBuf> {
    eprintln!("Building `{}` ...", binary.name);
    let mut cmd = Command::new("cargo");
    cmd.current_dir(project)
        .args(["build", "--message-format", "json-render-diagnostics"])
        .args(["--package", &binary.package, "--bin", &binary.name]);
    if release {
        cmd.arg("--release");
    }
    if let Some(dir) = target_dir {
        cmd.arg("--target-dir").arg(dir);
    }
    let out = cmd
        .stdin(Stdio::null())
        .stderr(Stdio::inherit())
        .output()
        .map_err(|e| tool_missing("cargo", e))?;
    if !out.status.success() {
        return Err(CliError::BuildFailed(binary.name.clone()));
    }
    executable(&out.stdout, &binary.name).ok_or_else(|| {
        CliError::RunTarget(format!(
            "`cargo build` reported no executable for `{}` (built for another target?)",
            binary.name
        ))
    })
}

/// The executable of binary `name` in `cargo build`'s JSON messages.
fn executable(messages: &[u8], name: &str) -> Option<PathBuf> {
    #[derive(Deserialize)]
    struct Message {
        reason: String,
        target: Option<Target>,
        executable: Option<PathBuf>,
    }
    messages
        .split(|b| *b == b'\n')
        .filter_map(|line| serde_json::from_slice::<Message>(line).ok())
        .filter(|m| m.reason == "compiler-artifact")
        .filter(|m| {
            m.target
                .as_ref()
                .is_some_and(|t| t.name == name && t.kind.iter().any(|k| k == "bin"))
        })
        .find_map(|m| m.executable)
}

/// Run the application in the foreground with `args`.
#[cfg(unix)]
fn run(exe: &Path, args: &[OsString]) -> CliResult<()> {
    use std::os::unix::process::CommandExt;
    // `exec` only returns on failure: the application takes over this process,
    // its streams, signals and exit status.
    let e = Command::new(exe).args(args).exec();
    Err(CliError::RunSource(format!(
        "cannot start `{}`: {e}",
        exe.display()
    )))
}

/// Run the application in the foreground with `args`.
#[cfg(not(unix))]
fn run(exe: &Path, args: &[OsString]) -> CliResult<()> {
    // Ctrl+C reaches the application and this process alike: ignore it here
    // and let the application decide when to exit.
    tokio::spawn(async { while tokio::signal::ctrl_c().await.is_ok() {} });
    let status = Command::new(exe)
        .args(args)
        .status()
        .map_err(|e| CliError::RunSource(format!("cannot start `{}`: {e}", exe.display())))?;
    std::process::exit(status.code().unwrap_or(1));
}

#[cfg(test)]
mod tests {
    use super::*;

    fn package(id: &str, manifest: &str, bins: &[&str], default_run: Option<&str>) -> Package {
        Package {
            id: id.into(),
            name: id.into(),
            manifest_path: manifest.into(),
            default_run: default_run.map(Into::into),
            targets: bins
                .iter()
                .map(|b| Target {
                    name: (*b).into(),
                    kind: vec!["bin".into()],
                })
                .chain([Target {
                    name: id.into(),
                    kind: vec!["lib".into()],
                }])
                .collect(),
        }
    }

    fn workspace(packages: Vec<Package>, default_members: &[&str]) -> Metadata {
        Metadata {
            workspace_members: packages.iter().map(|p| p.id.clone()).collect(),
            workspace_default_members: Some(
                default_members.iter().map(|s| s.to_string()).collect(),
            ),
            packages,
            workspace_root: "/ws".into(),
        }
    }

    fn pick(m: &Metadata, manifest: &str, bin: Option<&str>) -> Result<String, String> {
        choose_binary(m, Path::new(manifest), bin)
            .map(|b| format!("{}/{}", b.package, b.name))
            .map_err(|e| e.to_string())
    }

    #[test]
    fn the_only_binary_runs() {
        let m = workspace(vec![package("a", "/ws/Cargo.toml", &["a"], None)], &["a"]);
        assert_eq!(pick(&m, "/ws/Cargo.toml", None).unwrap(), "a/a");
    }

    #[test]
    fn default_run_breaks_a_tie_and_bin_overrides_it() {
        let m = workspace(
            vec![package("a", "/ws/Cargo.toml", &["x", "y"], Some("y"))],
            &["a"],
        );
        assert_eq!(pick(&m, "/ws/Cargo.toml", None).unwrap(), "a/y");
        assert_eq!(pick(&m, "/ws/Cargo.toml", Some("x")).unwrap(), "a/x");
    }

    #[test]
    fn two_binaries_without_default_run_are_ambiguous() {
        let m = workspace(
            vec![package("a", "/ws/Cargo.toml", &["x", "y"], None)],
            &["a"],
        );
        let e = pick(&m, "/ws/Cargo.toml", None).unwrap_err();
        assert!(e.contains("x (a), y (a)") && e.contains("--bin"), "{e}");
        let e = pick(&m, "/ws/Cargo.toml", Some("z")).unwrap_err();
        assert!(e.contains("no binary `z`"), "{e}");
    }

    #[test]
    fn a_virtual_workspace_uses_its_default_members() {
        let m = workspace(
            vec![
                package("a", "/ws/a/Cargo.toml", &["a"], None),
                package("b", "/ws/b/Cargo.toml", &["b"], None),
            ],
            &["b"],
        );
        assert_eq!(pick(&m, "/ws/Cargo.toml", None).unwrap(), "b/b");
        // A member's own manifest selects that member.
        assert_eq!(pick(&m, "/ws/a/Cargo.toml", None).unwrap(), "a/a");
    }

    #[test]
    fn a_library_has_nothing_to_run() {
        let m = workspace(vec![package("a", "/ws/Cargo.toml", &[], None)], &["a"]);
        let e = pick(&m, "/ws/Cargo.toml", None).unwrap_err();
        assert!(e.contains("no binary target"), "{e}");
    }

    #[test]
    fn the_executable_comes_from_build_messages() {
        let messages = br#"{"reason":"compiler-artifact","target":{"name":"dep","kind":["lib"]},"executable":null}
{"reason":"compiler-artifact","target":{"name":"app","kind":["bin"]},"executable":"/t/debug/app"}
{"reason":"build-finished","success":true}"#;
        assert_eq!(
            executable(messages, "app"),
            Some(PathBuf::from("/t/debug/app"))
        );
        assert_eq!(executable(messages, "other"), None);
    }

    #[test]
    fn cache_keys_are_readable_and_distinct() {
        let a = cache_key("https://github.com/aimdb-dev/aimdb-demo.git");
        let b = cache_key("https://github.com/someone/aimdb-demo");
        assert!(a.starts_with("aimdb-demo-"), "{a}");
        assert!(b.starts_with("aimdb-demo-"), "{b}");
        assert_ne!(a, b);
        assert_eq!(a, cache_key("https://github.com/aimdb-dev/aimdb-demo.git"));
        assert!(cache_key("/").starts_with("repo-"));
    }
}
