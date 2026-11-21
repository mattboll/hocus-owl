use std::ffi::OsString;
use std::fmt;
use std::path::PathBuf;

use owl_types::AccountId;

/// Where hocus-owl's files live (foundations.md, section 2), from the XDG
/// variables.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Paths {
    config_home: PathBuf,
    data_home: PathBuf,
    runtime_dir: PathBuf,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub enum PathsError {
    /// The socket has nowhere safe to go: no fallback to `/tmp`, where
    /// another user could take its name.
    NoRuntimeDir,
    /// `XDG_CONFIG_HOME` or `XDG_DATA_HOME` is unset and so is `HOME`.
    NoHome,
}

impl fmt::Display for PathsError {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            PathsError::NoRuntimeDir => f.write_str(
                "XDG_RUNTIME_DIR is not set: hocus-owl keeps its socket there, \
                 and never falls back to /tmp",
            ),
            PathsError::NoHome => f.write_str(
                "HOME is not set, nor XDG_CONFIG_HOME and XDG_DATA_HOME: \
                 hocus-owl does not know where to keep its files",
            ),
        }
    }
}

impl std::error::Error for PathsError {}

impl Paths {
    /// From this process's environment.
    pub fn from_env() -> Result<Paths, PathsError> {
        Paths::from_lookup(|name| std::env::var_os(name))
    }

    /// From the variables `var` gives: a test's sandbox, or the
    /// environment.
    pub fn from_lookup(var: impl Fn(&str) -> Option<OsString>) -> Result<Paths, PathsError> {
        // The XDG rule: a relative path is ignored, as if unset.
        let absolute = |name: &str| var(name).map(PathBuf::from).filter(|p| p.is_absolute());
        let home = absolute("HOME");
        let under_home = |rel: &str| home.as_ref().map(|h| h.join(rel)).ok_or(PathsError::NoHome);
        let runtime_dir = absolute("XDG_RUNTIME_DIR").ok_or(PathsError::NoRuntimeDir)?;
        let config_home = match absolute("XDG_CONFIG_HOME") {
            Some(p) => p,
            None => under_home(".config")?,
        };
        let data_home = match absolute("XDG_DATA_HOME") {
            Some(p) => p,
            None => under_home(".local/share")?,
        };
        Ok(Paths {
            config_home,
            data_home,
            runtime_dir,
        })
    }

    pub fn config_file(&self) -> PathBuf {
        self.config_home.join("hocus-owl/config.toml")
    }

    /// Where every account's store lives, and the writer's lock.
    pub fn data_dir(&self) -> PathBuf {
        self.data_home.join("hocus-owl")
    }

    pub fn store_dir(&self, account: &AccountId) -> PathBuf {
        self.data_dir().join(account.as_str())
    }

    pub fn lock_file(&self) -> PathBuf {
        self.data_dir().join("daemon.lock")
    }

    pub fn runtime_dir(&self) -> PathBuf {
        self.runtime_dir.join("hocus-owl")
    }

    pub fn socket(&self) -> PathBuf {
        self.runtime_dir().join("daemon.sock")
    }
}
