//! The outbox (writing.md, section 6): an entry written before anything
//! leaves, by the window's `send` only (the background process's check:
//! no gesture kind sends), its state moved along its enum's graph alone,
//! persisted at every change. The SMTP session is `owl-sync`'s.

use owl_types::{
    ConversationId, DraftId, DraftState, LocalId, OutboxId, OutboxState, SentCopy, SentCopyBy,
};
use rusqlite::{Connection, OptionalExtension, Transaction, params};

use super::{DraftError, DraftFields, check_text, live, supersede, write_fields};
use crate::error::StoreError;
use crate::faults::{Step, hook, next_move};
use crate::journal::{add_outbox_change, last_seq};
use crate::store::{Store, now};

/// What [`Store::enqueue`] writes: the draft as sent, and the exact bytes
/// built from it (section 5).
#[derive(Debug, Clone, Copy)]
pub struct NewSend<'a> {
    pub fields: &'a DraftFields,
    /// Without angle brackets, kept for good (SYNC-20).
    pub message_id: &'a str,
    pub bytes: &'a [u8],
    /// The same with its `Bcc:` field, for a plain server's copy.
    pub with_bcc: Option<&'a [u8]>,
    /// The envelope: the account's address, and every recipient, Bcc
    /// included.
    pub from: &'a str,
    pub recipients: &'a [String],
    pub sent_copy: SentCopy,
}

/// An outbox entry, as kept.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct OutboxEntry {
    pub id: OutboxId,
    pub draft: DraftId,
    pub message_id: String,
    /// Its bytes: `None` once pruned, 7 days after a sent or cancelled
    /// entry left (daily-use.md, section 11).
    pub blob: Option<String>,
    pub blob_with_bcc: Option<String>,
    pub size: u64,
    pub from: String,
    pub recipients: Vec<String>,
    pub state: OutboxState,
    pub attempts: u32,
    /// The server's words.
    pub words: Option<String>,
    /// Seconds since the epoch, UTC.
    pub held_at: i64,
    pub accepted_at: Option<i64>,
    pub sent_at: Option<i64>,
    pub sent_copy: SentCopy,
    /// The message found in Envoyés: from then on readers show it.
    pub sent_message: Option<LocalId>,
    /// That message's From address: another than `from` when Gmail
    /// replaced an address it does not send from (richer-writing.md
    /// section 3.1).
    pub copy_from: Option<String>,
    /// Its draft's conversation: "Ta réponse · <état>" shows there.
    pub conversation: Option<ConversationId>,
}

/// What a move did.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct OutboxMoved {
    pub from: OutboxState,
    pub seq: i64,
}

/// What the server allows, as last seen (`meta`).
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq)]
pub struct ServerLimits {
    /// IMAP's `APPENDLIMIT`.
    pub append_limit: Option<u64>,
    /// SMTP's `SIZE`.
    pub smtp_size: Option<u64>,
    pub sent_copy: Option<SentCopyBy>,
}

