//! One background process at a time (foundations.md, section 4): an
//! exclusive lock on `daemon.lock`, which the kernel releases when its
//! holder dies, so it is never stale; the holder's PID inside, for the
//! words of the one refused (SYNC-06). Across the background process's
//! own `execve` after an upgrade (daily-use.md, section 3.4), its
//! descriptor stays open and the new program takes it from
//! [`HANDOVER`]: no other process takes the lock between the two.

use std::fmt;
use std::fs::{self, File, OpenOptions, Permissions};
use std::io::{self, Read, Seek, Write};
use std::os::fd::{AsFd, AsRawFd, FromRawFd, OwnedFd, RawFd};
use std::os::unix::fs::{MetadataExt, OpenOptionsExt, PermissionsExt};
use std::path::{Path, PathBuf};

use rustix::fs::{FlockOperation, flock};
use rustix::io::{FdFlags, fcntl_setfd};

/// The variable the lock's descriptor reaches the new program by.
pub const HANDOVER: &str = "OWL_HANDOVER_LOCK";

/// The lock, held until this is dropped or the process ends.
#[derive(Debug)]
pub struct Lock {
    file: File,
}

#[derive(Debug)]
pub enum LockError {
    /// Another background process holds it; its PID, when it wrote it.
    Held { pid: Option<u32> },
    Io {
        doing: &'static str,
        path: PathBuf,
        error: io::Error,
    },
}

impl fmt::Display for LockError {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            LockError::Held { pid: Some(pid) } => write!(
                f,
                "another hocus-owl-daemon is running (PID {pid}): only one writes the mail \
                 stores at a time"
            ),
            LockError::Held { pid: None } => f.write_str(
                "another hocus-owl-daemon is starting: only one writes the mail stores at a time",
            ),
            LockError::Io { doing, path, error } => {
                write!(f, "{doing} ({}): {error}", path.display())
            }
        }
    }
}

impl std::error::Error for LockError {}

impl Lock {
    /// Takes the lock at `path`, its folder made `0700`, and writes this
    /// process's PID in it; or says who holds it. The lock handed over by
    /// the program this one replaced is taken as it is.
    pub fn take(path: &Path) -> Result<Lock, LockError> {
        let io = |doing, error| LockError::Io {
            doing,
            path: path.to_owned(),
            error,
        };
        if let Some(file) = handed_over(path) {
            tracing::info!("the lock handed over by the program replaced");
            let mut lock = Lock { file };
            lock.write_pid()
                .map_err(|e| io("writing the PID in the lock", e))?;
            return Ok(lock);
        }
        if let Some(folder) = path.parent() {
            fs::create_dir_all(folder).map_err(|e| io("making the data folder", e))?;
            fs::set_permissions(folder, Permissions::from_mode(0o700))
                .map_err(|e| io("setting the data folder's mode", e))?;
        }
        let mut file = OpenOptions::new()
            .read(true)
            .write(true)
            .create(true)
            .truncate(false)
            .mode(0o600)
            .open(path)
            .map_err(|e| io("opening the lock", e))?;
        match flock(&file, FlockOperation::NonBlockingLockExclusive) {
            Ok(()) => {}
            Err(rustix::io::Errno::WOULDBLOCK) => {
                let mut text = String::new();
                let _ = file.read_to_string(&mut text);
                return Err(LockError::Held {
                    pid: text.trim().parse().ok(),
                });
            }
            Err(e) => return Err(io("taking the lock", e.into())),
        }
        let mut lock = Lock { file };
        lock.write_pid()
            .map_err(|e| io("writing the PID in the lock", e))?;
        Ok(lock)
    }

    fn write_pid(&mut self) -> io::Result<()> {
        let pid = std::process::id();
        self.file.set_len(0)?;
        self.file.rewind()?;
        self.file.write_all(format!("{pid}\n").as_bytes())?;
        self.file.sync_all()
    }

    /// The descriptor kept open across `execve`, for the program run
    /// next: its number, for [`HANDOVER`].
    pub fn hand_over(&self) -> io::Result<RawFd> {
        fcntl_setfd(self.file.as_fd(), FdFlags::empty())?;
        Ok(self.file.as_raw_fd())
    }
}

/// The lock's descriptor the program before this one kept open, when
/// [`HANDOVER`] names one that is the lock at `path`, held; `None`
/// otherwise (a variable inherited by a program this one did not run).
fn handed_over(path: &Path) -> Option<File> {
    let raw: RawFd = std::env::var(HANDOVER).ok()?.parse().ok()?;
    if raw < 3 {
        return None;
    }
    let wanted = fs::metadata(path).ok()?;
    // The file open behind that number in this process, if any.
    let open = fs::metadata(format!("/proc/self/fd/{raw}")).ok()?;
    if open.dev() != wanted.dev() || open.ino() != wanted.ino() {
        return None;
    }
    // SAFETY: an open descriptor of the lock's file (checked above), which
    // the program before this one left open for this one alone: nothing
    // else in this process owns it.
    let file = File::from(unsafe { OwnedFd::from_raw_fd(raw) });
    // Held already: taking it again on the same open file is no conflict.
    flock(&file, FlockOperation::NonBlockingLockExclusive).ok()?;
    fcntl_setfd(&file, FdFlags::CLOEXEC).ok()?;
    Some(file)
}
