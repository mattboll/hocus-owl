use std::fmt;
use std::io;
use std::path::PathBuf;

use owl_types::LocalId;

use crate::store::Pause;

/// What went wrong under the store, with what it was doing.
#[derive(Debug)]
pub enum StoreError {
    Io {
        doing: &'static str,
        path: PathBuf,
        error: io::Error,
    },
    Sqlite {
        doing: &'static str,
        error: rusqlite::Error,
    },
    /// A row this program wrote does not read back: a value it does not
    /// know.
    Corrupt { doing: &'static str, what: String },
    /// The change feed was asked for what came after `after`, but entries
    /// up to `floor` were pruned (daily-use.md, section 11.2): the cursor
    /// is too old, never a silent gap.
    FeedPruned { after: i64, floor: i64 },
}

impl StoreError {
    pub(crate) fn io(doing: &'static str, path: impl Into<PathBuf>, error: io::Error) -> Self {
        StoreError::Io {
            doing,
            path: path.into(),
            error,
        }
    }

    pub(crate) fn sqlite(doing: &'static str) -> impl FnOnce(rusqlite::Error) -> Self {
        move |error| StoreError::Sqlite { doing, error }
    }

    /// Whether the disk refused: what pauses the account.
    pub(crate) fn pause(&self) -> Option<Pause> {
        match self {
            StoreError::Io { error, .. } => Some(pause_of_io(error)),
            StoreError::Sqlite { error, .. } => match error.sqlite_error_code() {
                Some(rusqlite::ErrorCode::DiskFull) => Some(Pause::DiskFull),
                Some(rusqlite::ErrorCode::SystemIoFailure) => Some(Pause::DiskError),
                _ => None,
            },
            StoreError::Corrupt { .. } | StoreError::FeedPruned { .. } => None,
        }
    }
}

/// Every error writing a blob is the disk's: full, over a quota or a size
/// limit, or failing.
fn pause_of_io(error: &io::Error) -> Pause {
    match error.raw_os_error() {
        Some(code) if code == rustix::io::Errno::NOSPC.raw_os_error() => Pause::DiskFull,
        Some(code) if code == rustix::io::Errno::DQUOT.raw_os_error() => Pause::DiskFull,
        Some(code) if code == rustix::io::Errno::FBIG.raw_os_error() => Pause::DiskFull,
        _ => Pause::DiskError,
    }
}

impl fmt::Display for StoreError {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            StoreError::Io { doing, path, error } => {
                write!(f, "{doing} ({}): {error}", path.display())
            }
            StoreError::Sqlite { doing, error } => write!(f, "{doing}: {error}"),
            StoreError::Corrupt { doing, what } => write!(f, "{doing}: unexpected `{what}`"),
            StoreError::FeedPruned { after, floor } => write!(
                f,
                "the change feed after {after} is pruned: it starts after {floor}"
            ),
        }
    }
}

impl std::error::Error for StoreError {
    fn source(&self) -> Option<&(dyn std::error::Error + 'static)> {
        match self {
            StoreError::Io { error, .. } => Some(error),
            StoreError::Sqlite { error, .. } => Some(error),
            StoreError::Corrupt { .. } | StoreError::FeedPruned { .. } => None,
        }
    }
}

/// Why a store would not open. Each says, in plain words, what is wrong
/// and that the store was left as it is.
#[derive(Debug)]
pub enum OpenError {
    /// The store says it is another account's: a folder moved or copied.
    WrongAccount {
        folder: PathBuf,
        expected: String,
        found: String,
    },
    /// Written by a newer hocus-owl: neither read nor written.
    Newer {
        found: i64,
        known: i64,
    },
    /// A reader found a store the background process has not upgraded yet.
    Older {
        found: i64,
        known: i64,
    },
    /// A reader found no store: the background process makes them.
    Missing {
        folder: PathBuf,
    },
    Store(StoreError),
}

impl fmt::Display for OpenError {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            OpenError::WrongAccount {
                folder,
                expected,
                found,
            } => write!(
                f,
                "the store in {} belongs to the account \"{found}\", not \"{expected}\": \
                 it was moved or copied into the wrong folder. It was left as it is.",
                folder.display()
            ),
            OpenError::Newer { found, known } => write!(
                f,
                "this store was written by a newer version of Hocus Owl (its schema is \
                 version {found}, this one knows up to {known}). Update Hocus Owl; the \
                 store was left as it is."
            ),
            OpenError::Older { found, known } => write!(
                f,
                "this store is at schema version {found} and this program reads version \
                 {known}: the background process upgrades it when it starts."
            ),
            OpenError::Missing { folder } => write!(
                f,
                "there is no store in {}: the background process makes it.",
                folder.display()
            ),
            OpenError::Store(e) => write!(f, "the store could not open: {e}"),
        }
    }
}

impl std::error::Error for OpenError {
    fn source(&self) -> Option<&(dyn std::error::Error + 'static)> {
        match self {
            OpenError::Store(e) => Some(e),
            _ => None,
        }
    }
}

impl From<StoreError> for OpenError {
    fn from(e: StoreError) -> Self {
        OpenError::Store(e)
    }
}

/// Why a message was not stored.
#[derive(Debug)]
pub enum PutError {
    /// The account is paused: nothing more is written until space is back.
    Paused(Pause),
    /// Completing a message the store does not have.
    NoSuchMessage(LocalId),
    Store(StoreError),
}

impl fmt::Display for PutError {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            PutError::Paused(pause) => write!(f, "not stored: {pause}"),
            PutError::NoSuchMessage(id) => write!(f, "not stored: no message {} to complete", id.0),
            PutError::Store(e) => write!(f, "not stored: {e}"),
        }
    }
}

impl std::error::Error for PutError {
    fn source(&self) -> Option<&(dyn std::error::Error + 'static)> {
        match self {
            PutError::Paused(_) | PutError::NoSuchMessage(_) => None,
            PutError::Store(e) => Some(e),
        }
    }
}

impl From<StoreError> for PutError {
    fn from(e: StoreError) -> Self {
        PutError::Store(e)
    }
}

/// Why a raw message was not returned.
#[derive(Debug)]
pub enum ReadError {
    NoSuchMessage(LocalId),
    /// Its file is missing or does not hash to its name: never served.
    Damaged(LocalId),
    /// Only its headers are here yet: the copy has not fetched it whole.
    HeadersOnly(LocalId),
    Store(StoreError),
}

impl fmt::Display for ReadError {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            ReadError::NoSuchMessage(id) => write!(f, "no message {} in this store", id.0),
            ReadError::Damaged(id) => write!(
                f,
                "message {} is damaged on this disk: its file is missing or altered",
                id.0
            ),
            ReadError::HeadersOnly(id) => write!(
                f,
                "message {} is not copied yet: only its headers are here",
                id.0
            ),
            ReadError::Store(e) => write!(f, "the message could not be read: {e}"),
        }
    }
}

impl std::error::Error for ReadError {
    fn source(&self) -> Option<&(dyn std::error::Error + 'static)> {
        match self {
            ReadError::Store(e) => Some(e),
            _ => None,
        }
    }
}

impl From<StoreError> for ReadError {
    fn from(e: StoreError) -> Self {
        ReadError::Store(e)
    }
}