impl Store {
    /// Envoyer (SYNC-21): in one transaction, the draft saved as sent, the
    /// entry written `held` with its bytes and envelope, the draft
    /// `sending`. A second send of the draft finds nothing to send. Only an
    /// open or closed draft goes: one in conflict waits for its answer.
    pub fn enqueue(
        &mut self,
        draft: DraftId,
        send: &NewSend<'_>,
    ) -> Result<(OutboxId, i64), DraftError> {
        check_text(send.fields)?;
        let sendable = |db: &Connection| -> Result<(), DraftError> {
            let row = live(db, draft)?;
            match row.state {
                DraftState::Open | DraftState::Closed => Ok(()),
                state => Err(DraftError::NotNow { draft, state }),
            }
        };
        sendable(&self.db)?;
        let blob = self.write_draft_blob(send.bytes)?;
        let with_bcc = send
            .with_bcc
            .map(|bytes| self.write_draft_blob(bytes))
            .transpose()?;
        let err = StoreError::sqlite;
        let tx = self.db.transaction().map_err(err("starting a send"))?;
        sendable(&tx)?;
        write_fields(&tx, draft, send.fields, true)?;
        supersede(&tx, draft)?;
        // A send cancelled leaves a draft that stays.
        super::touched(&tx, draft)?;
        super::set_draft_state(&tx, draft, DraftState::Sending)?;
        tx.execute(
            "INSERT INTO outbox (draft, message_id, blob, blob_with_bcc, size, envelope_from,
                                 recipients, held_at, sent_copy)
             VALUES (?1, ?2, ?3, ?4, ?5, ?6, ?7, ?8, ?9)",
            params![
                draft.0,
                send.message_id.trim_matches(['<', '>', ' ']),
                blob,
                with_bcc,
                send.bytes.len() as i64,
                send.from,
                super::json(&send.recipients)?,
                now(),
                send.sent_copy.as_str(),
            ],
        )
        .map_err(err("writing a send"))?;
        let entry = OutboxId(tx.last_insert_rowid());
        add_outbox_change(&tx, entry, draft)?;
        tx.commit().map_err(err("committing a send"))?;
        tracing::info!(entry = entry.0, draft = draft.0, "send held");
        Ok((entry, last_seq(&self.db)?))
    }

    /// Moves an entry along its graph, and refuses any other move. `words`
    /// are the server's, kept with the state (a refusal, a deferral).
    /// Cancelled, its draft is back in Brouillons; sent, it is `sent`, its
    /// versions kept here (MVP: no draft is on the server, so none goes to
    /// the Trash).
    pub fn outbox_move(
        &mut self,
        entry: OutboxId,
        to: OutboxState,
        words: Option<&str>,
    ) -> Result<OutboxMoved, DraftError> {
        self.move_entry(entry, to, words, None)
    }

    /// The entry is sent, its copy in Envoyés settled with it, in one
    /// transaction: found (Gmail, or a server that files its own),
    /// appended, or none to make (a plain server without Sent).
    pub fn outbox_sent(
        &mut self,
        entry: OutboxId,
        copy: SentCopy,
    ) -> Result<OutboxMoved, DraftError> {
        self.move_entry(entry, OutboxState::Sent, None, Some(copy))
    }

    /// The entry's copy found where the server files it: sent, with the
    /// `From:` that copy carries (richer-writing.md section 3.1: Gmail's
    /// own when it replaced an address it does not send from), in one
    /// transaction, so that the `sent` event says it.
    pub fn outbox_found(
        &mut self,
        entry: OutboxId,
        copy_from: Option<&str>,
    ) -> Result<OutboxMoved, DraftError> {
        let err = StoreError::sqlite;
        let tx = self
            .db
            .transaction()
            .map_err(err("starting a copy found"))?;
        tx.execute(
            "UPDATE outbox SET copy_from = ?2 WHERE id = ?1",
            params![entry.0, copy_from],
        )
        .map_err(err("keeping a copy's From"))?;
        let from = move_in(&tx, entry, OutboxState::Sent, None, Some(SentCopy::Found))?;
        tx.commit().map_err(err("committing a copy found"))?;
        tracing::info!(entry = entry.0, from = %from, to = %OutboxState::Sent, "outbox entry moved");
        self.moved(from)
    }

    /// A plain server filed its own copy of the entry before any `APPEND`
    /// (found in Sent while the account's filing was unknown): the account
    /// files its own from now on, the entry is sent, its copy `found`, and
    /// the copies still owed are looked for instead, in one transaction.
    /// Nothing is appended, so nothing is there twice.
    pub fn server_filed(&mut self, entry: OutboxId) -> Result<OutboxMoved, DraftError> {
        let err = StoreError::sqlite;
        let tx = self
            .db
            .transaction()
            .map_err(err("starting a copy the server filed"))?;
        let from = move_in(&tx, entry, OutboxState::Sent, None, Some(SentCopy::Found))?;
        let others = server_files_in(&tx)?;
        tx.commit()
            .map_err(err("committing a copy the server filed"))?;
        tracing::info!(
            entry = entry.0,
            others,
            "the server filed its own copy: sent, none appended from now on"
        );
        self.moved(from)
    }

    fn move_entry(
        &mut self,
        entry: OutboxId,
        to: OutboxState,
        words: Option<&str>,
        copy: Option<SentCopy>,
    ) -> Result<OutboxMoved, DraftError> {
        let err = StoreError::sqlite;
        let tx = self
            .db
            .transaction()
            .map_err(err("starting an outbox move"))?;
        let from = move_in(&tx, entry, to, words, copy)?;
        tx.commit().map_err(err("committing an outbox move"))?;
        tracing::info!(entry = entry.0, from = %from, to = %to, "outbox entry moved");
        self.moved(from)
    }

    /// A move committed: a step of the send ([`Step::OutboxMoved`]).
    fn moved(&self, from: OutboxState) -> Result<OutboxMoved, DraftError> {
        next_move();
        hook(Step::OutboxMoved)
            .map_err(|e| StoreError::io("moving an outbox entry", &self.dir, e))?;
        Ok(OutboxMoved {
            from,
            seq: last_seq(&self.db)?,
        })
    }

    /// A plain server's copy is about to be appended (SYNC-14): `pending`
    /// → `appending`, committed before the `APPEND` leaves, so a cut or a
    /// stop after it is searched for before anything goes again. A step of
    /// the send: [`Step::OutboxMoved`] counts it. `false` when the entry is
    /// no longer `accepted` with its copy `pending`.
    pub fn copy_appending(&mut self, entry: OutboxId) -> Result<bool, DraftError> {
        self.move_copy(entry, SentCopy::Appending, None)
    }

    /// The server refused the copy, in `words` (`[OVERQUOTA]`…): nothing was
    /// made, `appending` → `pending`, tried again later. The mail stays
    /// sent (SYNC-22): the entry keeps `accepted`, the words beside it.
    pub fn copy_refused(&mut self, entry: OutboxId, words: &str) -> Result<bool, DraftError> {
        self.move_copy(entry, SentCopy::Pending, Some(words))
    }

    fn move_copy(
        &mut self,
        entry: OutboxId,
        to: SentCopy,
        words: Option<&str>,
    ) -> Result<bool, DraftError> {
        let err = StoreError::sqlite;
        let tx = self.db.transaction().map_err(err("starting a sent copy"))?;
        let (state, draft) = state_of(&tx, entry)?;
        let from = copy_of(&tx, entry)?;
        if state != OutboxState::Accepted || !from.may_become(to) {
            return Ok(false);
        }
        tx.execute(
            "UPDATE outbox SET sent_copy = ?2, words = coalesce(?3, words) WHERE id = ?1",
            params![entry.0, to.as_str(), words],
        )
        .map_err(err("keeping a sent copy's state"))?;
        add_outbox_change(&tx, entry, draft)?;
        tx.commit().map_err(err("committing a sent copy"))?;
        tracing::info!(entry = entry.0, from = %from, to = %to, "sent copy moved");
        next_move();
        hook(Step::OutboxMoved).map_err(|e| StoreError::io("moving a sent copy", &self.dir, e))?;
        Ok(true)
    }

    /// The account's plain server files its own copy of what it sends (two
    /// in Sent after one send, SYNC-11): `server` from now on, and the
    /// entries whose copy was still to append, or perhaps appended, are
    /// looked for instead: the server's own is there. An extra copy stays
    /// where it is.
    pub fn server_files_copies(&mut self) -> Result<(), StoreError> {
        let err = StoreError::sqlite;
        let tx = self
            .db
            .transaction()
            .map_err(err("starting to keep who files the copy"))?;
        let entries = server_files_in(&tx)?;
        tx.commit().map_err(err("committing who files the copy"))?;
        tracing::info!(
            entries,
            "the server files its own sent copies: none appended from now on"
        );
        Ok(())
    }

    /// The account's Sent folder on the wire, as the copy last listed it:
    /// its `\Sent`, else one of [`owl_types::SENT_NAMES`] of no special
    /// use. Where a send perhaps made is looked for on a plain server that
    /// files its own copy.
    pub fn sent_folder(&self) -> Result<Option<String>, StoreError> {
        sent_folder(&self.db)
    }

    pub fn outbox_entry(&self, entry: OutboxId) -> Result<Option<OutboxEntry>, StoreError> {
        Ok(super::read::outbox(&self.db, Some(entry))?.pop())
    }

    /// The entries still going, oldest first.
    pub fn outbox(&self) -> Result<Vec<OutboxEntry>, StoreError> {
        super::read::outbox(&self.db, None)
    }

    /// Whether an entry was written or moved since the change feed's
    /// `after`: the outbox's sender looks again.
    pub fn outbox_changed_since(&self, after: i64) -> Result<bool, StoreError> {
        self.db
            .query_row(
                "SELECT EXISTS (SELECT 1 FROM changes WHERE seq > ?1 AND outbox IS NOT NULL)",
                params![after],
                |r| r.get(0),
            )
            .map_err(StoreError::sqlite("reading the outbox's changes"))
    }

    pub fn server_limits(&self) -> Result<ServerLimits, StoreError> {
        server_limits(&self.db)
    }

    /// The server's `APPENDLIMIT` and SMTP `SIZE`, as seen now; `None`
    /// leaves what was known.
    pub fn set_server_limits(
        &mut self,
        append_limit: Option<u64>,
        smtp_size: Option<u64>,
    ) -> Result<(), StoreError> {
        self.db
            .execute(
                "UPDATE meta SET append_limit = coalesce(?1, append_limit),
                                 smtp_size = coalesce(?2, smtp_size) WHERE id = 1",
                params![append_limit.map(|n| n as i64), smtp_size.map(|n| n as i64)],
            )
            .map(|_| ())
            .map_err(StoreError::sqlite("keeping the server's limits"))
    }

    /// Who files the sent copy, as last seen: a plain server seen filing
    /// its own becomes `server` (section 6).
    pub fn set_sent_copy_by(&mut self, by: SentCopyBy) -> Result<(), StoreError> {
        self.db
            .execute(
                "UPDATE meta SET sent_copy = ?1 WHERE id = 1",
                params![by.as_str()],
            )
            .map(|_| ())
            .map_err(StoreError::sqlite("keeping who files the sent copy"))
    }

    /// After a stop: an entry left `submitting` may have reached the
    /// server; `unknown`, never sent again by itself (SYNC-20). A `held`
    /// one is held again by the sender, from the start of its delay.
    pub fn resume_sends(&mut self) -> Result<u64, StoreError> {
        let err = StoreError::sqlite;
        let tx = self
            .db
            .transaction()
            .map_err(err("starting the sends' resume"))?;
        let left: Vec<(i64, i64)> = tx
            .prepare("SELECT id, draft FROM outbox WHERE state = 'submitting' ORDER BY id")
            .and_then(|mut s| s.query_map([], |r| Ok((r.get(0)?, r.get(1)?)))?.collect())
            .map_err(err("listing the sends left out"))?;
        // `submitting` → `unknown` is in the graph: no check to make.
        for (entry, draft) in &left {
            tx.execute(
                "UPDATE outbox SET state = 'unknown' WHERE id = ?1",
                params![entry],
            )
            .map_err(err("resuming a send"))?;
            add_outbox_change(&tx, OutboxId(*entry), DraftId(*draft))?;
        }
        tx.commit().map_err(err("committing the sends' resume"))?;
        if !left.is_empty() {
            tracing::warn!(sends = left.len(), "sends cut by a stop: uncertain");
        }
        Ok(left.len() as u64)
    }
}

