//! What the copy asks of the store (copy.md, sections 6 and 12): headers
//! first, completed later in place; places gone or re-mapped; adopting
//! what a kill left; the queue of what is still to fetch whole; the copy's
//! own state. The budget's ledger is `ledger.rs`.

use std::num::NonZeroU32;

use owl_types::{LocalId, Uid, UidValidity};
use rusqlite::{OptionalExtension, params};

use crate::blob::{self, Read};
use crate::error::{PutError, StoreError};
use crate::faults::{self, Step, hook};
use crate::store::{
    Content, Fetch, NewMessage, Put, Store, StoreState, add_locations, add_parsed, index,
};
use crate::{BLOBS, MessageState};

/// The headers' phase's checkpoint: the lowest UID done in a mailbox,
/// committed with the batch it ends (SYNC-33).
pub type HeadersFloor = Uid;

/// A blob a kill left between its fetch log's row and its message's
/// completion: its bytes, to complete the message without fetching it.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Adoptable {
    pub message: LocalId,
    pub raw: Vec<u8>,
    pub fetch: Fetch,
}

/// A header-only message still to fetch whole, and where.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Queued {
    pub id: LocalId,
    pub at: Uid,
    /// RFC822.SIZE.
    pub size: u64,
    pub internal_date: i64,
}

/// Where the first copy is (copy.md, section 6).
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq)]
pub enum CopyPhase {
    #[default]
    NotStarted,
    Headers,
    /// The last 30 days, whole.
    Recent,
    /// The rest, newest first.
    Rest,
    Done,
}

impl CopyPhase {
    const ALL: [CopyPhase; 5] = [
        CopyPhase::NotStarted,
        CopyPhase::Headers,
        CopyPhase::Recent,
        CopyPhase::Rest,
        CopyPhase::Done,
    ];

    fn as_str(self) -> &'static str {
        match self {
            CopyPhase::NotStarted => "not_started",
            CopyPhase::Headers => "headers",
            CopyPhase::Recent => "recent",
            CopyPhase::Rest => "rest",
            CopyPhase::Done => "done",
        }
    }
}

/// The copy's state, kept across restarts: a paused copy stays paused.
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct SyncState {
    pub phase: CopyPhase,
    pub paused: bool,
    /// The survey's facts, as the sync writes them (JSON).
    pub survey: Option<String>,
    /// The warnings standing, as the sync writes them (JSON).
    pub warnings: Option<String>,
}

