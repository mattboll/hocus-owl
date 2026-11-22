//! The writer's side of a store: opening (folders, modes, WAL, the schema
//! and the account's check), recovery at start, writing messages, the
//! pause when the disk refuses, and the full check (foundations.md,
//! section 3). Spike 10's `Store` and `recover`, reread and ported: the
//! write order, the sweep and the start-time check hold; the sweep now
//! keeps what the fetch log names and leaves files that are not ours, and
//! hashing every blob moved from each start to [`Store::check`].

use std::collections::HashSet;
use std::fmt;
use std::fs::{self, OpenOptions, Permissions};
use std::os::unix::fs::{OpenOptionsExt, PermissionsExt};
use std::path::{Path, PathBuf};
use std::time::{Duration, SystemTime};

use owl_facts::Facts;
use owl_types::{AccountId, GmMsgId, LocalId, Uid};
use rusqlite::{Connection, OptionalExtension, Transaction, params};

use crate::apart::Apart;
use crate::blob::{self, Read, hash_named, make_dir};
use crate::error::{OpenError, PutError, ReadError, StoreError};
use crate::facts::Columns;
use crate::faults::{self, Step, hook};
use crate::fold::{FOLD_VERSION, fold};
use crate::read::{self, MessageState};
use crate::schema::{self, LATEST, MIGRATIONS};
use crate::search::{self, Found};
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

/// Where the message's date shown comes from (SYNC-90).
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq)]
pub enum DateSource {
    Header,
    #[default]
    Internal,
    Guessed,
}

impl DateSource {
    pub(crate) fn as_str(self) -> &'static str {
        match self {
            DateSource::Header => "header",
            DateSource::Internal => "internal",
            DateSource::Guessed => "guessed",
        }
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum AddressRole {
    From,
    Sender,
    ReplyTo,
    To,
    Cc,
    Bcc,
}

impl AddressRole {
    fn as_str(self) -> &'static str {
        match self {
            AddressRole::From => "from",
            AddressRole::Sender => "sender",
            AddressRole::ReplyTo => "reply_to",
            AddressRole::To => "to",
            AddressRole::Cc => "cc",
            AddressRole::Bcc => "bcc",
        }
    }
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Address {
    pub role: AddressRole,
    pub name: Option<String>,
    pub address: String,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct NewAttachment {
    /// The MIME part's number, `2.1`.
    pub part: String,
    pub name: Option<String>,
    pub mime_type: String,
    pub size: u64,
}

/// An attachment's row.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub struct AttachmentId(pub i64);

/// What became of an attachment's text (spike 10's worker).
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum TextStatus {
    Pending,
    Text,
    /// A kind with no text.
    NoText,
    TooLarge,
    Bomb,
    WorkerDied,
    TimedOut,
}

impl TextStatus {
    const ALL: [TextStatus; 7] = [
        TextStatus::Pending,
        TextStatus::Text,
        TextStatus::NoText,
        TextStatus::TooLarge,
        TextStatus::Bomb,
        TextStatus::WorkerDied,
        TextStatus::TimedOut,
    ];

    pub(crate) fn parse(s: &str) -> Option<TextStatus> {
        TextStatus::ALL.into_iter().find(|t| t.as_str() == s)
    }

    /// As the store keeps it: `pending`, `text`, `none`, `too_large`…
    pub fn as_str(self) -> &'static str {
        match self {
            TextStatus::Pending => "pending",
            TextStatus::Text => "text",
            TextStatus::NoText => "none",
            TextStatus::TooLarge => "too_large",
            TextStatus::Bomb => "bomb",
            TextStatus::WorkerDied => "worker_died",
            TextStatus::TimedOut => "timed_out",
        }
    }
}

/// An attachment whose text is still to read, and where it is.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct PendingAttachment {
    pub id: AttachmentId,
    pub message: LocalId,
    /// The MIME part's number, `2.1`.
    pub part: String,
    pub name: Option<String>,
    pub mime_type: String,
    /// Decoded bytes.
    pub size: u64,
}