fn state_of(db: &Connection, entry: OutboxId) -> Result<(OutboxState, DraftId), DraftError> {
    let row: Option<(String, i64)> = db
        .query_row(
            "SELECT state, draft FROM outbox WHERE id = ?1",
            params![entry.0],
            |r| Ok((r.get(0)?, r.get(1)?)),
        )
        .optional()
        .map_err(StoreError::sqlite("reading an outbox entry"))?;
    let (state, draft) = row.ok_or(DraftError::NoSuchEntry(entry))?;
    let state = OutboxState::parse(&state).ok_or_else(|| StoreError::Corrupt {
        doing: "reading an outbox entry",
        what: state,
    })?;
    Ok((state, DraftId(draft)))
}

/// Moves `entry` to `to` in `tx`, and its copy to `copy` when given, each
/// along its graph; the state it was in.
pub(super) fn move_in(
    tx: &Transaction<'_>,
    entry: OutboxId,
    to: OutboxState,
    words: Option<&str>,
    copy: Option<SentCopy>,
) -> Result<OutboxState, DraftError> {
    let err = StoreError::sqlite;
    let (from, draft) = state_of(tx, entry)?;
    if !from.may_become(to) {
        return Err(DraftError::Transition { entry, from, to });
    }
    if let Some(copy) = copy {
        let was = copy_of(tx, entry)?;
        if !was.may_become(copy) {
            return Err(DraftError::CopyTransition {
                entry,
                from: was,
                to: copy,
            });
        }
        tx.execute(
            "UPDATE outbox SET sent_copy = ?2 WHERE id = ?1",
            params![entry.0, copy.as_str()],
        )
        .map_err(err("keeping a sent copy's state"))?;
    }
    tx.execute(
        "UPDATE outbox SET state = ?2, words = ?3,
                attempts = attempts + (?2 = 'submitting'),
                accepted_at = CASE WHEN ?2 = 'accepted' THEN ?4 ELSE accepted_at END,
                sent_at = CASE WHEN ?2 = 'sent' THEN ?4 ELSE sent_at END
         WHERE id = ?1",
        params![entry.0, to.as_str(), words, now()],
    )
    .map_err(err("moving an outbox entry"))?;
    match to {
        OutboxState::Sent => {
            super::set_draft_state(tx, draft, DraftState::Sent)?;
            super::server::end_of_send(tx, draft)?;
        }
        OutboxState::Cancelled => super::set_draft_state(tx, draft, DraftState::Closed)?,
        _ => {}
    }
    add_outbox_change(tx, entry, draft)?;
    Ok(from)
}

