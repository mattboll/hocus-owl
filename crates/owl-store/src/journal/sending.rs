//! What the sender needs of the store beyond a record's states (triage.md,
//! section 3): the records to send in order, each message's places to
//! resolve its UIDs from at sending (SYNC-41), each step committed before
//! the next (SYNC-06), the rounds of a record the client could not see
//! answered (SYNC-14), and the server's answers written as its word in the
//! transaction that marks the targets done (foundations' rule 9).

use std::collections::HashMap;
use std::num::NonZeroU32;

use owl_types::{GmMsgId, LocalId, Uid, UidValidity};
use rusqlite::{OptionalExtension, Transaction, params};

use super::send::{Outcome, TargetResult};
use super::{ChangeKind, Record, RecordId, RecordState, add_change, bad_row, read_record};
use crate::error::StoreError;
use crate::faults::{Step, hook, next_step};
use crate::store::Store;

/// A message's place on the server, as the store knows it now.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Place {
    /// The mailbox (its wire name), its UIDVALIDITY and the UID.
    pub uid: Uid,
    /// Its mailbox's special use (`\All`, `\Trash`…), if any.
    pub special_use: Option<String>,
}

/// What the server answered of one target besides its outcome: its flags
/// and labels as the server now has them (the untagged `FETCH` of a `STORE`
/// without `.SILENT`, or a read), and, for a move, where it went.
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct Answer {
    pub flags: Option<Vec<String>>,
    /// Gmail's labels.
    pub labels: Option<Vec<String>>,
    /// A move: the place it left, and the one `COPYUID` gave, if any.
    pub moved: Option<(Uid, Option<Uid>)>,
    /// The place the flags and labels were read at, and the MODSEQ the
    /// server gave with them there (CONDSTORE): a catch-up's older read of
    /// that place is never written over them (#99).
    pub modseq: Option<(Uid, u64)>,
}

/// One target's outcome and what the server said of it.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Answered {
    pub outcome: Outcome,
    pub answer: Answer,
}

impl Store {
    /// The records to send, oldest first: those waiting and those whose
    /// outcome is to be checked, in the order they were made (SYNC-41).
    pub fn to_send(&self) -> Result<Vec<(RecordId, RecordState)>, StoreError> {
        let mut statement = self
            .db
            .prepare(
                "SELECT id, state FROM journal WHERE state IN ('waiting', 'checking') ORDER BY id",
            )
            .map_err(StoreError::sqlite("listing the records to send"))?;
        let rows: Vec<(i64, String)> = statement
            .query_map([], |r| Ok((r.get(0)?, r.get(1)?)))
            .and_then(|rows| rows.collect())
            .map_err(StoreError::sqlite("listing the records to send"))?;
        rows.into_iter()
            .map(|(id, state)| {
                let parsed = match state.as_str() {
                    "waiting" => RecordState::Waiting,
                    "checking" => RecordState::Checking,
                    _ => return Err(bad_row("listing the records to send")(state)),
                };
                Ok((RecordId(id), parsed))
            })
            .collect()
    }

    /// A record `checking` taken up again, as kept: the server is read
    /// before anything of it is sent again. `None` when it is not checking.
    pub fn take_up(&self, id: RecordId) -> Result<Option<Record>, StoreError> {
        let record = match self.record_of(id)? {
            Some(record) if record.state == RecordState::Checking => record,
            _ => return Ok(None),
        };
        Ok(Some(record))
    }

    /// Where each of `messages` is on the server, as the store knows it:
    /// the UIDs a record is sent to, resolved now, never recorded earlier.
    pub fn places_of(
        &self,
        messages: &[LocalId],
    ) -> Result<HashMap<LocalId, Vec<Place>>, StoreError> {
        let mut statement = self
            .db
            .prepare_cached(
                "SELECT b.name, b.uidvalidity, l.uid, b.special_use
                 FROM locations l JOIN mailboxes b ON b.id = l.mailbox
                 JOIN messages m ON m.id = l.message
                 WHERE l.message = ?1 AND m.state <> 'deleted_on_server'
                   AND b.uidvalidity IS NOT NULL
                 ORDER BY b.special_use IS NOT NULL, b.name, l.uid",
            )
            .map_err(StoreError::sqlite("reading a message's places"))?;
        let mut out = HashMap::new();
        for message in messages {
            let rows: Vec<(String, i64, i64, Option<String>)> = statement
                .query_map(params![message.0], |r| {
                    Ok((r.get(0)?, r.get(1)?, r.get(2)?, r.get(3)?))
                })
                .and_then(|rows| rows.collect())
                .map_err(StoreError::sqlite("reading a message's places"))?;
            let mut places = Vec::with_capacity(rows.len());
            for (mailbox, validity, uid, special_use) in rows {
                let bad = bad_row("reading a message's places");
                let validity =
                    NonZeroU32::new(validity as u32).ok_or_else(|| bad(validity.to_string()))?;
                let uid = NonZeroU32::new(uid as u32).ok_or_else(|| bad(uid.to_string()))?;
                places.push(Place {
                    uid: Uid {
                        mailbox,
                        validity: UidValidity(validity),
                        uid,
                    },
                    special_use,
                });
            }
            out.insert(*message, places);
        }
        Ok(out)
    }

