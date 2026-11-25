//! The writer's side of a store: opening (folders, modes, WAL, the schema
//! and the account's check), recovery at start, writing messages, the
//! pause when the disk refuses, and the full check (foundations.md,
//! section 3). Spike 10's `Store` and `recover`, reread and ported: the
//! write order, the sweep and the start-time check hold; the sweep now
//! keeps what the fetch log names and leaves files that are not ours, and
//! hashing every blob moved from each start to [`Store::check`].
//!
//! What the store is given is in `message`, how it writes it in `write`,
//! its files (recovery, raw reads, the check) in `files`, attachments'
//! text in `attachments`.

mod attachments;
mod files;
mod message;
mod write;

pub use attachments::{AttachmentId, PendingAttachment, TextStatus};
pub use files::{Checked, Recovered};
pub use message::{
    Address, AddressRole, Content, DateSource, Fetch, NewAttachment, NewMessage, Parsed, Put,
};
pub(crate) use write::{Arrival, add_locations, add_parsed, index, insert_rows};
pub use write::{SNIPPET_CHARS, snippet};

use std::fmt;
use std::fs::{self, OpenOptions, Permissions};
use std::os::unix::fs::{OpenOptionsExt, PermissionsExt};
use std::path::{Path, PathBuf};
use std::time::{Duration, SystemTime};

use owl_types::{AccountId, LocalId};
use rusqlite::{Connection, OptionalExtension, params};

use crate::blob::make_dir;
use crate::error::{OpenError, PutError, StoreError};
use crate::fold::FOLD_VERSION;
use crate::read::{self, MessageState};
use crate::schema::{self, LATEST, MIGRATIONS};
use crate::{BLOBS, DATABASE, TMP};

/// Free space kept for drafts and the journal when the copy stops
/// (SYNC-08).
pub const DEFAULT_RESERVE: u64 = 500_000_000;

/// How long a write waits for a reader's lock before it gives up.
const BUSY: Duration = Duration::from_secs(5);

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct Options {
    /// No blob is written when less than this is free.
    pub reserve: u64,
}

impl Default for Options {
    fn default() -> Self {
        Options {
            reserve: DEFAULT_RESERVE,
        }
    }
}

/// Whether the store takes new messages.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum StoreState {
    Writing,
    /// Since the disk's first refusal, or since free space fell under the
    /// reserve: no more blobs until space is back (spike 10 left 394
    /// orphans for 400 messages by carrying on).
    Paused(Pause),
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Pause {
    /// Full, over a quota or a size limit, or under the reserve.
    DiskFull,
    /// Any other refusal of the disk.
    DiskError,
}

impl fmt::Display for Pause {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.write_str(match self {
            Pause::DiskFull => "paused: disk full",
            Pause::DiskError => "paused: disk error",
        })
    }
}

impl fmt::Display for StoreState {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            StoreState::Writing => f.write_str("writing"),
            StoreState::Paused(pause) => pause.fmt(f),
        }
    }
}

/// One account's store, opened by its one writer.
#[derive(Debug)]
pub struct Store {
    pub(crate) dir: PathBuf,
    pub(crate) db: Connection,
    pub(crate) state: StoreState,
    reserve: u64,
    recovered: Recovered,
}

impl Store {
    /// Opens the store of `account` in `dir`, making it if needed:
    /// migrated, then recovered, before any write.
    pub fn open(dir: &Path, account: &AccountId, options: Options) -> Result<Store, OpenError> {
        for folder in [dir.to_owned(), dir.join(BLOBS), dir.join(TMP)] {
            make_dir(&folder)
                .map_err(|e| StoreError::io("making the store's folder", &folder, e))?;
            fs::set_permissions(&folder, Permissions::from_mode(0o700))
                .map_err(|e| StoreError::io("setting a folder's mode", &folder, e))?;
        }
        // Made here so SQLite's files (it gives -wal and -shm the same
        // mode) are the user's alone.
        let path = dir.join(DATABASE);
        OpenOptions::new()
            .write(true)
            .create(true)
            .truncate(false)
            .mode(0o600)
            .open(&path)
            .map_err(|e| StoreError::io("making the database", &path, e))?;
        let mut db = Connection::open(&path).map_err(StoreError::sqlite("opening the database"))?;
        db.busy_timeout(BUSY)
            .map_err(StoreError::sqlite("setting the busy timeout"))?;

        // Refused before anything is written to it.
        let version = schema::version(&db)?;
        if version > LATEST {
            return Err(OpenError::Newer {
                found: version,
                known: LATEST,
            });
        }
        if version >= 1 {
            check_account(&db, dir, account)?;
        }

        let mode: String = db
            .query_row("PRAGMA journal_mode = WAL", [], |r| r.get(0))
            .map_err(StoreError::sqlite("setting WAL mode"))?;
        if !mode.eq_ignore_ascii_case("wal") {
            return Err(StoreError::Sqlite {
                doing: "setting WAL mode",
                error: rusqlite::Error::InvalidQuery,
            }
            .into());
        }
        db.execute_batch("PRAGMA synchronous = FULL; PRAGMA foreign_keys = ON;")
            .map_err(StoreError::sqlite("setting the pragmas"))?;
        schema::migrate(&mut db, MIGRATIONS)?;
        db.execute(
            "INSERT INTO meta (id, account, fold_version, created_at) VALUES (1, ?1, ?2, ?3)
             ON CONFLICT (id) DO NOTHING",
            params![account.as_str(), FOLD_VERSION, now()],
        )
        .map_err(StoreError::sqlite("recording the store's account"))?;
        check_account(&db, dir, account)?;

        let mut store = Store {
            dir: dir.to_owned(),
            db,
            state: StoreState::Writing,
            reserve: options.reserve,
            recovered: Recovered::default(),
        };
        store.recovered = store.recover()?;
        Ok(store)
    }

