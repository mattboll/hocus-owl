//! The one deletion of mail on this computer (triage.md, section 12,
//! "Safety", case 2): a message the user himself put in the Trash, which
//! the server then purged, is erased from the copy. Absence on a server is
//! never a deletion for anything else: this call refuses unless the
//! journal shows the user's own `trash`, done, as the message's last
//! gesture. That the server purged it (a complete enumeration ended by a
//! tagged OK finds it nowhere) is the sync's to know.

use std::fmt;

use owl_types::LocalId;
use rusqlite::{OptionalExtension, params};

use super::{ChangeKind, RecordState, TargetState, add_change, last_seq};
use crate::BLOBS;
use crate::blob::path_of;
use crate::error::StoreError;
use crate::store::Store;

/// A message erased.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Erased {
    pub message: LocalId,
    /// Its file went with it: no other message names its bytes.
    pub blob_removed: bool,
    pub seq: i64,
}

/// Why a message is kept.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Kept {
    NoSuchMessage,
    /// No record of the user's here put it in the Trash: never trashed, or
    /// trashed elsewhere (the phone, the web page).
    NotTrashedHere,
    /// The user's `trash` is not done on the server.
    TrashNotDone,
    /// A gesture came after the user's `trash`: undone, put back, or any
    /// other.
    TouchedSince,
}

impl fmt::Display for Kept {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.write_str(match self {
            Kept::NoSuchMessage => "there is no such message",
            Kept::NotTrashedHere => "the user did not put it in the Trash here",
            Kept::TrashNotDone => "its trash is not done on the server",
            Kept::TouchedSince => "a gesture came after its trash",
        })
    }
}

#[derive(Debug)]
pub enum EraseError {
    Kept(Kept),
    Store(StoreError),
}

impl fmt::Display for EraseError {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            EraseError::Kept(why) => write!(f, "the message is kept: {why}"),
            EraseError::Store(e) => write!(f, "the message could not be erased: {e}"),
        }
    }
}

impl std::error::Error for EraseError {
    fn source(&self) -> Option<&(dyn std::error::Error + 'static)> {
        match self {
            EraseError::Kept(_) => None,
            EraseError::Store(e) => Some(e),
        }
    }
}

impl From<StoreError> for EraseError {
    fn from(e: StoreError) -> Self {
        EraseError::Store(e)
    }
}

impl Store {
    /// Erases a message the user trashed and the server purged: its rows,
    /// its index entries, in one transaction; then its file, once no row
    /// names it (a kill before leaves an orphan the next start sweeps).
    /// Its records stay, for diagnosis; its id is never given again.
    pub fn erase(&mut self, message: LocalId) -> Result<Erased, EraseError> {
        let why = self.kept(message)?;
        if let Some(why) = why {
            tracing::info!(message = message.0, why = %why, "message kept, not erased");
            return Err(EraseError::Kept(why));
        }
        let tx = self
            .db
            .transaction()
            .map_err(StoreError::sqlite("starting an erase"))?;
        let blob: Option<String> = tx
            .query_row(
                "SELECT blob FROM messages WHERE id = ?1",
                params![message.0],
                |r| r.get(0),
            )
            .map_err(StoreError::sqlite("reading a message to erase"))?;
        let err = || StoreError::sqlite("erasing a message");
        tx.execute(
            "DELETE FROM fts_attachments
             WHERE rowid IN (SELECT id FROM attachments WHERE message = ?1)",
            params![message.0],
        )
        .map_err(err())?;
        for table in ["attachments", "addresses", "labels", "locations", "refs"] {
            tx.execute(
                &format!("DELETE FROM {table} WHERE message = ?1"),
                params![message.0],
            )
            .map_err(err())?;
        }
        tx.execute(
            "DELETE FROM fts_messages WHERE rowid = ?1",
            params![message.0],
        )
        .map_err(err())?;
        tx.execute("DELETE FROM messages WHERE id = ?1", params![message.0])
            .map_err(err())?;
        // Its bytes, unless another message has the same: the fetch log's
        // rows for them go too, or the sweep would keep them to adopt.
        let orphan = match &blob {
            Some(hash) => {
                let named: bool = tx
                    .query_row(
                        "SELECT EXISTS (SELECT 1 FROM messages WHERE blob = ?1)",
                        params![hash],
                        |r| r.get(0),
                    )
                    .map_err(err())?;
                if !named {
                    tx.execute("DELETE FROM fetches WHERE blob = ?1", params![hash])
                        .map_err(err())?;
                }
                (!named).then_some(hash.clone())
            }
            None => None,
        };
        add_change(&tx, ChangeKind::Erased, Some(message), None)?;
        tx.commit()
            .map_err(StoreError::sqlite("committing an erase"))?;
        let mut blob_removed = false;
        if let Some(hash) = orphan {
            let path = path_of(&self.dir.join(BLOBS), &hash);
            match std::fs::remove_file(&path) {
                Ok(()) => blob_removed = true,
                // The next start's sweep removes it: no row names it.
                Err(e) => tracing::warn!(
                    error = %e,
                    path = %path.display(),
                    "an erased message's file left for the sweep"
                ),
            }
        }
        tracing::info!(
            message = message.0,
            "message the user trashed, purged by the server: erased"
        );
        Ok(Erased {
            message,
            blob_removed,
            seq: last_seq(&self.db)?,
        })
    }

