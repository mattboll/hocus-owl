//! The store's files: recovery at start (`tmp/` emptied, orphan blobs
//! swept), a message's raw bytes checked as they are read, and the full
//! check of every blob.

use std::collections::HashSet;
use std::fs;

use std::path::{Path, PathBuf};

use owl_types::LocalId;
use rusqlite::{Connection, params};

use super::Store;
use crate::blob::{self, Read, hash_named};
use crate::error::{ReadError, StoreError};
use crate::read::{self, MessageState};
use crate::{BLOBS, TMP};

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
    /// Blobs only drafts and the outbox name: their versions, files and
    /// sends.
    pub draft_blobs: u64,
    /// Sends left `submitting` when the writer stopped: `unknown` now,
    /// never sent again by themselves (SYNC-20).
    pub sends_unknown: u64,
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

impl Store {
    /// `tmp/` emptied; files no row names swept, except those the fetch
    /// log names; gestures left recorded shown. Runs in the writer before
    /// any write, never beside one.
    pub(super) fn recover(&mut self) -> Result<Recovered, StoreError> {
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
        let drafted = hashes(&self.db, crate::drafts::BLOBS_NAMED)?;
        for path in blob_files(&self.dir.join(BLOBS))? {
            let Some(hash) = hash_named(&path) else {
                tracing::warn!(path = %path.display(), "not a blob: left alone");
                continue;
            };
            if messages.contains(hash) {
                done.blobs += 1;
            } else if fetched.contains(hash) {
                done.fetch_logged_kept += 1;
            } else if drafted.contains(hash) {
                done.draft_blobs += 1;
            } else {
                fs::remove_file(&path)
                    .map_err(|e| StoreError::io("sweeping an orphan blob", &path, e))?;
                done.orphans_swept += 1;
            }
        }
        done.records_resumed = self.resume_records()?;
        done.sends_unknown = self.resume_sends()?;
        if done != Recovered::default() {
            tracing::info!(
                tmp_removed = done.tmp_removed,
                orphans_swept = done.orphans_swept,
                fetch_logged_kept = done.fetch_logged_kept,
                blobs = done.blobs,
                records_resumed = done.records_resumed,
                draft_blobs = done.draft_blobs,
                sends_unknown = done.sends_unknown,
                "store recovered"
            );
        }
        Ok(done)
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
