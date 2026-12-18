//! After an upgrade, the background process replaces itself (daily-use.md,
//! section 3.4): it notices its program was replaced (dpkg renames a new
//! file into place: a new inode), waits for the five programs to settle,
//! asks the new one its version, and, once what is in flight is done and
//! the windows have left, runs it in its own place (`execve`, the same
//! PID), the lock's descriptor kept open across. The same with systemd or
//! without, and for a background process the window started.
//!
//! What it hands over besides the lock (section 3.5): the notifications
//! held open, in `$XDG_RUNTIME_DIR/hocus-owl/handover.json`, read and
//! removed by the program run next.

use std::ffi::OsString;
use std::fs;
use std::io::{self, Write};
use std::os::unix::fs::{MetadataExt, OpenOptionsExt};
use std::os::unix::process::CommandExt;
use std::path::{Path, PathBuf};
use std::time::Duration;

use serde::{Deserialize, Serialize};
use tokio::time::Instant;

use crate::lock::{HANDOVER, Lock};
use crate::notify::Handed;

/// The five programs, side by side.
const PROGRAMS: [&str; 5] = [
    "hocus-owl",
    "hocus-owl-daemon",
    "hocus-owl-window",
    "hocus-owl-reader",
    "hocus-owl-extract",
];
/// A test's variable that makes minutes seconds: the bench replaces a
/// program and waits for the background process, never for real time.
const TEST_FAST: &str = "OWL_TEST_UPGRADE_FAST";
/// A handover older than this is not taken.
const HANDOVER_FOR: Duration = Duration::from_secs(60);
/// The handover's file, in the runtime folder.
const HANDOVER_FILE: &str = "handover.json";

/// When the program is looked at, and how long each step waits.
#[derive(Debug, Clone, Copy)]
pub struct Schedule {
    /// How often the program's path is compared with the file it runs.
    pub every: Duration,
    /// The five programs unchanged this long: the upgrade is settled.
    pub settle: Duration,
    /// No program at the path this long: removed.
    pub removed_after: Duration,
    /// The new program's `--version` answers within this.
    pub answer_within: Duration,
}

impl Schedule {
    /// The spec's, or a test's, shrunk.
    pub fn from_env() -> Schedule {
        if owl_link::test_switch::var_os(TEST_FAST).is_some() {
            Schedule {
                every: Duration::from_millis(100),
                settle: Duration::from_millis(200),
                removed_after: Duration::from_secs(1),
                answer_within: Duration::from_secs(5),
            }
        } else {
            Schedule {
                every: Duration::from_secs(5),
                settle: Duration::from_secs(2),
                removed_after: Duration::from_secs(10),
                answer_within: Duration::from_secs(5),
            }
        }
    }
}

/// This program as it was at its start: what it runs again.
#[derive(Debug, Clone)]
pub struct Program {
    pub path: PathBuf,
    args: Vec<OsString>,
    /// The file it runs, read at start.
    running: Option<FileId>,
}

impl Program {
    /// Read at start, before anything could replace the program.
    pub fn at_start() -> Option<Program> {
        let path = owl_config::program::me()?.to_owned();
        let running = fs::metadata("/proc/self/exe").ok().map(|m| FileId::of(&m));
        Some(Program {
            path,
            args: std::env::args_os().skip(1).collect(),
            running,
        })
    }

    /// Runs the new program in this process's place, the lock kept: only
    /// returns when it could not run.
    pub fn replace(&self, lock: &Lock) -> io::Error {
        let fd = match lock.hand_over() {
            Ok(fd) => fd,
            Err(e) => return e,
        };
        tracing::info!(program = %self.path.display(), "running the new program");
        let mut command = std::process::Command::new(&self.path);
        command.args(&self.args).env(HANDOVER, fd.to_string());
        // The new program says its own version (a test's switch, which
        // only a debug build has).
        if cfg!(debug_assertions) {
            command.env_remove(owl_link::TEST_VERSION);
        }
        command.exec()
    }
}

/// A file, as the kernel tells one from another.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
struct FileId {
    dev: u64,
    ino: u64,
}

impl FileId {
    fn of(meta: &fs::Metadata) -> FileId {
        FileId {
            dev: meta.dev(),
            ino: meta.ino(),
        }
    }
}

/// One program as found in the folder: its file and its change.
type Seen = Option<(FileId, u64, i64, i64)>;

/// What the watch found.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum Found {
    /// Another version is in place, settled, and answers.
    New(String),
    /// No program at the path: the package was removed.
    Removed,
}