/// A fetch-log row, written once the blob is durable and before the
/// message's rows (spike 8): its blob survives a crash in between.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Fetch {
    pub mailbox: String,
    pub uidvalidity: u32,
    pub uid: u32,
    /// The local day the bytes count against, `YYYY-MM-DD`.
    pub day: String,
}

/// What of a message the store is given.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Content<'a> {
    /// The whole message, exactly as the server sent it (CONT-29).
    Full(&'a [u8]),
    /// Its headers only (the copy's first phase): no blob until
    /// [`Store::complete`]. `size` is the server's RFC822.SIZE.
    Headers { size: u64 },
}

impl Default for Content<'_> {
    fn default() -> Self {
        Content::Full(&[])
    }
}

impl Content<'_> {
    pub(crate) fn size(&self) -> u64 {
        match self {
            Content::Full(raw) => raw.len() as u64,
            Content::Headers { size } => *size,
        }
    }

    fn as_str(&self) -> &'static str {
        match self {
            Content::Full(_) => "full",
            Content::Headers { .. } => "headers",
        }
    }
}

/// Whether the parser read the message. One it could not read is kept all
/// the same, with what IMAP said of it (copy.md, section 8).
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq)]
pub enum Parsed {
    #[default]
    Ok,
    Failed,
}

impl Parsed {
    pub(crate) fn as_str(self) -> &'static str {
        match self {
            Parsed::Ok => "ok",
            Parsed::Failed => "failed",
        }
    }
}

/// A message to store, as the sync found it.
#[derive(Debug, Clone, Default)]
pub struct NewMessage<'a> {
    pub content: Content<'a>,
    pub gm_msgid: Option<GmMsgId>,
    pub gm_thrid: Option<u64>,
    /// Seconds since the epoch, UTC.
    pub internal_date: i64,
    pub date: Option<i64>,
    pub date_source: DateSource,
    pub message_id: Option<String>,
    pub in_reply_to: Option<String>,
    /// References' and In-Reply-To's ids, in their order (CONT-49).
    pub references: Vec<String>,
    pub subject: String,
    /// The sender as lists show it.
    pub sender: String,
    pub flags: Vec<String>,
    pub locations: Vec<Uid>,
    pub labels: Vec<String>,
    pub addresses: Vec<Address>,
    pub attachments: Vec<NewAttachment>,
    /// The text a reader sees, and only it: what is hidden is never
    /// indexed (spike 11). Deciding it is the caller's.
    pub visible_text: String,
    /// Characters a reader does not see, left out of `visible_text`.
    pub hidden_chars: u64,
    /// The parser's damage flags, by name.
    pub damage: Vec<String>,
    /// The charset guessed for a part that named none (CONT-42).
    pub charset_guess: Option<String>,
    pub parsed: Parsed,
    /// Only with [`Content::Full`].
    pub fetch: Option<Fetch>,
    /// The set-apart check's verdict, committed with the index entry: the
    /// caller's, by `owl-apart`. Left at its default, the message is
    /// never checked, and set apart for agents until it is.
    pub apart: Apart,
    /// What a row says of it (owl-facts), committed with the index entry
    /// under the rules' version. `None`: not worked out, left to the
    /// rescan.
    pub facts: Option<Facts>,
}

/// What became of a message given to [`Store::put`].
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Put {
    Stored(LocalId),
    /// Already here (same Gmail id, or same place on the server): stored
    /// once (SYNC-10); only places it was not known at are added.
    Known(LocalId),
}

impl Put {
    pub fn id(self) -> LocalId {
        match self {
            Put::Stored(id) | Put::Known(id) => id,
        }
    }
}

