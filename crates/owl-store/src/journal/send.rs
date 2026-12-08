//! The store's side of sending a record (triage.md, section 3): the sender
//! (`owl-sync`) takes a record out, decides an undo or a return from the
//! server's state, and hands back each target's outcome
//! ([`Store::settle_answered`], in `sending.rs`; [`Store::settle`] here
//! without the server's word, for tests). Only records out (`sending`,
//! `checking`) are settled: one cancelled never left, and nothing of it is
//! ever written as the server's.

use owl_types::{LocalId, Uid};
use rusqlite::{OptionalExtension, Transaction, params};

use super::targets::{Attribute, Target, TargetState};
use super::{
    ChangeKind, INBOX, Record, RecordId, RecordState, SEEN, add_change, bad_row, cancel, last_seq,
    read_record, set_state,
};
use crate::error::StoreError;
use crate::store::Store;

/// What the server did with one target.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Outcome {
    pub message: LocalId,
    pub result: TargetResult,
    /// Where it was sent.
    pub sent_to: Option<Uid>,
    /// The MODSEQ the server answered.
    pub modseq: Option<u64>,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub enum TargetResult {
    /// `OK`: what the gesture set is the server's state now.
    Done,
    /// The message was not where it had to be: nothing to do (SYNC-05).
    Moot,
    /// `NO`, with the server's words.
    Refused(String),
}

/// What [`Store::requeue`] did.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Requeued {
    /// Back to waiting, sent again with the account's backoff.
    Waiting,
    /// Nothing of it had reached the server, and its undo was waiting
    /// too: both cancelled (foundations, section 6).
    CancelledWithItsUndo(RecordId),
    /// It was not being sent: a record `checking` stays so until the
    /// server is read, whenever it comes back.
    NotSending,
}

impl Store {
    /// The records waiting to be sent, oldest first: they leave in that
    /// order (SYNC-41).
    pub fn waiting(&self) -> Result<Vec<RecordId>, StoreError> {
        let mut statement = self
            .db
            .prepare("SELECT id FROM journal WHERE state = 'waiting' ORDER BY id")
            .map_err(StoreError::sqlite("listing waiting records"))?;
        statement
            .query_map([], |r| Ok(RecordId(r.get(0)?)))
            .and_then(|rows| rows.collect())
            .map_err(StoreError::sqlite("listing waiting records"))
    }

    /// Takes a waiting record out: `sending`, committed before its first
    /// command. `None` when it is not waiting (cancelled meanwhile).
    pub fn begin(&mut self, id: RecordId) -> Result<Option<Record>, StoreError> {
        let tx = self
            .db
            .transaction()
            .map_err(StoreError::sqlite("starting to send a record"))?;
        if !move_state(&tx, id, &[RecordState::Waiting], RecordState::Sending)? {
            return Ok(None);
        }
        tx.commit()
            .map_err(StoreError::sqlite("committing a record's sending"))?;
        read_record(&self.db, id).map(Some)
    }

    /// The connection was cut after a command left and before its answer:
    /// the server is read before anything is sent again (SYNC-14).
    pub fn uncertain(&mut self, id: RecordId) -> Result<bool, StoreError> {
        let tx = self
            .db
            .transaction()
            .map_err(StoreError::sqlite("starting to check a record"))?;
        let moved = move_state(&tx, id, &[RecordState::Sending], RecordState::Checking)?;
        if moved {
            tx.execute(
                "UPDATE journal SET attempts = attempts + 1 WHERE id = ?1",
                params![id.0],
            )
            .map_err(StoreError::sqlite("counting a record's rounds"))?;
        }
        tx.commit()
            .map_err(StoreError::sqlite("committing a record's check"))?;
        Ok(moved)
    }

