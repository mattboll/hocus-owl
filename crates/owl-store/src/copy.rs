//! What the copy asks of the store (copy.md, sections 6 and 12): headers
//! first, completed later in place; places gone or re-mapped; adopting
//! what a kill left; the queue of what is still to fetch whole; the copy's
//! own state. The budget's ledger is `ledger.rs`.

use std::num::NonZeroU32;

use owl_types::{GmMsgId, LocalId, Uid, UidValidity};
use rusqlite::{OptionalExtension, params};

use crate::blob::{self, Read};
use crate::error::{PutError, StoreError};
use crate::facts::Columns;
use crate::faults::{self, Step, hook};
use crate::store::{
    Arrival, Content, Fetch, NewMessage, Put, Store, StoreState, add_locations, add_parsed, index,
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
    pub internal_date: i64,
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

/// Where a message the user wants whole now is (`fetch_now`).
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum WantedAt {
    /// Whole already.
    Whole,
    /// Header-only, at this place.
    At(Queued),
    /// Header-only, at no place the copy knows: gone from the server, or
    /// in a mailbox not located yet.
    Nowhere,
    /// No such message.
    Missing,
}

/// A mailbox as LIST gave it.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct Listed<'a> {
    /// Its name on the wire.
    pub name: &'a str,
    /// `\All`, `\Trash`…
    pub special_use: Option<&'a str>,
    /// Whether the copy takes its messages; located only, it does not.
    pub synced: bool,
}

/// A message at one of a mailbox's places.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Placed {
    pub id: LocalId,
    pub uid: u32,
    pub gm_msgid: Option<GmMsgId>,
    pub message_id: Option<String>,
    /// RFC822.SIZE, or the bytes' length once whole: the same.
    pub size: u64,
    pub internal_date: i64,
}