/// Looks at the program until another version is in place, or it is
/// gone. A reinstall (the same version) or a file that does not answer
/// is looked at again only once it changes.
pub async fn watch(program: Program, schedule: Schedule) -> Found {
    let own = owl_link::version();
    let mut seen = program.running;
    let mut missing_since: Option<Instant> = None;
    loop {
        tokio::time::sleep(schedule.every).await;
        let now = match fs::metadata(&program.path) {
            Ok(meta) => FileId::of(&meta),
            Err(_) => {
                let since = *missing_since.get_or_insert_with(Instant::now);
                if since.elapsed() >= schedule.removed_after {
                    return Found::Removed;
                }
                continue;
            }
        };
        missing_since = None;
        if Some(now) == seen {
            continue;
        }
        // A new file: the others may still be coming.
        let before = folder(&program.path);
        tokio::time::sleep(schedule.settle).await;
        let after = folder(&program.path);
        if before != after || fs::metadata(&program.path).map(|m| FileId::of(&m)).ok() != Some(now)
        {
            continue;
        }
        seen = Some(now);
        match version_of(&program.path, schedule.answer_within).await {
            Ok(version) if version != own => {
                tracing::info!(version = %version, "the program was replaced by another version");
                return Found::New(version);
            }
            Ok(_) => tracing::info!("the program was replaced by the same version: nothing to do"),
            Err(why) => tracing::warn!(
                why = %why,
                "the program was replaced by one that does not answer: serving on"
            ),
        }
    }
}

/// The five programs beside `program`, as they are now.
fn folder(program: &Path) -> Vec<(String, Seen)> {
    PROGRAMS
        .iter()
        .map(|name| {
            let seen = fs::metadata(program.with_file_name(name))
                .ok()
                .map(|m| (FileId::of(&m), m.size(), m.mtime(), m.mtime_nsec()));
            ((*name).to_owned(), seen)
        })
        .collect()
}

/// What `program --version` says: its version, or why not.
async fn version_of(program: &Path, within: Duration) -> Result<String, String> {
    let mut command = tokio::process::Command::new(program);
    command
        .arg("--version")
        .env_remove(HANDOVER)
        .stdin(std::process::Stdio::null())
        .stderr(std::process::Stdio::null())
        .kill_on_drop(true);
    if cfg!(debug_assertions) {
        command.env_remove(owl_link::TEST_VERSION);
    }
    let output = match tokio::time::timeout(within, command.output()).await {
        Ok(Ok(output)) => output,
        Ok(Err(e)) => return Err(e.to_string()),
        Err(_) => return Err(format!("no answer within {} s", within.as_secs())),
    };
    if !output.status.success() {
        return Err(format!("it ended with {}", output.status));
    }
    let said = String::from_utf8_lossy(&output.stdout);
    match said.trim().split_once(' ') {
        Some(("hocus-owl-daemon", version)) if !version.is_empty() => Ok(version.to_owned()),
        _ => Err("its answer is not a version".to_owned()),
    }
}

/// What the program before this one leaves for it, besides the lock.
#[derive(Debug, Clone, Default, Serialize, Deserialize)]
pub struct Handover {
    /// When it was written, UTC seconds.
    pub at: i64,
    pub notifications: Handed,
}

/// Writes the handover for the program run next, `0600`.
pub fn write_handover(runtime_dir: &Path, notifications: Handed) -> io::Result<()> {
    let handover = Handover {
        at: owl_types::wall::secs(),
        notifications,
    };
    let text = serde_json::to_vec(&handover).map_err(io::Error::other)?;
    fs::create_dir_all(runtime_dir)?;
    let path = runtime_dir.join(HANDOVER_FILE);
    let _ = fs::remove_file(&path);
    let mut file = fs::OpenOptions::new()
        .write(true)
        .create_new(true)
        .mode(0o600)
        .open(&path)?;
    file.write_all(&text)?;
    file.sync_all()
}

/// The handover the program before this one wrote, removed once read;
/// none when there is none, or it is older than a minute.
pub fn take_handover(runtime_dir: &Path) -> Option<Handover> {
    let path = runtime_dir.join(HANDOVER_FILE);
    let text = fs::read(&path).ok()?;
    if let Err(e) = fs::remove_file(&path) {
        tracing::warn!(error = %e, "removing the handover");
    }
    let handover: Handover = match serde_json::from_slice(&text) {
        Ok(handover) => handover,
        Err(e) => {
            tracing::warn!(error = %e, "the handover does not read: not taken");
            return None;
        }
    };
    if owl_types::wall::secs().saturating_sub(handover.at) > HANDOVER_FOR.as_secs() as i64 {
        tracing::info!("the handover is older than a minute: not taken");
        return None;
    }
    Some(handover)
}