    /// No network, `Retry`, `Limited`, `Reauth` before its command left:
    /// the record waits again, for the account's backoff or its sign-in. A
    /// record and its undo both waiting cancel each other, when nothing of
    /// the record reached the server.
    pub fn requeue(&mut self, id: RecordId) -> Result<Requeued, StoreError> {
        let tx = self
            .db
            .transaction()
            .map_err(StoreError::sqlite("starting to requeue a record"))?;
        if !move_state(&tx, id, &[RecordState::Sending], RecordState::Waiting)? {
            return Ok(Requeued::NotSending);
        }
        let untouched: bool = tx
            .query_row(
                "SELECT step = 0 AND NOT EXISTS (SELECT 1 FROM journal_targets
                                                 WHERE record = ?1 AND state <> 'waiting')
                 FROM journal WHERE id = ?1",
                params![id.0],
                |r| r.get(0),
            )
            .map_err(StoreError::sqlite("reading a record's progress"))?;
        let undo: Option<i64> = if untouched {
            tx.query_row(
                "SELECT id FROM journal
                 WHERE json_extract(args, '$.undoes') = ?1 AND state = 'waiting'",
                params![id.0],
                |r| r.get(0),
            )
            .optional()
            .map_err(StoreError::sqlite("finding a record's undo"))?
        } else {
            None
        };
        let requeued = match undo {
            Some(undo) => {
                cancel(&tx, id)?;
                cancel(&tx, RecordId(undo))?;
                tracing::info!(
                    record = id.0,
                    undo,
                    "a record and its undo, both waiting, cancelled"
                );
                Requeued::CancelledWithItsUndo(RecordId(undo))
            }
            None => Requeued::Waiting,
        };
        tx.commit()
            .map_err(StoreError::sqlite("committing a requeue"))?;
        Ok(requeued)
    }

    /// The server's answer to targets of a record out. Done: what the
    /// gesture set becomes the server's state, as far as the store keeps
    /// it here (flags; labels on Gmail); places moved are the sender's to
    /// write. Refused: kept with its words, and readers show the server's
    /// state again. Once no target waits the record is `done` (every
    /// target done or moot), `refused` (one refused), or `undone` when its
    /// undo was recorded while it was out. `None` when the record was not
    /// out: a cancelled record is never settled. The sender settles with
    /// [`Store::settle_answered`], which also writes the server's word; this
    /// alone is how the daemon's and the window's tests play an answer.
    pub fn settle(
        &mut self,
        id: RecordId,
        outcomes: &[Outcome],
    ) -> Result<Option<i64>, StoreError> {
        let record = read_record(&self.db, id)?;
        if !record.state.out() {
            return Ok(None);
        }
        let tx = self
            .db
            .transaction()
            .map_err(StoreError::sqlite("starting a settle"))?;
        settle_in(&tx, &record, outcomes)?;
        tx.commit()
            .map_err(StoreError::sqlite("committing a settle"))?;
        Ok(Some(last_seq(&self.db)?))
    }
}

/// Each outcome of a record out written in `tx`, and the record ended once
/// no target waits.
pub(super) fn settle_in(
    tx: &Transaction<'_>,
    record: &Record,
    outcomes: &[Outcome],
) -> Result<(), StoreError> {
    let id = record.id;
    {
        for outcome in outcomes {
            let Some(target) = record
                .targets
                .iter()
                .find(|t| t.message == outcome.message && t.state == TargetState::Waiting)
            else {
                continue;
            };
            let (state, words) = match &outcome.result {
                TargetResult::Done => {
                    write_server(tx, target)?;
                    (TargetState::Done, None)
                }
                TargetResult::Moot => (TargetState::Moot, None),
                TargetResult::Refused(words) => (TargetState::Refused, Some(words.as_str())),
            };
            set_target(
                tx,
                id,
                target.message,
                state,
                outcome.sent_to.as_ref(),
                outcome.modseq,
                words,
            )?;
            add_change(tx, ChangeKind::Settled, Some(target.message), Some(id))?;
        }
        finish(tx, id)
    }
}

/// Moves a record from one of `from` to `to`; whether it was in one.
fn move_state(
    tx: &Transaction<'_>,
    id: RecordId,
    from: &[RecordState],
    to: RecordState,
) -> Result<bool, StoreError> {
    let state: Option<String> = tx
        .query_row(
            "SELECT state FROM journal WHERE id = ?1",
            params![id.0],
            |r| r.get(0),
        )
        .optional()
        .map_err(StoreError::sqlite("reading a record's state"))?;
    let Some(state) = state else {
        return Ok(false);
    };
    let state = RecordState::parse(&state).ok_or_else(|| bad_row("reading a record")(state))?;
    if !from.contains(&state) {
        return Ok(false);
    }
    set_state(tx, id, to)?;
    for message in super::target_messages(tx, id)? {
        add_change(tx, ChangeKind::Settled, Some(message), Some(id))?;
    }
    Ok(true)
}

fn set_target(
    tx: &Transaction<'_>,
    id: RecordId,
    message: LocalId,
    state: TargetState,
    sent_to: Option<&Uid>,
    modseq: Option<u64>,
    words: Option<&str>,
) -> Result<(), StoreError> {
    tx.execute(
        "UPDATE journal_targets
         SET state = ?3, mailbox = coalesce(?4, mailbox), uidvalidity = coalesce(?5, uidvalidity),
             uid = coalesce(?6, uid), modseq = coalesce(?7, modseq), words = ?8
         WHERE record = ?1 AND message = ?2",
        params![
            id.0,
            message.0,
            state.as_str(),
            sent_to.map(|u| u.mailbox.as_str()),
            sent_to.map(|u| u.validity.0.get()),
            sent_to.map(|u| u.uid.get()),
            modseq.map(|m| m as i64),
            words,
        ],
    )
    .map(|_| ())
    .map_err(StoreError::sqlite("writing a target's outcome"))
}

