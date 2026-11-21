//! One background process at a time (foundations.md, section 4): an
//! exclusive lock on `daemon.lock`, which the kernel releases when its
//! holder dies, so it is never stale; the holder's PID inside, for the
//! words of the one refused (SYNC-06).

use std::fmt;
use std::fs::{self, File, OpenOptions, Permissions};
use std::io::{self, Read, Seek, Write};
use std::os::unix::fs::{OpenOptionsExt, PermissionsExt};
use std::path::{Path, PathBuf};

use rustix::fs::{FlockOperation, flock};

/// The lock, held until this is dropped or the process ends.
#[derive(Debug)]
pub struct Lock {
    _file: File,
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
    /// process's PID in it; or says who holds it.
    pub fn take(path: &Path) -> Result<Lock, LockError> {
        let io = |doing, error| LockError::Io {
            doing,
            path: path.to_owned(),
            error,
        };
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
        let pid = std::process::id();
        file.set_len(0)
            .and_then(|()| file.rewind())
            .and_then(|()| file.write_all(format!("{pid}\n").as_bytes()))
            .and_then(|()| file.sync_all())
            .map_err(|e| io("writing the PID in the lock", e))?;
        Ok(Lock { _file: file })
    }
}
