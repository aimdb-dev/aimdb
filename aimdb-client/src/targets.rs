//! Saved targets: endpoints kept under a name, so `@board` stands in for
//! `serial:///dev/cu.usbmodem1103?baud=115200`.
//!
//! The names live in `targets.json` in the AimDB config directory:
//! `$AIMDB_CONFIG_DIR` if set, else `$XDG_CONFIG_HOME/aimdb` or
//! `~/.config/aimdb` on Unix, and `%APPDATA%\aimdb` on Windows.
//!
//! An `@name` is resolved by the tools before they dial ([`resolve`]); the
//! endpoint grammar itself ([`crate::endpoint`]) does not know about names.

use std::collections::BTreeMap;
use std::path::{Path, PathBuf};

use crate::endpoint::parse_endpoint;
use crate::error::{ClientError, ClientResult};

/// The prefix that marks a saved target where an endpoint is expected.
pub const TARGET_PREFIX: char = '@';

/// Environment variable that overrides the config directory.
pub const CONFIG_DIR_ENV: &str = "AIMDB_CONFIG_DIR";

const FILE_NAME: &str = "targets.json";

/// The saved targets, as loaded from one file.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Targets {
    path: PathBuf,
    entries: BTreeMap<String, String>,
}

impl Targets {
    /// Load the targets file from the config directory. A missing file is an
    /// empty set.
    pub fn load() -> ClientResult<Self> {
        Self::load_from(config_dir()?.join(FILE_NAME))
    }

    /// Load the targets file at `path`. A missing file is an empty set.
    pub fn load_from(path: impl Into<PathBuf>) -> ClientResult<Self> {
        let path = path.into();
        let entries = match std::fs::read(&path) {
            Ok(bytes) => serde_json::from_slice(&bytes).map_err(|e| {
                ClientError::Other(anyhow::anyhow!("{} is not valid: {e}", path.display()))
            })?,
            Err(e) if e.kind() == std::io::ErrorKind::NotFound => BTreeMap::new(),
            Err(e) => {
                return Err(ClientError::Other(anyhow::anyhow!(
                    "could not read {}: {e}",
                    path.display()
                )))
            }
        };
        Ok(Self { path, entries })
    }

    /// The file these targets load from and save to.
    pub fn path(&self) -> &Path {
        &self.path
    }

    /// Every target, by name.
    pub fn iter(&self) -> impl Iterator<Item = (&str, &str)> {
        self.entries.iter().map(|(k, v)| (k.as_str(), v.as_str()))
    }

    /// Whether no target is saved.
    pub fn is_empty(&self) -> bool {
        self.entries.is_empty()
    }

    /// The endpoint saved under `name`.
    pub fn get(&self, name: &str) -> Option<&str> {
        self.entries.get(name).map(String::as_str)
    }

    /// Save `endpoint` under `name`, returning the endpoint it replaces.
    /// Call [`save`](Self::save) to write the change.
    ///
    /// Names are letters, digits, `.`, `_` and `-`. The endpoint must parse;
    /// whether its transport is built in is checked when it is dialed.
    pub fn insert(&mut self, name: &str, endpoint: &str) -> ClientResult<Option<String>> {
        validate_name(name)?;
        let endpoint = endpoint.trim();
        if endpoint.starts_with(TARGET_PREFIX) {
            return Err(ClientError::unsupported_endpoint(
                endpoint,
                "a target cannot point at another target",
            ));
        }
        parse_endpoint(endpoint)?;
        Ok(self.entries.insert(name.to_string(), endpoint.to_string()))
    }

    /// Forget `name`, returning its endpoint. Call [`save`](Self::save) to
    /// write the change.
    pub fn remove(&mut self, name: &str) -> Option<String> {
        self.entries.remove(name)
    }

    /// Write the targets back to their file, creating the directory. The file
    /// is replaced in one step, so a reader never sees half of it.
    pub fn save(&self) -> ClientResult<()> {
        let fail = |what: &str, e: std::io::Error| {
            ClientError::Other(anyhow::anyhow!(
                "could not {what} {}: {e}",
                self.path.display()
            ))
        };
        if let Some(dir) = self.path.parent() {
            std::fs::create_dir_all(dir).map_err(|e| fail("create the directory for", e))?;
        }
        let mut json = serde_json::to_vec_pretty(&self.entries)?;
        json.push(b'\n');
        let tmp = self
            .path
            .with_extension(format!("json.{}.tmp", std::process::id()));
        std::fs::write(&tmp, json).map_err(|e| fail("write", e))?;
        std::fs::rename(&tmp, &self.path).map_err(|e| {
            let _ = std::fs::remove_file(&tmp);
            fail("replace", e)
        })
    }

