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
        self.run(&ours(program_name))
    }

    /// `program`, to run in the sandbox: its environment only, from its
    /// `HOME`.
    pub fn run(&self, program: &Path) -> Command {
        let mut command = Command::new(program);
        command
            .env_clear()
            .envs(self.vars())
            .current_dir(self.home());
        command
    }

    /// The sandbox's `bin/`, where [`Sandbox::install`] lays programs
    /// side by side as a package does (daily-use.md, section 3.11).
    pub fn bin(&self) -> PathBuf {
        self.root().join("bin")
    }

    /// Our program `name` copied into [`Sandbox::bin`]: a test replaces it
    /// there ([`Sandbox::replace`]), never the build's own.
    pub fn install(&self, program_name: &str) -> PathBuf {
        fs::create_dir_all(self.bin()).expect("cannot make the sandbox's bin/");
        let path = self.bin().join(program_name);
        fs::copy(ours(program_name), &path)
            .unwrap_or_else(|e| panic!("cannot copy {program_name} into the sandbox: {e}"));
        path
    }

    /// The program `name` in [`Sandbox::bin`] replaced as dpkg replaces a
    /// file: `from` copied beside it as `name.dpkg-new`, then renamed over
    /// it. The program running keeps its file; the path names a new one.
    pub fn replace(&self, program_name: &str, from: &Path) {
        let new = self.bin().join(format!("{program_name}.dpkg-new"));
        fs::copy(from, &new).unwrap_or_else(|e| panic!("cannot copy {}: {e}", from.display()));
        fs::set_permissions(&new, Permissions::from_mode(0o755)).expect("cannot set 0755");
        fs::rename(&new, self.bin().join(program_name))
            .unwrap_or_else(|e| panic!("cannot rename over {program_name}: {e}"));
    }
}

impl Default for Sandbox {
    fn default() -> Self {
        Sandbox::new()
    }
}