/// In `tx`: the account's server files its own copy from now on, and the
/// copies still owed, to append or perhaps appended, are looked for
/// instead. How many.
fn server_files_in(tx: &Transaction<'_>) -> Result<usize, StoreError> {
    let err = StoreError::sqlite;
    tx.execute("UPDATE meta SET sent_copy = 'server' WHERE id = 1", [])
        .map_err(err("keeping who files the sent copy"))?;
    let owed: Vec<(i64, i64)> = tx
        .prepare(
            "SELECT id, draft FROM outbox
             WHERE sent_copy IN ('pending', 'appending')
               AND state NOT IN ('sent', 'cancelled')",
        )
        .and_then(|mut s| s.query_map([], |r| Ok((r.get(0)?, r.get(1)?)))?.collect())
        .map_err(err("listing the copies to append"))?;
    for (entry, draft) in &owed {
        tx.execute(
            "UPDATE outbox SET sent_copy = 'server_saves' WHERE id = ?1",
            params![entry],
        )
        .map_err(err("keeping a sent copy's state"))?;
        add_outbox_change(tx, OutboxId(*entry), DraftId(*draft))?;
    }
    Ok(owed.len())
}

fn copy_of(db: &Connection, entry: OutboxId) -> Result<SentCopy, DraftError> {
    let copy: String = db
        .query_row(
            "SELECT sent_copy FROM outbox WHERE id = ?1",
            params![entry.0],
            |r| r.get(0),
        )
        .optional()
        .map_err(StoreError::sqlite("reading an outbox entry's copy"))?
        .ok_or(DraftError::NoSuchEntry(entry))?;
    Ok(SentCopy::parse(&copy).ok_or_else(|| StoreError::Corrupt {
        doing: "reading an outbox entry's copy",
        what: copy,
    })?)
}