    pub fn dir(&self) -> &Path {
        &self.dir
    }

    pub fn state(&self) -> StoreState {
        self.state
    }

    /// What recovery did when the store opened.
    pub fn recovered(&self) -> &Recovered {
        &self.recovered
    }

    pub fn set_reserve(&mut self, reserve: u64) {
        self.reserve = reserve;
    }

    /// Takes new messages again if the disk has the reserve free. The
    /// caller asks now and then while paused.
    pub fn resume_if_space(&mut self) -> bool {
        if matches!(self.state, StoreState::Paused(_))
            && free_space(&self.dir).is_ok_and(|free| free >= self.reserve)
        {
            tracing::info!("store resumed: space is back");
            self.state = StoreState::Writing;
        }
        self.state == StoreState::Writing
    }

    pub(crate) fn failed(&mut self, error: StoreError) -> PutError {
        if let Some(pause) = error.pause() {
            tracing::warn!(error = %error, "the disk refused a write");
            self.pause(pause);
        }
        PutError::Store(error)
    }

    pub(crate) fn pause(&mut self, pause: Pause) {
        if self.state != StoreState::Paused(pause) {
            tracing::warn!(state = %pause, "store paused");
        }
        self.state = StoreState::Paused(pause);
    }

    /// A parsed query's conversations, for `audience`, a page of at most
    /// `limit` (clamped to 1–[`crate::MAX_PAGE`]) from `cursor` on.
    pub fn query(
        &self,
        query: &owl_query::Query,
        audience: &crate::Audience,
        limit: u32,
        cursor: Option<crate::Cursor>,
    ) -> Result<crate::Results, StoreError> {
        crate::query::run(&self.db, query, audience, limit, cursor)
    }

    pub fn count(&self) -> Result<u64, StoreError> {
        read::count(&self.db)
    }

    pub fn message_state(&self, id: LocalId) -> Result<Option<MessageState>, StoreError> {
        read::state(&self.db, id)
    }

    /// Caps the database at `pages` pages, so SQLite answers "full".
    #[cfg(feature = "faults")]
    pub fn limit_pages(&self, pages: u32) -> Result<(), StoreError> {
        self.db
            .pragma_update(None, "max_page_count", pages)
            .map_err(StoreError::sqlite("capping the database"))
    }
}

pub(crate) fn check_account(
    db: &Connection,
    dir: &Path,
    account: &AccountId,
) -> Result<(), OpenError> {
    let found: Option<String> = db
        .query_row("SELECT account FROM meta WHERE id = 1", [], |r| r.get(0))
        .optional()
        .map_err(StoreError::sqlite("reading the store's account"))?;
    match found {
        Some(found) if found != account.as_str() => Err(OpenError::WrongAccount {
            folder: dir.to_owned(),
            expected: account.to_string(),
            found,
        }),
        _ => Ok(()),
    }
}

pub(crate) fn free_space(dir: &Path) -> std::io::Result<u64> {
    let stat = rustix::fs::statvfs(dir)?;
    Ok(stat.f_bavail.saturating_mul(stat.f_frsize))
}

/// Seconds since the epoch, for people to read.
pub(crate) fn now() -> i64 {
    SystemTime::now()
        .duration_since(SystemTime::UNIX_EPOCH)
        .map(|d| d.as_secs() as i64)
        .unwrap_or(0)
}

/// Milliseconds since the epoch: when new mail came, and when the user
/// looked (daily-use.md, section 7.2), told apart within a second.
pub(crate) fn now_ms() -> i64 {
    SystemTime::now()
        .duration_since(SystemTime::UNIX_EPOCH)
        .map(|d| d.as_millis() as i64)
        .unwrap_or(0)
}
