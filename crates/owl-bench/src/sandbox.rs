use std::ffi::OsString;
use std::fs::{self, Permissions};
use std::os::unix::fs::PermissionsExt;
use std::path::{Path, PathBuf};
use std::process::Command;

use crate::{ours, program};

/// A test's own world: a fresh `HOME` and `XDG_*` folders under a short
/// folder in `/tmp` (a socket's path stops at 108 bytes), no session D-Bus,
/// `TZ=UTC`, `LANG=C.UTF-8`. Removed when dropped.
#[derive(Debug)]
pub struct Sandbox {
    dir: tempfile::TempDir,
}

const FOLDERS: [&str; 6] = ["home", "config", "data", "state", "cache", "run"];

impl Sandbox {
    pub fn new() -> Sandbox {
        let dir = tempfile::Builder::new()
            .prefix("owl-")
            .tempdir_in("/tmp")
            .expect("cannot make the sandbox's folder in /tmp");
        for folder in FOLDERS {
            let path = dir.path().join(folder);
            fs::create_dir(&path).expect("cannot make a sandbox folder");
            fs::set_permissions(&path, Permissions::from_mode(0o700)).expect("cannot set 0700");
        }
        Sandbox { dir }
    }

    pub fn root(&self) -> &Path {
        self.dir.path()
    }

    pub fn home(&self) -> PathBuf {
        self.root().join("home")
    }

    pub fn runtime_dir(&self) -> PathBuf {
        self.root().join("run")
    }

    /// The whole environment of the programs it starts, and the only
    /// variables in-process code may read in a test ([`Sandbox::var`]).
    pub fn vars(&self) -> Vec<(&'static str, OsString)> {
        let at = |folder: &str| self.root().join(folder).into_os_string();
        vec![
            ("PATH", "/usr/bin:/bin".into()),
            ("HOME", at("home")),
            ("XDG_CONFIG_HOME", at("config")),
            ("XDG_DATA_HOME", at("data")),
            ("XDG_STATE_HOME", at("state")),
            ("XDG_CACHE_HOME", at("cache")),
            ("XDG_RUNTIME_DIR", at("run")),
            ("TZ", "UTC".into()),
            ("LANG", "C.UTF-8".into()),
        ]
    }

    /// One of [`Sandbox::vars`], for code that reads the environment
    /// through a lookup (`owl_config::Paths::from_lookup`): never this
    /// process's own, which is the developer's.
    pub fn var(&self, name: &str) -> Option<OsString> {
        self.vars()
            .into_iter()
            .find(|(n, _)| *n == name)
            .map(|(_, v)| v)
    }

    /// The system's `program`, to run in the sandbox: its environment only,
    /// from its `HOME`. A program missing fails the test, named.
    pub fn command(&self, program_name: &str) -> Command {
        let mut command = Command::new(program(program_name));
        command
            .env_clear()
            .envs(self.vars())
            .current_dir(self.home());
        command
    }

    /// One of hocus-owl's own programs ([`ours`]), to run in the sandbox
    /// as [`Sandbox::command`] runs the system's.
    pub fn ours(&self, program_name: &str) -> Command {
        let mut command = Command::new(ours(program_name));
        command
            .env_clear()
            .envs(self.vars())
            .current_dir(self.home());
        command
    }
}

impl Default for Sandbox {
    fn default() -> Self {
        Sandbox::new()
    }
}
