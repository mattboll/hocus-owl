//! What the writer and the readers both read.

use std::path::Path;

use owl_types::LocalId;
use rusqlite::{Connection, OptionalExtension, params};

use crate::blob::{self, Read};
use crate::error::{ReadError, StoreError};

/// What the store knows of a message's place on the server, and of its
/// file here.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum MessageState {
    Present,
    /// Gone from the server: kept, searchable, marked (SYNC-01).
    DeletedOnServer,
    /// Its file is missing or altered: never served.
    Damaged,
}

impl MessageState {
    pub fn as_str(self) -> &'static str {
        match self {
            MessageState::Present => "present",
            MessageState::DeletedOnServer => "deleted_on_server",
            MessageState::Damaged => "damaged",
        }
    }

    pub(crate) fn parse(s: &str) -> Option<MessageState> {
        [
            MessageState::Present,
            MessageState::DeletedOnServer,
            MessageState::Damaged,
        ]
        .into_iter()
        .find(|state| state.as_str() == s)
    }
}

/// The message's blob: `None` when there is no such message,
/// `Some(None)` while only its headers are here.
pub(crate) fn blob_of(db: &Connection, id: LocalId) -> Result<Option<Option<String>>, StoreError> {
    db.query_row(
        "SELECT blob FROM messages WHERE id = ?1",
        params![id.0],
        |r| r.get(0),
    )
    .optional()
    .map_err(StoreError::sqlite("finding a message's blob"))
}

/// The raw bytes, if they hash to their name. `Err(Damaged)` otherwise:
/// the writer marks the message, a reader only says so.
pub(crate) fn raw(db: &Connection, store: &Path, id: LocalId) -> Result<Vec<u8>, ReadError> {
    let hash = blob_of(db, id)?
        .ok_or(ReadError::NoSuchMessage(id))?
        .ok_or(ReadError::HeadersOnly(id))?;
    let blobs = store.join(crate::BLOBS);
    match blob::read(&blobs, &hash) {
        Ok(Read::Good(raw)) => Ok(raw),
        Ok(Read::Missing | Read::Altered) => Err(ReadError::Damaged(id)),
        Err(e) => Err(StoreError::io("reading a blob", blob::path_of(&blobs, &hash), e).into()),
    }
}

pub(crate) fn state(db: &Connection, id: LocalId) -> Result<Option<MessageState>, StoreError> {
    let s: Option<String> = db
        .query_row(
            "SELECT state FROM messages WHERE id = ?1",
            params![id.0],
            |r| r.get(0),
        )
        .optional()
        .map_err(StoreError::sqlite("reading a message's state"))?;
    Ok(s.as_deref().and_then(MessageState::parse))
}

pub(crate) fn count(db: &Connection) -> Result<u64, StoreError> {
    db.query_row("SELECT count(*) FROM messages", [], |r| r.get::<_, i64>(0))
        .map(|n| n as u64)
        .map_err(StoreError::sqlite("counting messages"))
}