/// A record whose targets all have their outcome ends: `undone` when its
/// undo was recorded while it was out, else `refused` when one was, else
/// `done`.
fn finish(tx: &Transaction<'_>, id: RecordId) -> Result<(), StoreError> {
    let (waiting, refused, words, undone): (bool, bool, Option<String>, bool) = tx
        .query_row(
            "SELECT EXISTS (SELECT 1 FROM journal_targets WHERE record = ?1 AND state = 'waiting'),
                    EXISTS (SELECT 1 FROM journal_targets WHERE record = ?1 AND state = 'refused'),
                    (SELECT words FROM journal_targets
                     WHERE record = ?1 AND state = 'refused' ORDER BY message LIMIT 1),
                    EXISTS (SELECT 1 FROM journal
                            WHERE json_extract(args, '$.undoes') = ?1 AND state <> 'cancelled')",
            params![id.0],
            |r| Ok((r.get(0)?, r.get(1)?, r.get(2)?, r.get(3)?)),
        )
        .map_err(StoreError::sqlite("reading a record's outcomes"))?;
    if waiting {
        return Ok(());
    }
    let state = if undone {
        RecordState::Undone
    } else if refused {
        RecordState::Refused
    } else {
        RecordState::Done
    };
    tx.execute(
        "UPDATE journal SET state = ?2, words = ?3 WHERE id = ?1",
        params![id.0, state.as_str(), words],
    )
    .map(|_| ())
    .map_err(StoreError::sqlite("ending a record"))
}

/// What a target done changed, written as the server's state: its flags
/// (`\Seen`, a keyword) everywhere; on Gmail its labels, and the inbox
/// (a message out of `\Inbox` is out of INBOX). A place in a folder or the
/// Trash is the sender's to write, from the server's answer.
fn write_server(tx: &Transaction<'_>, target: &Target) -> Result<(), StoreError> {
    let gmail = target.gm_msgid.is_some();
    for (attribute, was) in &target.before {
        let value = !*was;
        match attribute {
            Attribute::Seen => set_flag(tx, target.message, SEEN, value)?,
            Attribute::Label(name) if !gmail && name.starts_with('$') => {
                set_flag(tx, target.message, name, value)?;
            }
            Attribute::Inbox if gmail => {
                set_label(tx, target.message, INBOX, value)?;
                if !value {
                    drop_inbox_place(tx, target.message)?;
                }
            }
            Attribute::Label(name) if gmail => set_label(tx, target.message, name, value)?,
            Attribute::Inbox | Attribute::Trash | Attribute::Junk | Attribute::Label(_) => {}
        }
    }
    Ok(())
}

fn set_flag(
    tx: &Transaction<'_>,
    message: LocalId,
    flag: &str,
    on: bool,
) -> Result<(), StoreError> {
    let flags: Option<String> = tx
        .query_row(
            "SELECT flags FROM messages WHERE id = ?1",
            params![message.0],
            |r| r.get(0),
        )
        .optional()
        .map_err(StoreError::sqlite("writing the server's state"))?;
    let Some(flags) = flags else {
        return Ok(());
    };
    let mut list: Vec<&str> = flags
        .split(' ')
        .filter(|f| !f.is_empty() && *f != flag)
        .collect();
    if on {
        list.push(flag);
    }
    tx.execute(
        "UPDATE messages SET flags = ?2 WHERE id = ?1",
        params![message.0, list.join(" ")],
    )
    .map(|_| ())
    .map_err(StoreError::sqlite("writing the server's state"))
}

fn set_label(
    tx: &Transaction<'_>,
    message: LocalId,
    label: &str,
    on: bool,
) -> Result<(), StoreError> {
    let sql = if on {
        "INSERT OR IGNORE INTO labels (message, label)
         SELECT ?1, ?2 WHERE EXISTS (SELECT 1 FROM messages WHERE id = ?1)"
    } else {
        "DELETE FROM labels WHERE message = ?1 AND label = ?2"
    };
    tx.execute(sql, params![message.0, label])
        .map(|_| ())
        .map_err(StoreError::sqlite("writing the server's state"))
}

/// The message's place in INBOX forgotten: on Gmail, out of the inbox is
/// out of INBOX, which the next catch-up would otherwise read back.
pub(super) fn drop_inbox_place(tx: &Transaction<'_>, message: LocalId) -> Result<(), StoreError> {
    tx.execute(
        "DELETE FROM locations WHERE message = ?1 AND mailbox IN
             (SELECT id FROM mailboxes
              WHERE special_use IS NULL AND upper(name) = 'INBOX')",
        params![message.0],
    )
    .map_err(StoreError::sqlite("forgetting a message's place in INBOX"))?;
    Ok(())
}