    /// Why `message` must be kept, if it must: its last gesture here, not
    /// cancelled, must be the user's own `trash`, done for it.
    fn kept(&self, message: LocalId) -> Result<Option<Kept>, StoreError> {
        let exists: bool = self
            .db
            .query_row(
                "SELECT EXISTS (SELECT 1 FROM messages WHERE id = ?1)",
                params![message.0],
                |r| r.get(0),
            )
            .map_err(StoreError::sqlite("finding a message to erase"))?;
        if !exists {
            return Ok(Some(Kept::NoSuchMessage));
        }
        let last: Option<(String, String, String, String)> = self
            .db
            .query_row(
                "SELECT j.kind, j.actor, j.state, t.state
                 FROM journal_targets t JOIN journal j ON j.id = t.record
                 WHERE t.message = ?1 AND j.state <> 'cancelled'
                 ORDER BY j.id DESC LIMIT 1",
                params![message.0],
                |r| Ok((r.get(0)?, r.get(1)?, r.get(2)?, r.get(3)?)),
            )
            .optional()
            .map_err(StoreError::sqlite("reading a message's last gesture"))?;
        let trashed_here: bool = self
            .db
            .query_row(
                "SELECT EXISTS (SELECT 1 FROM journal_targets t JOIN journal j ON j.id = t.record
                                WHERE t.message = ?1 AND j.kind = 'trash' AND j.actor = 'user'
                                  AND j.state <> 'cancelled')",
                params![message.0],
                |r| r.get(0),
            )
            .map_err(StoreError::sqlite("reading a message's gestures"))?;
        let Some((kind, actor, state, target)) = last else {
            return Ok(Some(Kept::NotTrashedHere));
        };
        if kind != "trash" || actor != "user" {
            return Ok(Some(if trashed_here {
                Kept::TouchedSince
            } else {
                Kept::NotTrashedHere
            }));
        }
        let state = RecordState::parse(&state)
            .ok_or_else(|| super::bad_row("reading a message's last gesture")(state))?;
        let target = TargetState::parse(&target)
            .ok_or_else(|| super::bad_row("reading a message's last gesture")(target))?;
        Ok(match (state, target) {
            (RecordState::Done, TargetState::Done) => None,
            (RecordState::Undone, _) => Some(Kept::TouchedSince),
            _ => Some(Kept::TrashNotDone),
        })
    }
}