    /// The Message-ID of each of `messages` that has one: a plain server's
    /// mail found again in a move's destination when the move's answer was
    /// lost (SYNC-14).
    pub fn message_ids(
        &self,
        messages: &[LocalId],
    ) -> Result<HashMap<LocalId, String>, StoreError> {
        let mut statement = self
            .db
            .prepare_cached("SELECT message_id FROM messages WHERE id = ?1")
            .map_err(StoreError::sqlite("reading a message's Message-ID"))?;
        let mut out = HashMap::new();
        for message in messages {
            let id: Option<Option<String>> = statement
                .query_row(params![message.0], |r| r.get(0))
                .optional()
                .map_err(StoreError::sqlite("reading a message's Message-ID"))?;
            if let Some(Some(id)) = id {
                out.insert(*message, id);
            }
        }
        Ok(out)
    }

    /// A step of a record out is done on the server: committed before the
    /// next is sent (SYNC-06), with the copies a move without MOVE made
    /// (`COPYUID`'s places), so a stop after the copy resumes at checking
    /// the destination, never at copying again (SYNC-04).
    pub fn step_done(
        &mut self,
        id: RecordId,
        step: u32,
        copied: &[(LocalId, Uid)],
    ) -> Result<(), StoreError> {
        let tx = self
            .db
            .transaction()
            .map_err(StoreError::sqlite("starting a step"))?;
        tx.execute(
            "UPDATE journal SET step = max(step, ?2) WHERE id = ?1",
            params![id.0, step],
        )
        .map_err(StoreError::sqlite("committing a step"))?;
        for (message, to) in copied {
            tx.execute(
                "UPDATE journal_targets SET mailbox = ?3, uidvalidity = ?4, uid = ?5
                 WHERE record = ?1 AND message = ?2",
                params![
                    id.0,
                    message.0,
                    to.mailbox,
                    to.validity.0.get(),
                    to.uid.get()
                ],
            )
            .map_err(StoreError::sqlite("keeping a copy's place"))?;
        }
        tx.commit()
            .map_err(StoreError::sqlite("committing a step"))?;
        next_step();
        hook(Step::GestureStep).map_err(|e| StoreError::io("committing a step", &self.dir, e))
    }

    /// The sending was cut short, its record in flight unknown to its
    /// caller (a suspend, a dead link): every record `sending` is to check
    /// (SYNC-14). How many.
    pub fn sending_cut(&mut self) -> Result<usize, StoreError> {
        let ids: Vec<i64> = {
            let mut statement = self
                .db
                .prepare("SELECT id FROM journal WHERE state = 'sending'")
                .map_err(StoreError::sqlite("listing the records in flight"))?;
            statement
                .query_map([], |r| r.get(0))
                .and_then(|rows| rows.collect())
                .map_err(StoreError::sqlite("listing the records in flight"))?
        };
        for id in &ids {
            self.uncertain(RecordId(*id))?;
        }
        Ok(ids.len())
    }

    /// How many times a record's commands were cut before their answer
    /// (SYNC-14): the third, and hocus-owl gives up knowing.
    pub fn rounds(&self, id: RecordId) -> Result<u32, StoreError> {
        self.db
            .query_row(
                "SELECT attempts FROM journal WHERE id = ?1",
                params![id.0],
                |r| r.get(0),
            )
            .optional()
            .map(Option::unwrap_or_default)
            .map_err(StoreError::sqlite("reading a record's rounds"))
    }

    /// Three rounds without an answer (section 3): the targets still
    /// waiting are refused in `words`, and the record ends.
    pub fn give_up(&mut self, id: RecordId, words: &str) -> Result<Option<i64>, StoreError> {
        let Some(record) = self.record_of(id)? else {
            return Ok(None);
        };
        let outcomes: Vec<Answered> = record
            .targets
            .iter()
            .filter(|t| t.state == super::TargetState::Waiting)
            .map(|t| Answered {
                outcome: Outcome {
                    message: t.message,
                    result: TargetResult::Refused(words.to_owned()),
                    sent_to: None,
                    modseq: None,
                },
                answer: Answer::default(),
            })
            .collect();
        self.settle_answered(id, &outcomes)
    }