/// What recovery did at start.
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct Recovered {
    pub tmp_removed: u64,
    pub orphans_swept: u64,
    /// Blobs only the fetch log names: kept, to be adopted.
    pub fetch_logged_kept: u64,
    /// Blobs a message names.
    pub blobs: u64,
    /// Gestures recorded but not yet shown when the writer stopped: shown
    /// now, once.
    pub records_resumed: u64,
}

/// What [`Store::check`] found.
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct Checked {
    pub messages: u64,
    /// Files that hash to their names.
    pub good_blobs: u64,
    /// Files that do not.
    pub altered_blobs: u64,
    /// Messages whose file is missing or altered, now marked damaged.
    pub damaged: Vec<LocalId>,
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

    /// `tmp/` emptied; files no row names swept, except those the fetch
    /// log names; gestures left recorded shown. Runs in the writer before
    /// any write, never beside one.
    fn recover(&mut self) -> Result<Recovered, StoreError> {
        let mut done = Recovered::default();
        let tmp = self.dir.join(TMP);
        for entry in fs::read_dir(&tmp).map_err(|e| StoreError::io("reading tmp/", &tmp, e))? {
            let path = entry
                .map_err(|e| StoreError::io("reading tmp/", &tmp, e))?
                .path();
            if path.is_file() {
                fs::remove_file(&path).map_err(|e| StoreError::io("emptying tmp/", &path, e))?;
                done.tmp_removed += 1;
            }
        }

        let messages = hashes(&self.db, "SELECT blob FROM messages WHERE blob IS NOT NULL")?;
        let fetched = hashes(&self.db, "SELECT blob FROM fetches")?;
        for path in blob_files(&self.dir.join(BLOBS))? {
            let Some(hash) = hash_named(&path) else {
                tracing::warn!(path = %path.display(), "not a blob: left alone");
                continue;
            };
            if messages.contains(hash) {
                done.blobs += 1;
            } else if fetched.contains(hash) {
                done.fetch_logged_kept += 1;
            } else {
                fs::remove_file(&path)
                    .map_err(|e| StoreError::io("sweeping an orphan blob", &path, e))?;
                done.orphans_swept += 1;
            }
        }
        done.records_resumed = self.resume_records()?;
        if done != Recovered::default() {
            tracing::info!(
                tmp_removed = done.tmp_removed,
                orphans_swept = done.orphans_swept,
                fetch_logged_kept = done.fetch_logged_kept,
                blobs = done.blobs,
                records_resumed = done.records_resumed,
                "store recovered"
            );
        }
        Ok(done)
    }

    /// Stores a message: its blob in spike 10's order (a whole one), the
    /// fetch log's row when asked, then its rows and its index entry in one
    /// transaction. The first refusal of the disk pauses the store.
    pub fn put(&mut self, message: &NewMessage<'_>) -> Result<Put, PutError> {
        faults::next_put();
        if let StoreState::Paused(pause) = self.state {
            return Err(PutError::Paused(pause));
        }
        if let Some(id) = self.known(message)? {
            if let Err(e) = self.add_known_locations(id, &message.locations) {
                return Err(self.failed(e));
            }
            return Ok(Put::Known(id));
        }
        let hash = match message.content {
            Content::Full(raw) => Some(self.write_blob(raw, message.fetch.as_ref())?),
            Content::Headers { .. } => None,
        };
        match self.insert(message, hash.as_deref()) {
            Ok(id) => Ok(Put::Stored(id)),
            Err(e) => Err(self.failed(e)),
        }
    }

    /// The blob, durable, then the fetch log's row if it is not there yet
    /// (an adopted blob has it): the blob's hash.
    pub(crate) fn write_blob(
        &mut self,
        raw: &[u8],
        fetch: Option<&Fetch>,
    ) -> Result<String, PutError> {
        let hash = blob::hash_of(raw).to_string();
        let blobs = self.dir.join(BLOBS);
        let path = blob::path_of(&blobs, &hash);
        if !path.exists() {
            match free_space(&self.dir) {
                Ok(free) if free >= self.reserve.saturating_add(raw.len() as u64) => {}
                Ok(_) => {
                    self.pause(Pause::DiskFull);
                    return Err(PutError::Paused(Pause::DiskFull));
                }
                Err(e) => {
                    return Err(self.failed(StoreError::io(
                        "reading the free space",
                        &self.dir,
                        e,
                    )));
                }
            }
            if let Err(e) = blob::write(&blobs, &self.dir.join(TMP), &hash, raw) {
                return Err(self.failed(StoreError::io("writing a blob", path, e)));
            }
        }
        if let Some(fetch) = fetch {
            let logged = self
                .db
                .query_row(
                    "SELECT EXISTS (SELECT 1 FROM fetches
                     WHERE blob = ?1 AND mailbox = ?2 AND uidvalidity = ?3 AND uid = ?4)",
                    params![hash, fetch.mailbox, fetch.uidvalidity, fetch.uid],
                    |r| r.get::<_, bool>(0),
                )
                .map_err(StoreError::sqlite("reading the fetch log"))
                .and_then(|known| {
                    if known {
                        return Ok(());
                    }
                    self.db
                        .execute(
                            "INSERT INTO fetches (mailbox, uidvalidity, uid, size, blob, day)
                             VALUES (?1, ?2, ?3, ?4, ?5, ?6)",
                            params![
                                fetch.mailbox,
                                fetch.uidvalidity,
                                fetch.uid,
                                raw.len() as i64,
                                hash,
                                fetch.day
                            ],
                        )
                        .map_err(StoreError::sqlite("logging a fetch"))?;
                    hook(Step::FetchLogged)
                        .map_err(|e| StoreError::io("logging a fetch", &self.dir, e))
                });
            if let Err(e) = logged {
                return Err(self.failed(e));
            }
        }
        Ok(hash)
    }

    fn insert(
        &mut self,
        message: &NewMessage<'_>,
        hash: Option<&str>,
    ) -> Result<LocalId, StoreError> {
        let dir = self.dir.clone();
        let tx = self
            .db
            .transaction()
            .map_err(StoreError::sqlite("starting a message's transaction"))?;
        let id = insert_rows(&tx, message, hash)?;
        hook(Step::InTransaction).map_err(|e| StoreError::io("storing a message", &dir, e))?;
        tx.commit()
            .map_err(StoreError::sqlite("committing a message"))?;
        hook(Step::Committed).map_err(|e| StoreError::io("storing a message", &dir, e))?;
        Ok(id)
    }

    /// The message already stored under the same identity.
    pub(crate) fn known(&self, message: &NewMessage<'_>) -> Result<Option<LocalId>, StoreError> {
        if let Some(gm) = message.gm_msgid {
            return self
                .db
                .query_row(
                    "SELECT id FROM messages WHERE gm_msgid = ?1",
                    params![gm_id(gm)],
                    |r| r.get(0),
                )
                .optional()
                .map(|id| id.map(LocalId))
                .map_err(StoreError::sqlite("looking for a known message"));
        }
        for at in &message.locations {
            let id: Option<i64> = self
                .db
                .query_row(
                    "SELECT l.message FROM locations l JOIN mailboxes b ON b.id = l.mailbox
                     WHERE b.name = ?1 AND b.uidvalidity = ?2 AND l.uid = ?3",
                    params![at.mailbox, at.validity.0.get(), at.uid.get()],
                    |r| r.get(0),
                )
                .optional()
                .map_err(StoreError::sqlite("looking for a known message"))?;
            if let Some(id) = id {
                return Ok(Some(LocalId(id)));
            }
        }
        Ok(None)
    }

    /// A known message's places it was not known at: on Gmail, the same
    /// message in another mailbox (SYNC-10).
    fn add_known_locations(&mut self, id: LocalId, locations: &[Uid]) -> Result<(), StoreError> {
        if locations.is_empty() {
            return Ok(());
        }
        let tx = self
            .db
            .transaction()
            .map_err(StoreError::sqlite("starting a message's transaction"))?;
        add_locations(&tx, id.0, locations)?;
        tx.commit()
            .map_err(StoreError::sqlite("committing a message's places"))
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

    /// An attachment's extracted text, or why there is none; its text
    /// replaces any earlier one in the index, and its verdict (`apart`,
    /// the caller's check of that text) joins its message's in the same
    /// transaction: nothing is searchable before it is checked.
    pub fn set_attachment_text(
        &mut self,
        id: AttachmentId,
        status: TextStatus,
        text: Option<&str>,
        apart: Apart,
    ) -> Result<(), StoreError> {
        let tx = self
            .db
            .transaction()
            .map_err(StoreError::sqlite("starting an attachment's transaction"))?;
        let message: i64 = tx
            .query_row(
                "UPDATE attachments SET text_status = ?2 WHERE id = ?1 RETURNING message",
                params![id.0, status.as_str()],
                |r| r.get(0),
            )
            .map_err(StoreError::sqlite("recording an attachment's text"))?;
        tx.execute(
            "DELETE FROM fts_attachments WHERE rowid = ?1",
            params![id.0],
        )
        .map_err(StoreError::sqlite("unindexing an attachment"))?;
        if let Some(text) = text {
            tx.execute(
                "INSERT INTO fts_attachments (rowid, text) VALUES (?1, ?2)",
                params![id.0, fold(text)],
            )
            .map_err(StoreError::sqlite("indexing an attachment"))?;
            // Checked under other rules than its message, the message is
            // checked again.
            tx.execute(
                "UPDATE messages SET apart = apart | ?2,
                    apart_version = CASE WHEN apart_version = ?3 THEN apart_version ELSE 0 END
                 WHERE id = ?1 AND (?2 & ~apart <> 0 OR apart_version <> ?3)",
                params![message, apart.reasons, apart.version],
            )
            .map_err(StoreError::sqlite("setting an attachment's message apart"))?;
        }
        tx.execute(
            "INSERT INTO changes (what, message) VALUES ('attachment', ?1)",
            params![message],
        )
        .map_err(StoreError::sqlite("recording a change"))?;
        tx.commit()
            .map_err(StoreError::sqlite("committing an attachment's text"))
    }

    /// The newest attachment whose text is still to read, of a message
    /// here whole and not damaged.
    pub fn next_pending_attachment(&self) -> Result<Option<PendingAttachment>, StoreError> {
        self.db
            .query_row(
                "SELECT a.id, a.message, a.part, a.name, a.type, a.size
                 FROM attachments a JOIN messages m ON m.id = a.message
                 WHERE a.text_status = 'pending' AND m.content = 'full' AND m.state != 'damaged'
                 ORDER BY a.id DESC LIMIT 1",
                [],
                |r| {
                    Ok(PendingAttachment {
                        id: AttachmentId(r.get(0)?),
                        message: LocalId(r.get(1)?),
                        part: r.get(2)?,
                        name: r.get(3)?,
                        mime_type: r.get(4)?,
                        size: r.get::<_, i64>(5)? as u64,
                    })
                },
            )
            .optional()
            .map_err(StoreError::sqlite("finding an attachment to read"))
    }

    /// A message's attachments, with their parts.
    pub fn attachments_of(&self, id: LocalId) -> Result<Vec<(AttachmentId, String)>, StoreError> {
        let mut statement = self
            .db
            .prepare("SELECT id, part FROM attachments WHERE message = ?1 ORDER BY id")
            .map_err(StoreError::sqlite("listing attachments"))?;
        statement
            .query_map(params![id.0], |r| Ok((AttachmentId(r.get(0)?), r.get(1)?)))
            .and_then(|rows| rows.collect())
            .map_err(StoreError::sqlite("listing attachments"))
    }

    /// The raw bytes, checked against their hash; a mismatch marks the
    /// message damaged, and nothing is returned.
    pub fn read_raw(&mut self, id: LocalId) -> Result<Vec<u8>, ReadError> {
        match read::raw(&self.db, &self.dir, id) {
            Err(ReadError::Damaged(id)) => {
                self.mark_damaged(&[id])?;
                Err(ReadError::Damaged(id))
            }
            other => other,
        }
    }

    fn mark_damaged(&mut self, ids: &[LocalId]) -> Result<(), StoreError> {
        let tx = self
            .db
            .transaction()
            .map_err(StoreError::sqlite("marking messages damaged"))?;
        for id in ids {
            tracing::warn!(
                message = id.0,
                "message damaged: its file is missing or altered"
            );
            tx.execute(
                "UPDATE messages SET state = 'damaged' WHERE id = ?1",
                params![id.0],
            )
            .and_then(|_| {
                tx.execute(
                    "INSERT INTO changes (what, message) VALUES ('damaged', ?1)",
                    params![id.0],
                )
            })
            .map_err(StoreError::sqlite("marking a message damaged"))?;
        }
        tx.commit()
            .map_err(StoreError::sqlite("marking messages damaged"))
    }

    /// Every blob hashed; messages whose file is missing or altered marked
    /// damaged (`hocus-owl check`, and tests). Reads the whole store: on
    /// demand only, never at each start.
    pub fn check(&mut self) -> Result<Checked, StoreError> {
        let mut checked = Checked::default();
        let blobs = self.dir.join(BLOBS);
        let mut good = HashSet::new();
        for path in blob_files(&blobs)? {
            let Some(hash) = hash_named(&path) else {
                continue;
            };
            match blob::read(&blobs, hash) {
                Ok(Read::Good(_)) => {
                    checked.good_blobs += 1;
                    good.insert(hash.to_owned());
                }
                Ok(Read::Missing | Read::Altered) => checked.altered_blobs += 1,
                Err(e) => return Err(StoreError::io("reading a blob", &path, e)),
            }
        }
        let mut statement = self
            .db
            .prepare("SELECT id, blob, state FROM messages ORDER BY id")
            .map_err(StoreError::sqlite("listing messages"))?;
        let rows: Vec<(i64, Option<String>, String)> = statement
            .query_map([], |r| Ok((r.get(0)?, r.get(1)?, r.get(2)?)))
            .and_then(|rows| rows.collect())
            .map_err(StoreError::sqlite("listing messages"))?;
        drop(statement);
        checked.messages = rows.len() as u64;
        // A header-only message has no file yet: nothing to check.
        checked.damaged = rows
            .iter()
            .filter(|(_, hash, _)| hash.as_ref().is_some_and(|h| !good.contains(h)))
            .map(|(id, _, _)| LocalId(*id))
            .collect();
        let newly: Vec<LocalId> = rows
            .iter()
            .filter(|(id, _, state)| {
                state != MessageState::Damaged.as_str() && checked.damaged.contains(&LocalId(*id))
            })
            .map(|(id, _, _)| LocalId(*id))
            .collect();
        self.mark_damaged(&newly)?;
        Ok(checked)
    }

    pub fn search(&self, query: &str, limit: u32) -> Result<Found, StoreError> {
        search::search(&self.db, query, limit)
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

pub(crate) fn insert_rows(
    tx: &Transaction<'_>,
    m: &NewMessage<'_>,
    hash: Option<&str>,
) -> Result<LocalId, StoreError> {
    let err = StoreError::sqlite;
    let thread = match m.gm_thrid {
        Some(thrid) => Some(gm_thread(tx, thrid)?),
        None => None,
    };
    let facts = Columns::of(m.facts.as_ref());
    let [automated, direct, source, title, auth, deceptive] = facts.values();
    tx.execute(
        "INSERT INTO messages (gm_msgid, gm_thrid, blob, size, internal_date, date, date_source,
                               message_id, subject, sender, flags, content, thread, in_reply_to,
                               damage, charset_guess, hidden_chars, parsed, snippet, apart,
                               apart_version, automated, direct, fold_source, fold_title, auth,
                               deceptive_links, facts_version)
         VALUES (?1, ?2, ?3, ?4, ?5, ?6, ?7, ?8, ?9, ?10, ?11, ?12, ?13, ?14, ?15, ?16, ?17, ?18,
                 ?19, ?20, ?21, ?22, ?23, ?24, ?25, ?26, ?27, ?28)",
        params![
            m.gm_msgid.map(gm_id),
            m.gm_thrid.map(|t| t as i64),
            hash,
            m.content.size() as i64,
            m.internal_date,
            m.date,
            m.date_source.as_str(),
            m.message_id,
            m.subject,
            m.sender,
            m.flags.join(" "),
            m.content.as_str(),
            thread,
            m.in_reply_to,
            m.damage.join(" "),
            m.charset_guess,
            m.hidden_chars as i64,
            m.parsed.as_str(),
            snippet(m),
            m.apart.reasons,
            m.apart.version,
            automated,
            direct,
            source,
            title,
            auth,
            deceptive,
            facts.version,
        ],
    )
    .map_err(err("storing a message"))?;
    let id = tx.last_insert_rowid();
    add_locations(tx, id, &m.locations)?;
    for label in &m.labels {
        tx.execute(
            "INSERT OR IGNORE INTO labels (message, label) VALUES (?1, ?2)",
            params![id, label],
        )
        .map_err(err("storing a label"))?;
    }
    add_parsed(tx, id, m)?;
    index(tx, id, m)?;
    tx.execute(
        "INSERT INTO changes (what, message) VALUES ('message', ?1)",
        params![id],
    )
    .map_err(err("recording a change"))?;
    Ok(LocalId(id))
}

/// The conversation of a Gmail thread id, made if new.
fn gm_thread(tx: &Transaction<'_>, thrid: u64) -> Result<i64, StoreError> {
    tx.query_row(
        "INSERT INTO threads (gm_thrid) VALUES (?1)
         ON CONFLICT (gm_thrid) DO UPDATE SET gm_thrid = excluded.gm_thrid RETURNING id",
        params![thrid as i64],
        |r| r.get(0),
    )
    .map_err(StoreError::sqlite("storing a conversation"))
}

/// Places on the server; one already known stays as it is.
pub(crate) fn add_locations(
    tx: &Transaction<'_>,
    id: i64,
    locations: &[Uid],
) -> Result<(), StoreError> {
    let err = StoreError::sqlite;
    for at in locations {
        tx.execute(
            "INSERT INTO mailboxes (name, uidvalidity) VALUES (?1, ?2) ON CONFLICT (name) DO NOTHING",
            params![at.mailbox, at.validity.0.get()],
        )
        .map_err(err("storing a mailbox"))?;
        tx.execute(
            "INSERT OR IGNORE INTO locations (message, mailbox, uid)
             SELECT ?1, id, ?3 FROM mailboxes WHERE name = ?2",
            params![id, at.mailbox, at.uid.get()],
        )
        .map_err(err("storing a message's place"))?;
    }
    Ok(())
}

/// What parsing found: addresses, references, attachments.
pub(crate) fn add_parsed(
    tx: &Transaction<'_>,
    id: i64,
    m: &NewMessage<'_>,
) -> Result<(), StoreError> {
    let err = StoreError::sqlite;
    for a in &m.addresses {
        tx.execute(
            "INSERT INTO addresses (message, role, name, address, normalised)
             VALUES (?1, ?2, ?3, ?4, ?5)",
            params![
                id,
                a.role.as_str(),
                a.name,
                a.address,
                a.address.trim().to_lowercase()
            ],
        )
        .map_err(err("storing an address"))?;
    }
    for (position, referenced) in m.references.iter().enumerate() {
        tx.execute(
            "INSERT INTO refs (message, position, referenced) VALUES (?1, ?2, ?3)",
            params![id, position as i64, referenced],
        )
        .map_err(err("storing a reference"))?;
    }
    for a in &m.attachments {
        tx.execute(
            "INSERT INTO attachments (message, part, name, type, size) VALUES (?1, ?2, ?3, ?4, ?5)",
            params![id, a.part, a.name, a.mime_type, a.size as i64],
        )
        .map_err(err("storing an attachment"))?;
    }
    Ok(())
}

/// The longest snippet, in characters (search-mcp.md, section 3).
pub const SNIPPET_CHARS: usize = 160;

/// What a list of results shows of a message's text: the first
/// [`SNIPPET_CHARS`] characters of its visible text, each run of white
/// space as one space. None while only its headers are here.
pub fn snippet(m: &NewMessage<'_>) -> Option<String> {
    match m.content {
        Content::Headers { .. } => None,
        Content::Full(_) => Some(
            m.visible_text
                .split_whitespace()
                .flat_map(|word| [" ", word])
                .skip(1)
                .flat_map(str::chars)
                .take(SNIPPET_CHARS)
                .collect(),
        ),
    }
}

/// The message's index entry; the caller has removed any earlier one.
pub(crate) fn index(tx: &Transaction<'_>, id: i64, m: &NewMessage<'_>) -> Result<(), StoreError> {
    let people = |roles: &[AddressRole]| {
        m.addresses
            .iter()
            .filter(|a| roles.contains(&a.role))
            .flat_map(|a| [a.name.as_deref().unwrap_or(""), a.address.as_str()])
            .collect::<Vec<_>>()
            .join(" ")
    };
    let sender = format!(
        "{} {}",
        m.sender,
        people(&[AddressRole::From, AddressRole::Sender])
    );
    let recipients = people(&[AddressRole::To, AddressRole::Cc, AddressRole::Bcc]);
    let names = m
        .attachments
        .iter()
        .filter_map(|a| a.name.as_deref())
        .collect::<Vec<_>>()
        .join(" ");
    tx.execute(
        "INSERT INTO fts_messages (rowid, subject, sender, recipients, body, attachments)
         VALUES (?1, ?2, ?3, ?4, ?5, ?6)",
        params![
            id,
            fold(&m.subject),
            fold(&sender),
            fold(&recipients),
            fold(&m.visible_text),
            fold(&names)
        ],
    )
    .map_err(StoreError::sqlite("indexing a message"))?;
    Ok(())
}

/// Gmail's ids are 64-bit unsigned; SQLite's integers signed: the bits are
/// kept as they are.
fn gm_id(id: GmMsgId) -> i64 {
    id.0 as i64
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

fn hashes(db: &Connection, sql: &str) -> Result<HashSet<String>, StoreError> {
    let mut statement = db
        .prepare(sql)
        .map_err(StoreError::sqlite("listing named blobs"))?;
    statement
        .query_map([], |r| r.get(0))
        .and_then(|rows| rows.collect())
        .map_err(StoreError::sqlite("listing named blobs"))
}

/// Every file under `blobs/<two hex>/`.
fn blob_files(blobs: &Path) -> Result<Vec<PathBuf>, StoreError> {
    let mut files = Vec::new();
    let list = |dir: &Path| {
        fs::read_dir(dir)
            .and_then(|entries| {
                entries
                    .map(|e| e.map(|e| e.path()))
                    .collect::<Result<Vec<_>, _>>()
            })
            .map_err(|e| StoreError::io("listing blobs", dir, e))
    };
    for sub in list(blobs)? {
        if sub.is_dir() {
            files.extend(list(&sub)?.into_iter().filter(|p| p.is_file()));
        }
    }
    Ok(files)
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