impl Store {
    /// A batch of header-only messages (the copy's first phase) and, with
    /// it, the mailbox's checkpoint, in one transaction. Each message's
    /// content is [`Content::Headers`].
    pub fn put_headers(
        &mut self,
        batch: &[NewMessage<'_>],
        floor: Option<&HeadersFloor>,
    ) -> Result<Vec<Put>, PutError> {
        if let StoreState::Paused(pause) = self.state {
            return Err(PutError::Paused(pause));
        }
        if batch
            .iter()
            .any(|m| !matches!(m.content, Content::Headers { .. }))
        {
            return Err(StoreError::Corrupt {
                doing: "storing headers",
                what: "a whole message in a batch of headers".to_owned(),
            }
            .into());
        }
        match self.headers_in_one(batch, floor) {
            Ok(puts) => Ok(puts),
            Err(e) => Err(self.failed(e)),
        }
    }

    fn headers_in_one(
        &mut self,
        batch: &[NewMessage<'_>],
        floor: Option<&HeadersFloor>,
    ) -> Result<Vec<Put>, StoreError> {
        let mut puts = Vec::with_capacity(batch.len());
        let known: Vec<Option<LocalId>> = batch
            .iter()
            .map(|m| self.known(m))
            .collect::<Result<_, _>>()?;
        let tx = self
            .db
            .transaction()
            .map_err(StoreError::sqlite("starting a batch of headers"))?;
        for (m, known) in batch.iter().zip(known) {
            puts.push(match known {
                Some(id) => {
                    add_locations(&tx, id.0, &m.locations)?;
                    Put::Known(id)
                }
                None => Put::Stored(crate::store::insert_rows(&tx, m, None)?),
            });
        }
        if let Some(floor) = floor {
            tx.execute(
                "INSERT INTO mailboxes (name, uidvalidity) VALUES (?1, ?2)
                 ON CONFLICT (name) DO NOTHING",
                params![floor.mailbox, floor.validity.0.get()],
            )
            .and_then(|_| {
                tx.execute(
                    "UPDATE mailboxes SET headers_floor = ?3 WHERE name = ?1 AND uidvalidity = ?2",
                    params![floor.mailbox, floor.validity.0.get(), floor.uid.get()],
                )
            })
            .map_err(StoreError::sqlite("recording the headers' checkpoint"))?;
        }
        tx.commit()
            .map_err(StoreError::sqlite("committing a batch of headers"))?;
        Ok(puts)
    }

    /// The headers' checkpoint of a mailbox under `validity`: the lowest
    /// UID done, if any.
    pub fn headers_floor(
        &self,
        mailbox: &str,
        validity: UidValidity,
    ) -> Result<Option<NonZeroU32>, StoreError> {
        self.db
            .query_row(
                "SELECT headers_floor FROM mailboxes WHERE name = ?1 AND uidvalidity = ?2",
                params![mailbox, validity.0.get()],
                |r| r.get::<_, Option<u32>>(0),
            )
            .optional()
            .map(|floor| floor.flatten().and_then(NonZeroU32::new))
            .map_err(StoreError::sqlite("reading the headers' checkpoint"))
    }

    /// A header-only message made whole in place: its blob in spike 10's
    /// order, the fetch log's row, then its row, what parsing found and its
    /// index entry, replaced in one transaction. `Known` when it was whole
    /// already.
    pub fn complete(&mut self, id: LocalId, message: &NewMessage<'_>) -> Result<Put, PutError> {
        faults::next_put();
        if let StoreState::Paused(pause) = self.state {
            return Err(PutError::Paused(pause));
        }
        let Content::Full(raw) = message.content else {
            return Err(StoreError::Corrupt {
                doing: "completing a message",
                what: "headers only".to_owned(),
            }
            .into());
        };
        let content: Option<String> = self
            .db
            .query_row(
                "SELECT content FROM messages WHERE id = ?1",
                params![id.0],
                |r| r.get(0),
            )
            .optional()
            .map_err(StoreError::sqlite("finding a message to complete"))?;
        match content.as_deref() {
            None => return Err(PutError::NoSuchMessage(id)),
            Some("full") => return Ok(Put::Known(id)),
            Some(_) => {}
        }
        let hash = self.write_blob(raw, message.fetch.as_ref())?;
        match self.fill(id, message, &hash) {
            Ok(()) => Ok(Put::Stored(id)),
            Err(e) => Err(self.failed(e)),
        }
    }

    fn fill(&mut self, id: LocalId, m: &NewMessage<'_>, hash: &str) -> Result<(), StoreError> {
        let err = StoreError::sqlite;
        let dir = self.dir.clone();
        let tx = self
            .db
            .transaction()
            .map_err(err("starting a message's transaction"))?;
        tx.execute(
            "UPDATE messages SET blob = ?2, size = ?3, content = 'full', date = ?4,
                date_source = ?5, message_id = ?6, subject = ?7, sender = ?8, in_reply_to = ?9,
                damage = ?10, charset_guess = ?11, hidden_chars = ?12, parsed = ?13
             WHERE id = ?1",
            params![
                id.0,
                hash,
                m.content.size() as i64,
                m.date,
                m.date_source.as_str(),
                m.message_id,
                m.subject,
                m.sender,
                m.in_reply_to,
                m.damage.join(" "),
                m.charset_guess,
                m.hidden_chars as i64,
                m.parsed.as_str(),
            ],
        )
        .map_err(err("completing a message"))?;
        // Whole, the message says more than its headers did: what they
        // gave is replaced, never doubled.
        for table in ["addresses", "refs"] {
            tx.execute(
                &format!("DELETE FROM {table} WHERE message = ?1"),
                params![id.0],
            )
            .map_err(err("replacing a message's parsed rows"))?;
        }
        add_parsed(&tx, id.0, m)?;
        tx.execute("DELETE FROM fts_messages WHERE rowid = ?1", params![id.0])
            .map_err(err("unindexing a message's headers"))?;
        index(&tx, id.0, m)?;
        tx.execute(
            "INSERT INTO changes (what, message) VALUES ('message', ?1)",
            params![id.0],
        )
        .map_err(err("recording a change"))?;
        hook(Step::InTransaction).map_err(|e| StoreError::io("completing a message", &dir, e))?;
        tx.commit().map_err(err("committing a message"))?;
        hook(Step::Committed).map_err(|e| StoreError::io("completing a message", &dir, e))?;
        Ok(())
    }

    /// Blobs only the fetch log names whose place is a header-only
    /// message's: a kill came between the two. Their bytes, checked
    /// against their hash, to complete each without a fetch (copy.md,
    /// "Resuming").
    pub fn adoptable(&self) -> Result<Vec<Adoptable>, StoreError> {
        let mut statement = self
            .db
            .prepare(
                "SELECT DISTINCT m.id, f.blob, f.mailbox, f.uidvalidity, f.uid, f.day
                 FROM fetches f
                 JOIN mailboxes b ON b.name = f.mailbox AND b.uidvalidity = f.uidvalidity
                 JOIN locations l ON l.mailbox = b.id AND l.uid = f.uid
                 JOIN messages m ON m.id = l.message
                 WHERE m.content = 'headers'
                   AND NOT EXISTS (SELECT 1 FROM messages x WHERE x.blob = f.blob)
                 ORDER BY m.id",
            )
            .map_err(StoreError::sqlite("finding blobs to adopt"))?;
        let rows: Vec<(i64, String, Fetch)> = statement
            .query_map([], |r| {
                Ok((
                    r.get(0)?,
                    r.get(1)?,
                    Fetch {
                        mailbox: r.get(2)?,
                        uidvalidity: r.get(3)?,
                        uid: r.get(4)?,
                        day: r.get(5)?,
                    },
                ))
            })
            .and_then(|rows| rows.collect())
            .map_err(StoreError::sqlite("finding blobs to adopt"))?;
        let blobs = self.dir.join(BLOBS);
        let mut found = Vec::with_capacity(rows.len());
        for (id, hash, fetch) in rows {
            match blob::read(&blobs, &hash) {
                Ok(Read::Good(raw)) => found.push(Adoptable {
                    message: LocalId(id),
                    raw,
                    fetch,
                }),
                // Fetched again, as if never fetched.
                Ok(Read::Missing | Read::Altered) => {
                    tracing::warn!(message = id, "a fetch-logged blob is missing or altered");
                }
                Err(e) => {
                    return Err(StoreError::io(
                        "reading a blob to adopt",
                        blob::path_of(&blobs, &hash),
                        e,
                    ));
                }
            }
        }
        Ok(found)
    }

    /// A place on the server is gone. The message stays, searchable; with
    /// no place left it is marked `deleted_on_server` (SYNC-01). Absence
    /// is never a deletion here.
    pub fn mark_gone(&mut self, at: &Uid) -> Result<Option<LocalId>, StoreError> {
        let err = StoreError::sqlite;
        let tx = self
            .db
            .transaction()
            .map_err(err("starting a place's removal"))?;
        let message: Option<i64> = tx
            .query_row(
                "DELETE FROM locations
                 WHERE mailbox = (SELECT id FROM mailboxes WHERE name = ?1 AND uidvalidity = ?2)
                   AND uid = ?3
                 RETURNING message",
                params![at.mailbox, at.validity.0.get(), at.uid.get()],
                |r| r.get(0),
            )
            .optional()
            .map_err(err("removing a place"))?;
        let Some(message) = message else {
            return Ok(None);
        };
        tx.execute(
            "UPDATE messages SET state = ?2 WHERE id = ?1 AND state = 'present'
               AND NOT EXISTS (SELECT 1 FROM locations WHERE message = ?1)",
            params![message, MessageState::DeletedOnServer.as_str()],
        )
        .map_err(err("marking a message gone from the server"))?;
        tx.execute(
            "INSERT INTO changes (what, message) VALUES ('place', ?1)",
            params![message],
        )
        .map_err(err("recording a change"))?;
        tx.commit().map_err(err("committing a place's removal"))?;
        Ok(Some(LocalId(message)))
    }

    /// A mailbox's UIDVALIDITY changed (SYNC-02): its places are replaced
    /// by the ones the sync matched, under the new UIDVALIDITY, its
    /// HIGHESTMODSEQ and checkpoint forgotten, in one transaction. No
    /// message is removed nor marked.
    pub fn remap(
        &mut self,
        mailbox: &str,
        validity: UidValidity,
        matched: &[(LocalId, NonZeroU32)],
    ) -> Result<(), StoreError> {
        let err = StoreError::sqlite;
        let tx = self.db.transaction().map_err(err("starting a re-map"))?;
        let id: i64 = tx
            .query_row(
                "INSERT INTO mailboxes (name, uidvalidity) VALUES (?1, ?2)
                 ON CONFLICT (name) DO UPDATE SET uidvalidity = excluded.uidvalidity,
                     highestmodseq = NULL, uidnext = NULL, headers_floor = NULL,
                     exists_seen = NULL, last_full_read = NULL
                 RETURNING id",
                params![mailbox, validity.0.get()],
                |r| r.get(0),
            )
            .map_err(err("re-mapping a mailbox"))?;
        tx.execute("DELETE FROM locations WHERE mailbox = ?1", params![id])
            .map_err(err("forgetting a mailbox's old places"))?;
        for (message, uid) in matched {
            tx.execute(
                "INSERT INTO locations (message, mailbox, uid) VALUES (?1, ?2, ?3)",
                params![message.0, id, uid.get()],
            )
            .map_err(err("re-mapping a place"))?;
        }
        tx.commit().map_err(err("committing a re-map"))
    }

    /// The header-only messages to fetch whole next, newest first: those
    /// with an INTERNALDATE at `since` or later (all when `None`), in a
    /// synced mailbox other than Junk (choice 3), at most `max_messages`
    /// and `max_bytes` (one at least, however big).
    pub fn queue(
        &self,
        since: Option<i64>,
        max_messages: usize,
        max_bytes: u64,
    ) -> Result<Vec<Queued>, StoreError> {
        let mut statement = self
            .db
            .prepare(
                "SELECT m.id, m.size, m.internal_date, b.name, b.uidvalidity, l.uid
                 FROM messages m
                 JOIN locations l ON l.message = m.id
                 JOIN mailboxes b ON b.id = l.mailbox
                 WHERE m.content = 'headers' AND m.state = 'present' AND m.internal_date >= ?1
                   AND b.synced = 1 AND b.uidvalidity IS NOT NULL
                   AND coalesce(b.special_use, '') <> '\\Junk'
                 ORDER BY m.internal_date DESC, m.id DESC, b.id",
            )
            .map_err(StoreError::sqlite("reading the copy's queue"))?;
        let mut rows = statement
            .query(params![since.unwrap_or(i64::MIN)])
            .map_err(StoreError::sqlite("reading the copy's queue"))?;
        let mut queue: Vec<Queued> = Vec::new();
        let mut bytes = 0u64;
        while let Some(r) = rows
            .next()
            .map_err(StoreError::sqlite("reading the copy's queue"))?
        {
            let id = LocalId(r.get(0).map_err(StoreError::sqlite("reading the queue"))?);
            if queue.last().is_some_and(|q| q.id == id) {
                continue;
            }
            let size = r
                .get::<_, i64>(1)
                .map_err(StoreError::sqlite("reading the queue"))? as u64;
            if queue.len() >= max_messages
                || (!queue.is_empty() && bytes.saturating_add(size) > max_bytes)
            {
                break;
            }
            let (validity, uid): (u32, u32) = (
                r.get(4).map_err(StoreError::sqlite("reading the queue"))?,
                r.get(5).map_err(StoreError::sqlite("reading the queue"))?,
            );
            let (Some(validity), Some(uid)) = (NonZeroU32::new(validity), NonZeroU32::new(uid))
            else {
                continue;
            };
            bytes = bytes.saturating_add(size);
            queue.push(Queued {
                id,
                at: Uid {
                    mailbox: r.get(3).map_err(StoreError::sqlite("reading the queue"))?,
                    validity: UidValidity(validity),
                    uid,
                },
                size,
                internal_date: r.get(2).map_err(StoreError::sqlite("reading the queue"))?,
            });
        }
        Ok(queue)
    }

    pub fn sync_state(&self) -> Result<SyncState, StoreError> {
        let (phase, paused, survey, warnings): (String, bool, Option<String>, Option<String>) =
            self.db
                .query_row(
                    "SELECT phase, paused, survey, warnings FROM sync_state WHERE id = 1",
                    [],
                    |r| Ok((r.get(0)?, r.get(1)?, r.get(2)?, r.get(3)?)),
                )
                .map_err(StoreError::sqlite("reading the copy's state"))?;
        let phase = CopyPhase::ALL
            .into_iter()
            .find(|p| p.as_str() == phase)
            .ok_or(StoreError::Corrupt {
                doing: "reading the copy's state",
                what: phase,
            })?;
        Ok(SyncState {
            phase,
            paused,
            survey,
            warnings,
        })
    }

    pub fn set_sync_state(&mut self, state: &SyncState) -> Result<(), StoreError> {
        self.db
            .execute(
                "UPDATE sync_state SET phase = ?1, paused = ?2, survey = ?3, warnings = ?4
                 WHERE id = 1",
                params![
                    state.phase.as_str(),
                    state.paused,
                    state.survey,
                    state.warnings
                ],
            )
            .map(|_| ())
            .map_err(StoreError::sqlite("recording the copy's state"))
    }

    /// Which way of deciding visible text built the index.
    pub fn visible_version(&self) -> Result<i64, StoreError> {
        self.db
            .query_row("SELECT visible_version FROM meta WHERE id = 1", [], |r| {
                r.get(0)
            })
            .map_err(StoreError::sqlite("reading the visible text's version"))
    }
}