/// How far the copy is, for its panel: [`Store::copy_progress`].
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq)]
pub struct CopyProgress {
    /// Every message listed, by its headers at least.
    pub listed: u64,
    /// Whole, and waiting to be fetched whole, of the last 30 days.
    pub recent_full: u64,
    pub recent_waiting: u64,
    /// The same, older.
    pub rest_full: u64,
    pub rest_waiting: u64,
    /// The server's sizes of the whole messages, and of those waiting.
    pub full_bytes: u64,
    pub waiting_bytes: u64,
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

/// Whether the copy walks a re-mapped mailbox's headers again.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Walk {
    /// Every UID the server shows was matched: nothing to walk.
    Done,
    /// UIDs left unmatched, or none looked at: walked again from the top.
    Again,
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
        self.put_headers_as(batch, floor, Arrival::Copied)
    }

    /// New mail keeping up found, by its headers: as [`Store::put_headers`]
    /// without a checkpoint, each message stored new to the user, so it may
    /// notify (daily-use.md, section 1.1, rule 2). One already here stays
    /// as it was.
    pub fn put_arrived(&mut self, batch: &[NewMessage<'_>]) -> Result<Vec<Put>, PutError> {
        self.put_headers_as(batch, None, Arrival::New)
    }

    fn put_headers_as(
        &mut self,
        batch: &[NewMessage<'_>],
        floor: Option<&HeadersFloor>,
        arrival: Arrival,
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
        match self.headers_in_one(batch, floor, arrival) {
            Ok(puts) => Ok(puts),
            Err(e) => Err(self.failed(e)),
        }
    }

    fn headers_in_one(
        &mut self,
        batch: &[NewMessage<'_>],
        floor: Option<&HeadersFloor>,
        arrival: Arrival,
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
                None => Put::Stored(crate::store::insert_rows(&tx, m, None, arrival)?),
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
        let facts = Columns::of(m.facts.as_ref());
        let [
            automated,
            direct,
            source,
            title,
            auth,
            deceptive,
            unsubscribe,
        ] = facts.values();
        tx.execute(
            "UPDATE messages SET blob = ?2, size = ?3, content = 'full', date = ?4,
                date_source = ?5, message_id = ?6, subject = ?7, sender = ?8, in_reply_to = ?9,
                damage = ?10, charset_guess = ?11, hidden_chars = ?12, parsed = ?13,
                snippet = ?14, apart = ?15, apart_version = ?16, automated = ?17, direct = ?18,
                fold_source = ?19, fold_title = ?20, auth = ?21, deceptive_links = ?22,
                facts_version = ?23, unsubscribe = ?24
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
                crate::store::snippet(m),
                m.apart.reasons,
                m.apart.version,
                automated,
                direct,
                source,
                title,
                auth,
                deceptive,
                facts.version,
                unsubscribe,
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
            "INSERT INTO changes (what, message) VALUES ('whole', ?1)",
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
                "SELECT DISTINCT m.id, f.blob, f.mailbox, f.uidvalidity, f.uid, f.day,
                        m.internal_date
                 FROM fetches f
                 JOIN mailboxes b ON b.name = f.mailbox AND b.uidvalidity = f.uidvalidity
                 JOIN locations l ON l.mailbox = b.id AND l.uid = f.uid
                 JOIN messages m ON m.id = l.message
                 WHERE m.content = 'headers'
                   AND NOT EXISTS (SELECT 1 FROM messages x WHERE x.blob = f.blob)
                 ORDER BY m.id",
            )
            .map_err(StoreError::sqlite("finding blobs to adopt"))?;
        let rows: Vec<(i64, String, Fetch, i64)> = statement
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
                    r.get(6)?,
                ))
            })
            .and_then(|rows| rows.collect())
            .map_err(StoreError::sqlite("finding blobs to adopt"))?;
        let blobs = self.dir.join(BLOBS);
        let mut found = Vec::with_capacity(rows.len());
        for (id, hash, fetch, internal_date) in rows {
            match blob::read(&blobs, &hash) {
                Ok(Read::Good(raw)) => found.push(Adoptable {
                    message: LocalId(id),
                    raw,
                    fetch,
                    internal_date,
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
    /// HIGHESTMODSEQ forgotten and its headers' checkpoint set by `walk`,
    /// in one transaction. No message is removed nor marked. Not a
    /// message's write: a store paused for its disk takes it.
    pub fn remap(
        &mut self,
        mailbox: &str,
        validity: UidValidity,
        matched: &[(LocalId, NonZeroU32)],
        walk: Walk,
    ) -> Result<(), StoreError> {
        let err = StoreError::sqlite;
        let floor = match walk {
            Walk::Done => Some(1),
            Walk::Again => None,
        };
        let tx = self.db.transaction().map_err(err("starting a re-map"))?;
        let id: i64 = tx
            .query_row(
                "INSERT INTO mailboxes (name, uidvalidity, headers_floor) VALUES (?1, ?2, ?3)
                 ON CONFLICT (name) DO UPDATE SET uidvalidity = excluded.uidvalidity,
                     highestmodseq = NULL, uidnext = NULL,
                     headers_floor = excluded.headers_floor,
                     exists_seen = NULL, last_full_read = NULL
                 RETURNING id",
                params![mailbox, validity.0.get(), floor],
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

    /// Where the message `id` is, for fetching it whole now: any synced
    /// place, Junk's included (the user opened it).
    pub fn wanted_at(&self, id: LocalId) -> Result<WantedAt, StoreError> {
        let err = StoreError::sqlite("finding a message to fetch whole");
        let content: Option<String> = self
            .db
            .query_row(
                "SELECT content FROM messages WHERE id = ?1",
                params![id.0],
                |r| r.get(0),
            )
            .optional()
            .map_err(err)?;
        match content.as_deref() {
            None => return Ok(WantedAt::Missing),
            Some("headers") => {}
            Some(_) => return Ok(WantedAt::Whole),
        }
        let found: Option<(i64, i64, String, u32, u32)> = self
            .db
            .query_row(
                "SELECT m.size, m.internal_date, b.name, b.uidvalidity, l.uid
                 FROM messages m
                 JOIN locations l ON l.message = m.id
                 JOIN mailboxes b ON b.id = l.mailbox
                 WHERE m.id = ?1 AND m.state = 'present'
                   AND b.synced = 1 AND b.uidvalidity IS NOT NULL
                 ORDER BY coalesce(b.special_use, '') = '\\Junk', b.id
                 LIMIT 1",
                params![id.0],
                |r| Ok((r.get(0)?, r.get(1)?, r.get(2)?, r.get(3)?, r.get(4)?)),
            )
            .optional()
            .map_err(StoreError::sqlite("finding a message to fetch whole"))?;
        let Some((size, internal_date, mailbox, validity, uid)) = found else {
            return Ok(WantedAt::Nowhere);
        };
        let (Some(validity), Some(uid)) = (NonZeroU32::new(validity), NonZeroU32::new(uid)) else {
            return Ok(WantedAt::Nowhere);
        };
        Ok(WantedAt::At(Queued {
            id,
            at: Uid {
                mailbox,
                validity: UidValidity(validity),
                uid,
            },
            size: size as u64,
            internal_date,
        }))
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

    /// The mailboxes LIST gave, with their special use and whether the
    /// copy takes them, in one transaction; one LIST left out is no longer
    /// synced (a label renamed or hidden), and nothing of it is removed.
    pub fn mailboxes_listed(&mut self, listed: &[Listed<'_>]) -> Result<(), StoreError> {
        let err = StoreError::sqlite;
        let tx = self
            .db
            .transaction()
            .map_err(err("starting the mailboxes' list"))?;
        tx.execute("UPDATE mailboxes SET synced = 0", [])
            .map_err(err("recording the mailboxes' list"))?;
        for m in listed {
            tx.execute(
                "INSERT INTO mailboxes (name, special_use, synced) VALUES (?1, ?2, ?3)
                 ON CONFLICT (name) DO UPDATE SET special_use = excluded.special_use,
                     synced = excluded.synced",
                params![m.name, m.special_use, m.synced],
            )
            .map_err(err("recording a mailbox"))?;
        }
        tx.commit().map_err(err("committing the mailboxes' list"))
    }

    /// The names of the mailboxes with a special use (`\All`, `\Sent`…),
    /// as the server lists them: on Gmail they follow the account's
    /// language (spike 6).
    pub fn special_mailboxes(&self) -> Result<Vec<String>, StoreError> {
        crate::journal::special_names(&self.db, None)
    }

    /// The mailbox with the special use `special` (`\All`), by the name the
    /// server lists it under; `None` before the copy listed one.
    pub fn mailbox_of_use(&self, special: &str) -> Result<Option<String>, StoreError> {
        self.db
            .query_row(
                "SELECT name FROM mailboxes WHERE special_use = ?1 ORDER BY name LIMIT 1",
                params![special],
                |r| r.get(0),
            )
            .optional()
            .map_err(StoreError::sqlite("finding a special mailbox"))
    }

    /// The UIDVALIDITY the store knows `mailbox` under, set to `seen` when
    /// it knew none. Another one than `seen` means the server changed it:
    /// the caller re-maps ([`Store::remap`]), never wipes (SYNC-02).
    pub fn mailbox_validity(
        &mut self,
        mailbox: &str,
        seen: UidValidity,
    ) -> Result<UidValidity, StoreError> {
        let stored: u32 = self
            .db
            .query_row(
                "INSERT INTO mailboxes (name, uidvalidity) VALUES (?1, ?2)
                 ON CONFLICT (name) DO UPDATE SET uidvalidity = coalesce(uidvalidity, excluded.uidvalidity)
                 RETURNING uidvalidity",
                params![mailbox, seen.0.get()],
                |r| r.get(0),
            )
            .map_err(StoreError::sqlite("recording a mailbox's UIDVALIDITY"))?;
        Ok(NonZeroU32::new(stored).map_or(seen, UidValidity))
    }

    /// Places of messages already known by their Gmail id (INBOX and
    /// Drafts, located only); an id not known is left for the copy. The ids
    /// held back.
    ///
    /// `began` is the change feed's last seq before these places were read
    /// (#99, #189): a message the sender settled since may have left the
    /// mailbox meanwhile (archived out of INBOX), and the place read before
    /// would put it back in the store's INBOX until the next catch-up.
    /// Such a message is not located: its id is in the answer, for the
    /// caller to read that place again.
    pub fn locate(
        &mut self,
        places: &[(GmMsgId, Uid)],
        began: Option<i64>,
    ) -> Result<Vec<GmMsgId>, StoreError> {
        let err = StoreError::sqlite;
        let tx = self.db.transaction().map_err(err("starting to locate"))?;
        let mut held = Vec::new();
        for (gm, at) in places {
            let id: Option<i64> = tx
                .query_row(
                    "SELECT id FROM messages WHERE gm_msgid = ?1",
                    params![gm.0 as i64],
                    |r| r.get(0),
                )
                .optional()
                .map_err(err("locating a message"))?;
            let Some(id) = id else { continue };
            let settled = match began {
                Some(seq) => tx
                    .query_row(
                        "SELECT EXISTS (SELECT 1 FROM changes
                                        WHERE seq > ?1 AND what = 'settled' AND message = ?2)",
                        params![seq, id],
                        |r| r.get(0),
                    )
                    .map_err(err("reading what was settled since a place was read"))?,
                None => false,
            };
            if settled {
                held.push(*gm);
            } else {
                add_locations(&tx, id, std::slice::from_ref(at))?;
            }
        }
        tx.commit().map_err(err("committing places"))?;
        Ok(held)
    }

    /// What the store holds at `mailbox`'s places, to match against the
    /// server's after its UIDVALIDITY changed.
    pub fn placed(&self, mailbox: &str) -> Result<Vec<Placed>, StoreError> {
        let mut statement = self
            .db
            .prepare(
                "SELECT m.id, l.uid, m.gm_msgid, m.message_id, m.size, m.internal_date
                 FROM locations l
                 JOIN mailboxes b ON b.id = l.mailbox
                 JOIN messages m ON m.id = l.message
                 WHERE b.name = ?1
                 ORDER BY l.uid",
            )
            .map_err(StoreError::sqlite("listing a mailbox's places"))?;
        statement
            .query_map(params![mailbox], |r| {
                Ok(Placed {
                    id: LocalId(r.get(0)?),
                    uid: r.get(1)?,
                    gm_msgid: r.get::<_, Option<i64>>(2)?.map(|g| GmMsgId(g as u64)),
                    message_id: r.get(3)?,
                    size: r.get::<_, i64>(4)? as u64,
                    internal_date: r.get(5)?,
                })
            })
            .and_then(|rows| rows.collect())
            .map_err(StoreError::sqlite("listing a mailbox's places"))
    }

    /// The whole message whose bytes hash to `hash` and that has no place
    /// left on the server, if one is stored: one a UIDVALIDITY change left
    /// unmatched (SYNC-02).
    pub fn placeless_with_blob(&self, hash: &str) -> Result<Option<LocalId>, StoreError> {
        self.db
            .query_row(
                "SELECT id FROM messages m WHERE blob = ?1
                   AND NOT EXISTS (SELECT 1 FROM locations l WHERE l.message = m.id)
                 ORDER BY id LIMIT 1",
                params![hash],
                |r| r.get(0),
            )
            .optional()
            .map(|id| id.map(LocalId))
            .map_err(StoreError::sqlite("finding a message by its bytes"))
    }

    /// A header-only row whose bytes, once fetched, are those of a stored
    /// message: a place matched by nothing after a UIDVALIDITY change
    /// (SYNC-02). Its places and labels go to `into`, which is present
    /// again; the row itself, made by the copy from the server's headers
    /// and never whole, goes, in one transaction. Nothing of `into` is
    /// lost.
    pub fn merge_headers_into(&mut self, row: LocalId, into: LocalId) -> Result<(), StoreError> {
        let err = StoreError::sqlite;
        let tx = self.db.transaction().map_err(err("starting a merge"))?;
        let content: Option<String> = tx
            .query_row(
                "SELECT content FROM messages WHERE id = ?1",
                params![row.0],
                |r| r.get(0),
            )
            .optional()
            .map_err(err("reading a row to merge"))?;
        if content.as_deref() != Some("headers") || row == into {
            return Err(StoreError::Corrupt {
                doing: "merging a header-only row",
                what: format!("row {} is not a header-only row of its own", row.0),
            });
        }
        for sql in [
            "UPDATE OR IGNORE locations SET message = ?2 WHERE message = ?1",
            "DELETE FROM locations WHERE message = ?1",
            "UPDATE OR IGNORE labels SET message = ?2 WHERE message = ?1",
            "DELETE FROM labels WHERE message = ?1",
            "DELETE FROM addresses WHERE message = ?1",
            "DELETE FROM refs WHERE message = ?1",
            "DELETE FROM invitations WHERE message = ?1",
            "DELETE FROM attachments WHERE message = ?1",
            "DELETE FROM fts_messages WHERE rowid = ?1",
            "DELETE FROM changes WHERE message = ?1",
            "DELETE FROM messages WHERE id = ?1",
            "UPDATE messages SET state = 'present' WHERE id = ?2 AND state = 'deleted_on_server'",
            "INSERT INTO changes (what, message) VALUES ('place', ?2)",
        ] {
            let done = if sql.contains("?1") && sql.contains("?2") {
                tx.execute(sql, params![row.0, into.0])
            } else if sql.contains("?2") {
                tx.execute(&sql.replace("?2", "?1"), params![into.0])
            } else {
                tx.execute(sql, params![row.0])
            };
            done.map_err(err("merging a header-only row"))?;
        }
        tx.commit().map_err(err("committing a merge"))
    }

    /// The stored messages of each Gmail id, in order.
    pub fn by_gm_msgid(&self, ids: &[GmMsgId]) -> Result<Vec<Option<LocalId>>, StoreError> {
        let mut statement = self
            .db
            .prepare_cached("SELECT id FROM messages WHERE gm_msgid = ?1")
            .map_err(StoreError::sqlite("finding messages by their Gmail id"))?;
        ids.iter()
            .map(|gm| {
                statement
                    .query_row(params![gm.0 as i64], |r| r.get(0))
                    .optional()
                    .map(|id| id.map(LocalId))
                    .map_err(StoreError::sqlite("finding messages by their Gmail id"))
            })
            .collect()
    }

    /// How far the copy is, as its panel says it (copy.md section 10):
    /// messages listed, and the whole and the waiting split at `since`
    /// (the last 30 days). Waiting is what the copy's queue would fetch:
    /// Junk's header-only messages never are.
    pub fn copy_progress(&self, since: i64) -> Result<CopyProgress, StoreError> {
        let doing = "measuring the copy";
        let listed: i64 = self
            .db
            .query_row("SELECT count(*) FROM messages", [], |r| r.get(0))
            .map_err(StoreError::sqlite(doing))?;
        let (full, full_recent, full_bytes): (i64, i64, i64) = self
            .db
            .query_row(
                "SELECT count(*), coalesce(sum(internal_date >= ?1), 0), coalesce(sum(size), 0)
                 FROM messages WHERE content = 'full'",
                params![since],
                |r| Ok((r.get(0)?, r.get(1)?, r.get(2)?)),
            )
            .map_err(StoreError::sqlite(doing))?;
        let (waiting, waiting_recent, waiting_bytes): (i64, i64, i64) = self
            .db
            .query_row(
                "SELECT count(*), coalesce(sum(m.internal_date >= ?1), 0),
                        coalesce(sum(m.size), 0)
                 FROM messages m
                 WHERE m.content = 'headers' AND m.state = 'present'
                   AND EXISTS (SELECT 1 FROM locations l JOIN mailboxes b ON b.id = l.mailbox
                               WHERE l.message = m.id AND b.synced = 1
                                 AND b.uidvalidity IS NOT NULL
                                 AND coalesce(b.special_use, '') <> '\\Junk')",
                params![since],
                |r| Ok((r.get(0)?, r.get(1)?, r.get(2)?)),
            )
            .map_err(StoreError::sqlite(doing))?;
        let n = |v: i64| v.max(0) as u64;
        Ok(CopyProgress {
            listed: n(listed),
            recent_full: n(full_recent),
            recent_waiting: n(waiting_recent),
            rest_full: n(full - full_recent),
            rest_waiting: n(waiting - waiting_recent),
            full_bytes: n(full_bytes),
            waiting_bytes: n(waiting_bytes),
        })
    }

    /// Bytes free on the store's disk.
    pub fn free_space(&self) -> std::io::Result<u64> {
        crate::store::free_space(&self.dir)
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