/// The Sent folder's name on the wire, as the copy last listed it:
/// [`Store::sent_folder`]'s, and the reader's.
pub(crate) fn sent_folder(db: &Connection) -> Result<Option<String>, StoreError> {
    let special: Option<String> = db
        .query_row(
            "SELECT name FROM mailboxes WHERE special_use = '\\Sent' ORDER BY name LIMIT 1",
            [],
            |r| r.get(0),
        )
        .optional()
        .map_err(StoreError::sqlite("reading the Sent folder"))?;
    if special.is_some() {
        return Ok(special);
    }
    let names: Vec<String> = db
        .prepare("SELECT name FROM mailboxes WHERE special_use IS NULL")
        .and_then(|mut s| s.query_map([], |r| r.get(0))?.collect())
        .map_err(StoreError::sqlite("listing the mailboxes"))?;
    // The copy keeps names as the server sends them.
    Ok(names
        .into_iter()
        .filter_map(|wire| {
            let name = owl_types::utf7::decode(&wire).unwrap_or_else(|_| wire.clone());
            owl_types::sent_name_rank(&name).map(|rank| (rank, wire))
        })
        .min()
        .map(|(_, wire)| wire))
}

pub(crate) fn server_limits(db: &Connection) -> Result<ServerLimits, StoreError> {
    let (append, size, by): (Option<i64>, Option<i64>, Option<String>) = db
        .query_row(
            "SELECT append_limit, smtp_size, sent_copy FROM meta WHERE id = 1",
            [],
            |r| Ok((r.get(0)?, r.get(1)?, r.get(2)?)),
        )
        .map_err(StoreError::sqlite("reading the server's limits"))?;
    Ok(ServerLimits {
        append_limit: append.map(|n| n as u64),
        smtp_size: size.map(|n| n as u64),
        sent_copy: by.as_deref().and_then(SentCopyBy::parse),
    })
}