    /// [`Store::settle`], with what the server said of each target written
    /// as its word in the same transaction: flags, Gmail's labels, a move's
    /// places; of a target done, and of one moot that the sender read (the
    /// phone dealt with it: the store learns how at once, and a Plus tard
    /// return is not made again from what the store still believed). The
    /// checkpoints do not move: the catch-up still reads those messages.
    pub fn settle_answered(
        &mut self,
        id: RecordId,
        answered: &[Answered],
    ) -> Result<Option<i64>, StoreError> {
        let record = read_record(&self.db, id)?;
        if !matches!(record.state, RecordState::Sending | RecordState::Checking) {
            return Ok(None);
        }
        let outcomes: Vec<Outcome> = answered.iter().map(|a| a.outcome.clone()).collect();
        let tx = self
            .db
            .transaction()
            .map_err(StoreError::sqlite("starting a settle"))?;
        super::send::settle_in(&tx, &record, &outcomes)?;
        for a in answered {
            let read = matches!(a.outcome.result, TargetResult::Done | TargetResult::Moot);
            if read
                && record.targets.iter().any(|t| {
                    t.message == a.outcome.message && t.state == super::TargetState::Waiting
                })
            {
                write_answer(&tx, a.outcome.message, &a.answer)?;
            }
        }
        tx.commit()
            .map_err(StoreError::sqlite("committing a settle"))?;
        Ok(Some(super::last_seq(&self.db)?))
    }

    /// Where the user's last `trash` done took `message` from (section 11):
    /// the place it was sent from, where "Remettre" and Annuler put it
    /// back on a plain server.
    pub fn trash_source(&self, message: LocalId) -> Result<Option<Uid>, StoreError> {
        let row: Option<(Option<String>, Option<i64>, Option<i64>)> = self
            .db
            .query_row(
                "SELECT t.mailbox, t.uidvalidity, t.uid
                 FROM journal_targets t JOIN journal j ON j.id = t.record
                 WHERE t.message = ?1 AND j.kind = 'trash' AND j.actor = 'user'
                   AND j.state IN ('done', 'undone') AND t.state = 'done'
                 ORDER BY j.id DESC LIMIT 1",
                params![message.0],
                |r| Ok((r.get(0)?, r.get(1)?, r.get(2)?)),
            )
            .optional()
            .map_err(StoreError::sqlite(
                "reading where a trash took a message from",
            ))?;
        let Some((Some(mailbox), Some(validity), Some(uid))) = row else {
            return Ok(None);
        };
        let place = NonZeroU32::new(validity as u32)
            .zip(NonZeroU32::new(uid as u32))
            .map(|(validity, uid)| Uid {
                mailbox,
                validity: UidValidity(validity),
                uid,
            });
        Ok(place)
    }

    /// Gmail gave `message` another `X-GM-MSGID` after a round trip through
    /// the Trash (sync pitfalls, open question 3): the store follows, unless
    /// another message already holds that id. Whether it took it.
    pub fn renumbered(&mut self, message: LocalId, gm: GmMsgId) -> Result<bool, StoreError> {
        let changed = self
            .db
            .execute(
                "UPDATE messages SET gm_msgid = ?2
                 WHERE id = ?1 AND gm_msgid IS NOT ?2
                   AND NOT EXISTS (SELECT 1 FROM messages WHERE gm_msgid = ?2)",
                params![message.0, gm.0 as i64],
            )
            .map_err(StoreError::sqlite("writing a message's Gmail id"))?;
        Ok(changed > 0)
    }

    /// A folder hocus-owl created on the server: the archive folder (section
    /// 2). Kept, as every name hocus-owl owns.
    pub fn created_archive(&mut self, name: &str) -> Result<(), StoreError> {
        self.db
            .execute(
                "INSERT OR IGNORE INTO own_labels (name, kind, created_at)
                 VALUES (?1, 'archive', ?2)",
                params![name, crate::store::now()],
            )
            .map(|_| ())
            .map_err(StoreError::sqlite("keeping the archive folder's name"))
    }

    /// The server's MOVE and UIDPLUS, as a gesture session last saw them:
    /// what the window offers on a plain server (section 12).
    pub fn server_can(&mut self, moves: bool, uidplus: bool) -> Result<(), StoreError> {
        self.db
            .execute(
                "UPDATE meta SET server_move = ?1, server_uidplus = ?2",
                params![moves, uidplus],
            )
            .map(|_| ())
            .map_err(StoreError::sqlite("keeping what the server can do"))
    }
}