    /// `endpoint` with a leading `@name` replaced by the saved endpoint; any
    /// other endpoint unchanged.
    pub fn resolve(&self, endpoint: &str) -> ClientResult<String> {
        let Some(name) = endpoint.trim().strip_prefix(TARGET_PREFIX) else {
            return Ok(endpoint.to_string());
        };
        self.get(name).map(str::to_string).ok_or_else(|| {
            let known = if self.is_empty() {
                "no targets are saved; add one with `aimdb target add NAME ENDPOINT`".to_string()
            } else {
                let names: Vec<_> = self.entries.keys().map(|k| format!("@{k}")).collect();
                format!("saved targets: {}", names.join(", "))
            };
            ClientError::unsupported_endpoint(
                endpoint,
                format!(
                    "no saved target {name:?} in {}; {known}",
                    self.path.display()
                ),
            )
        })
    }
}

/// Resolve a leading `@name` against the saved targets; any other endpoint is
/// returned unchanged without touching the file.
pub fn resolve(endpoint: &str) -> ClientResult<String> {
    if !endpoint.trim().starts_with(TARGET_PREFIX) {
        return Ok(endpoint.to_string());
    }
    Targets::load()?.resolve(endpoint)
}

/// The AimDB config directory. See the module docs.
pub fn config_dir() -> ClientResult<PathBuf> {
    let var = |name: &str| std::env::var_os(name).filter(|v| !v.is_empty());
    if let Some(dir) = var(CONFIG_DIR_ENV) {
        return Ok(PathBuf::from(dir));
    }
    let base = if cfg!(windows) {
        var("APPDATA").map(PathBuf::from)
    } else {
        var("XDG_CONFIG_HOME")
            .map(PathBuf::from)
            .or_else(|| var("HOME").map(|h| PathBuf::from(h).join(".config")))
    };
    base.map(|b| b.join("aimdb")).ok_or_else(|| {
        ClientError::Other(anyhow::anyhow!(
            "no config directory: set {CONFIG_DIR_ENV} (or HOME)"
        ))
    })
}

fn validate_name(name: &str) -> ClientResult<()> {
    let ok = !name.is_empty()
        && name.len() <= 64
        && name
            .chars()
            .all(|c| c.is_ascii_alphanumeric() || matches!(c, '.' | '_' | '-'));
    if ok {
        Ok(())
    } else {
        Err(ClientError::Other(anyhow::anyhow!(
            "invalid target name {name:?}: use up to 64 letters, digits, '.', '_' or '-'"
        )))
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn fresh() -> (tempfile::TempDir, Targets) {
        let dir = tempfile::tempdir().unwrap();
        let targets = Targets::load_from(dir.path().join("sub").join(FILE_NAME)).unwrap();
        (dir, targets)
    }

    #[test]
    fn a_missing_file_is_empty() {
        let (_dir, targets) = fresh();
        assert!(targets.is_empty());
    }

    #[test]
    fn targets_round_trip_through_the_file() {
        let (_dir, mut targets) = fresh();
        assert_eq!(
            targets.insert("board", "serial:///dev/ttyACM0").unwrap(),
            None
        );
        targets.insert("hub", "tcp://hub.local:7001").unwrap();
        assert_eq!(
            targets
                .insert("board", "serial:///dev/ttyACM1?baud=9600")
                .unwrap()
                .as_deref(),
            Some("serial:///dev/ttyACM0")
        );
        targets.save().unwrap();

        let loaded = Targets::load_from(targets.path()).unwrap();
        assert_eq!(loaded, targets);
        assert_eq!(loaded.get("board"), Some("serial:///dev/ttyACM1?baud=9600"));

        let mut loaded = loaded;
        assert_eq!(
            loaded.remove("hub").as_deref(),
            Some("tcp://hub.local:7001")
        );
        assert_eq!(loaded.remove("hub"), None);
    }

    #[test]
    fn bad_names_and_endpoints_are_refused() {
        let (_dir, mut targets) = fresh();
        for name in ["", "has space", "a/b", "@board", &"x".repeat(65)] {
            assert!(targets.insert(name, "/tmp/a.sock").is_err(), "{name:?}");
        }
        assert!(targets.insert("board", "http://x").is_err());
        assert!(targets.insert("board", "@other").is_err());
        assert!(targets.is_empty());
    }

    #[test]
    fn only_a_leading_at_is_resolved() {
        let (_dir, mut targets) = fresh();
        targets.insert("board", "serial:///dev/ttyACM0").unwrap();
        assert_eq!(targets.resolve("@board").unwrap(), "serial:///dev/ttyACM0");
        assert_eq!(targets.resolve("/tmp/a.sock").unwrap(), "/tmp/a.sock");

        let err = targets.resolve("@nope").unwrap_err().to_string();
        assert!(err.contains("@board"), "{err}");
    }

    #[test]
    fn a_plain_endpoint_resolves_without_reading_the_file() {
        // `resolve` must not need a config directory for ordinary endpoints.
        assert_eq!(resolve("unix:///tmp/a.sock").unwrap(), "unix:///tmp/a.sock");
    }
}