/// What the server said of a target done, written as its state: its flags,
/// its labels (an INBOX place gone with `\Inbox`), and a move's places.
/// Flags and labels a catch-up has since read at a higher MODSEQ are left
/// as that read said: newer than the answer.
fn write_answer(tx: &Transaction<'_>, message: LocalId, answer: &Answer) -> Result<(), StoreError> {
    let err = || StoreError::sqlite("writing the server's answer");
    let at = answer.modseq.as_ref();
    let stored: Option<i64> = match at {
        Some((at, _)) => tx
            .query_row(
                "SELECT l.modseq FROM locations l JOIN mailboxes b ON b.id = l.mailbox
                 WHERE l.message = ?1 AND b.name = ?2 AND b.uidvalidity = ?3 AND l.uid = ?4",
                params![message.0, at.mailbox, at.validity.0.get(), at.uid.get()],
                |r| r.get(0),
            )
            .optional()
            .map_err(err())?
            .flatten(),
        None => None,
    };
    let newer_here = at
        .zip(stored)
        .is_some_and(|((_, answered), stored)| stored as u64 > *answered);
    let states = !newer_here && (answer.flags.is_some() || answer.labels.is_some());
    if let Some(flags) = answer.flags.as_ref().filter(|_| states) {
        tx.execute(
            "UPDATE messages SET flags = ?2 WHERE id = ?1",
            params![message.0, flags.join(" ")],
        )
        .map_err(err())?;
    }
    if let Some(labels) = answer.labels.as_ref().filter(|_| states) {
        tx.execute("DELETE FROM labels WHERE message = ?1", params![message.0])
            .map_err(err())?;
        for label in labels {
            tx.execute(
                "INSERT OR IGNORE INTO labels (message, label) VALUES (?1, ?2)",
                params![message.0, label],
            )
            .map_err(err())?;
        }
        if !labels.iter().any(|l| l == super::INBOX) {
            tx.execute(
                "DELETE FROM locations WHERE message = ?1 AND mailbox IN
                     (SELECT id FROM mailboxes
                      WHERE special_use IS NULL AND upper(name) = 'INBOX')",
                params![message.0],
            )
            .map_err(err())?;
        }
    }
    if let Some((from, to)) = &answer.moved {
        tx.execute(
            "DELETE FROM locations WHERE message = ?1 AND uid = ?3 AND mailbox =
                 (SELECT id FROM mailboxes WHERE name = ?2)",
            params![message.0, from.mailbox, from.uid.get()],
        )
        .map_err(err())?;
        // The new place, where the store knows its mailbox under the same
        // UIDVALIDITY; else the catch-up finds it there, as a phone's move.
        if let Some(to) = to {
            // A mailbox the copy listed but never opened (an empty archive
            // folder) learns its UIDVALIDITY from `COPYUID`; one known
            // under another is the copy's to re-map (SYNC-02).
            tx.execute(
                "INSERT INTO mailboxes (name, uidvalidity) VALUES (?1, ?2)
                 ON CONFLICT (name) DO UPDATE SET uidvalidity = excluded.uidvalidity
                 WHERE uidvalidity IS NULL",
                params![to.mailbox, to.validity.0.get()],
            )
            .map_err(err())?;
            tx.execute(
                "INSERT OR IGNORE INTO locations (message, mailbox, uid)
                 SELECT ?1, id, ?4 FROM mailboxes WHERE name = ?2 AND uidvalidity = ?3",
                params![message.0, to.mailbox, to.validity.0.get(), to.uid.get()],
            )
            .map_err(err())?;
        }
    }
    if states {
        // The message's state is now the answer's: the MODSEQ it came with
        // at its place, none known at its other places.
        let (mailbox, validity, uid, modseq) = match at {
            Some((at, modseq)) => (
                Some(at.mailbox.as_str()),
                Some(at.validity.0.get()),
                Some(at.uid.get()),
                Some(*modseq as i64),
            ),
            None => (None, None, None, None),
        };
        tx.execute(
            "UPDATE locations SET modseq = CASE
                 WHEN uid = ?4 AND mailbox =
                     (SELECT id FROM mailboxes WHERE name = ?2 AND uidvalidity = ?3)
                 THEN ?5 END
             WHERE message = ?1",
            params![message.0, mailbox, validity, uid, modseq],
        )
        .map_err(err())?;
    }
    add_change(tx, ChangeKind::Settled, Some(message), None)
}
