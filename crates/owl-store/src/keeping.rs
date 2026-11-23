//! What keeping up asks of the store (copy.md, section 7): a mailbox's
//! checkpoints, the places stored in it, and a catch-up's changes written
//! with its checkpoint in one transaction (SYNC-33), so a stop between the
//! server's answer and the commit costs a catch-up done again, never a
//! change missed.
//!
//! A catch-up reads the server, then writes; the sender may write the
//! server's answer to a gesture in between (#99). A catch-up never writes
//! a place's state older than what the store holds: where the server gives
//! MODSEQs, a row read at a lower MODSEQ than the place's is dropped; where
//! it does not, a message the sender settled since the catch-up began
//! reading is left as the answer said, and the mailbox's HIGHESTMODSEQ
//! does not move, so the next catch-up reads that message again.

use std::collections::BTreeSet;
use std::num::NonZeroU32;

use owl_types::{LocalId, UidValidity};
use rusqlite::{OptionalExtension, params};

use crate::MessageState;
use crate::error::StoreError;
use crate::faults::{Step, hook, next_catch_up};
use crate::store::Store;

/// What the store keeps of a mailbox for keeping up.
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq)]
pub struct Checkpoint {
    pub validity: Option<UidValidity>,
    /// The HIGHESTMODSEQ of the last catch-up: changes after it are new.
    pub highest_modseq: Option<u64>,
    /// The UIDNEXT of the last catch-up: UIDs from it on are new mail.
    pub uid_next: Option<u32>,
    /// EXISTS at the last catch-up.
    pub exists_seen: Option<u32>,
    /// The copy's headers checkpoint: the lowest UID its first phase did.
    pub headers_floor: Option<u32>,
    /// Seconds since the epoch, UTC: the last time every flag was read.
    pub last_full_read: Option<i64>,
}

/// A message's flags or labels as the server has them now: what was not
/// read is `None`, and stays as stored.
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct Changed {
    pub uid: u32,
    pub flags: Option<Vec<String>>,
    pub labels: Option<Vec<String>>,
    /// The MODSEQ the server gave with them (CONDSTORE).
    pub modseq: Option<u64>,
}

/// One mailbox's catch-up: what changed, what left, and the checkpoint
/// that covers them.
#[derive(Debug, Clone, Copy)]
pub struct CaughtUp<'a> {
    pub mailbox: &'a str,
    pub validity: UidValidity,
    pub changed: &'a [Changed],
    /// UIDs gone from the mailbox, by a signal the sync trusts (SYNC-01):
    /// their places are removed; a message left with none is
    /// `deleted_on_server`, kept and searchable.
    pub gone: &'a [u32],
    pub highest_modseq: Option<u64>,
    pub uid_next: Option<u32>,
    pub exists: Option<u32>,
    /// When every flag of the mailbox was just read, UTC seconds.
    pub full_read_at: Option<i64>,
    /// The change feed's last seq ([`Store::last_seq`]) when the catch-up
    /// began reading the mailbox: an answer the sender wrote since may be
    /// newer than the read. `None`: none is taken as newer.
    pub began: Option<i64>,
}

/// What a catch-up changed in the store.
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq)]
pub struct Applied {
    /// Messages whose flags, labels or state changed.
    pub changed: u64,
    /// Places removed.
    pub gone: u64,
    /// Messages left as they were: what the store holds of them is newer
    /// than the catch-up's read (#99).
    pub older: u64,
}

impl Store {
    /// The checkpoints of `mailbox`, if the store knows it.
    pub fn checkpoint(&self, mailbox: &str) -> Result<Option<Checkpoint>, StoreError> {
        self.db
            .query_row(
                "SELECT uidvalidity, highestmodseq, uidnext, exists_seen, headers_floor,
                        last_full_read
                 FROM mailboxes WHERE name = ?1",
                params![mailbox],
                |r| {
                    Ok(Checkpoint {
                        validity: r
                            .get::<_, Option<u32>>(0)?
                            .and_then(NonZeroU32::new)
                            .map(UidValidity),
                        highest_modseq: r.get::<_, Option<i64>>(1)?.map(|m| m as u64),
                        uid_next: r.get(2)?,
                        exists_seen: r.get(3)?,
                        headers_floor: r.get(4)?,
                        last_full_read: r.get(5)?,
                    })
                },
            )
            .optional()
            .map_err(StoreError::sqlite("reading a mailbox's checkpoints"))
    }

    /// The UIDs of `mailbox` the store holds a message at, ascending.
    pub fn places(&self, mailbox: &str) -> Result<Vec<u32>, StoreError> {
        let mut statement = self
            .db
            .prepare(
                "SELECT l.uid FROM locations l JOIN mailboxes b ON b.id = l.mailbox
                 WHERE b.name = ?1 ORDER BY l.uid",
            )
            .map_err(StoreError::sqlite("listing a mailbox's places"))?;
        statement
            .query_map(params![mailbox], |r| r.get(0))
            .and_then(|rows| rows.collect())
            .map_err(StoreError::sqlite("listing a mailbox's places"))
    }

    /// Of `ids`, the messages still header-only, in order.
    pub fn header_only(&self, ids: &[LocalId]) -> Result<Vec<LocalId>, StoreError> {
        let mut statement = self
            .db
            .prepare_cached("SELECT content = 'headers' FROM messages WHERE id = ?1")
            .map_err(StoreError::sqlite("reading a message's content"))?;
        let mut out = Vec::new();
        for id in ids {
            let headers: Option<bool> = statement
                .query_row(params![id.0], |r| r.get(0))
                .optional()
                .map_err(StoreError::sqlite("reading a message's content"))?;
            if headers == Some(true) {
                out.push(*id);
            }
        }
        Ok(out)
    }

    /// A catch-up's changes, its places gone and its checkpoint, in one
    /// transaction. A message found at a place again is present again.
    pub fn caught_up(&mut self, c: &CaughtUp<'_>) -> Result<Applied, StoreError> {
        next_catch_up();
        let err = StoreError::sqlite;
        let dir = self.dir.clone();
        let tx = self
            .db
            .transaction()
            .map_err(err("starting a catch-up's transaction"))?;
        let mailbox: i64 = tx
            .query_row(
                "SELECT id FROM mailboxes WHERE name = ?1 AND uidvalidity = ?2",
                params![c.mailbox, c.validity.0.get()],
                |r| r.get(0),
            )
            .optional()
            .map_err(err("finding a caught-up mailbox"))?
            .ok_or_else(|| StoreError::Corrupt {
                doing: "recording a catch-up",
                what: "a mailbox not known under that UIDVALIDITY".to_owned(),
            })?;
        let mut applied = Applied::default();
        // Messages the sender settled since this catch-up began reading.
        let answered: BTreeSet<i64> = match c.began {
            Some(seq) => {
                let mut statement = tx
                    .prepare(
                        "SELECT DISTINCT message FROM changes
                         WHERE seq > ?1 AND what = 'settled' AND message IS NOT NULL",
                    )
                    .map_err(err("reading what was settled since a catch-up began"))?;
                statement
                    .query_map(params![seq], |r| r.get(0))
                    .and_then(|rows| rows.collect())
                    .map_err(err("reading what was settled since a catch-up began"))?
            }
            None => BTreeSet::new(),
        };
        // A message left for the next catch-up: the checkpoint stays.
        let mut held = false;
        // Messages here already that got `\Inbox` back (S15).
        let mut back: Vec<i64> = Vec::new();
        for changed in c.changed {
            let place: Option<(i64, Option<i64>)> = tx
                .query_row(
                    "SELECT message, modseq FROM locations WHERE mailbox = ?1 AND uid = ?2",
                    params![mailbox, changed.uid],
                    |r| Ok((r.get(0)?, r.get(1)?)),
                )
                .optional()
                .map_err(err("finding a changed message"))?;
            // Not stored yet: the copy brings it with what it has then.
            let Some((message, stored)) = place else {
                continue;
            };
            let older = match (changed.modseq, stored) {
                (Some(read), Some(stored)) => read < stored as u64,
                // No MODSEQ to compare: an answer written since the read
                // began is taken as newer, and the message read again.
                _ => {
                    let answered = answered.contains(&message);
                    held |= answered;
                    answered
                }
            };
            if older {
                applied.older += 1;
                continue;
            }
            if let Some(modseq) = changed.modseq {
                tx.execute(
                    "UPDATE locations SET modseq = ?3
                     WHERE mailbox = ?1 AND uid = ?2 AND modseq IS NOT ?3",
                    params![mailbox, changed.uid, modseq as i64],
                )
                .map_err(err("recording a place's MODSEQ"))?;
            }
            let mut touched = 0;
            if let Some(flags) = &changed.flags {
                touched += tx
                    .execute(
                        "UPDATE messages SET flags = ?2 WHERE id = ?1 AND flags <> ?2",
                        params![message, flags.join(" ")],
                    )
                    .map_err(err("recording a message's flags"))?;
            }
            if let Some(labels) = &changed.labels {
                let mut stored: Vec<String> = {
                    let mut statement = tx
                        .prepare_cached("SELECT label FROM labels WHERE message = ?1")
                        .map_err(err("reading a message's labels"))?;
                    statement
                        .query_map(params![message], |r| r.get(0))
                        .and_then(|rows| rows.collect())
                        .map_err(err("reading a message's labels"))?
                };
                stored.sort();
                let mut now = labels.clone();
                now.sort();
                now.dedup();
                if stored != now {
                    let inbox =
                        |labels: &[String]| labels.iter().any(|l| l == crate::journal::INBOX);
                    if !inbox(&stored) && inbox(&now) {
                        back.push(message);
                    }
                    tx.execute("DELETE FROM labels WHERE message = ?1", params![message])
                        .map_err(err("replacing a message's labels"))?;
                    for label in &now {
                        tx.execute(
                            "INSERT INTO labels (message, label) VALUES (?1, ?2)",
                            params![message, label],
                        )
                        .map_err(err("replacing a message's labels"))?;
                    }
                    touched += 1;
                }
            }
            touched += tx
                .execute(
                    "UPDATE messages SET state = 'present' WHERE id = ?1 AND state = ?2",
                    params![message, MessageState::DeletedOnServer.as_str()],
                )
                .map_err(err("recording a message present again"))?;
            if touched > 0 {
                applied.changed += 1;
                tx.execute(
                    "INSERT INTO changes (what, message) VALUES ('message', ?1)",
                    params![message],
                )
                .map_err(err("recording a change"))?;
            }
        }
        back_elsewhere(&tx, &back)?;
        for uid in c.gone {
            let message: Option<i64> = tx
                .query_row(
                    "DELETE FROM locations WHERE mailbox = ?1 AND uid = ?2 RETURNING message",
                    params![mailbox, uid],
                    |r| r.get(0),
                )
                .optional()
                .map_err(err("removing a place"))?;
            let Some(message) = message else { continue };
            applied.gone += 1;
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
        }
        tx.execute(
            "UPDATE mailboxes SET highestmodseq = coalesce(?2, highestmodseq),
                 uidnext = coalesce(?3, uidnext), exists_seen = coalesce(?4, exists_seen),
                 last_full_read = coalesce(?5, last_full_read)
             WHERE id = ?1",
            params![
                mailbox,
                c.highest_modseq.filter(|_| !held).map(|m| m as i64),
                c.uid_next,
                c.exists,
                c.full_read_at
            ],
        )
        .map_err(err("recording a catch-up's checkpoint"))?;
        hook(Step::CaughtUp).map_err(|e| StoreError::io("recording a catch-up", &dir, e))?;
        tx.commit().map_err(err("committing a catch-up"))?;
        Ok(applied)
    }
}

/// Conversations put back in the inbox elsewhere (S15): Gmail's own snooze
/// returning, the phone's "move to inbox". hocus-owl holds no record on
/// them: a message a gesture of ours not settled yet changes the inbox of
/// is ours, and so is one the last of our records on its inbox put back
/// (a catch-up that read the server before our answer may have written
/// it out again meanwhile). A message new here is new mail, not a return:
/// only messages stored before get here.
fn back_elsewhere(tx: &rusqlite::Transaction<'_>, messages: &[i64]) -> Result<(), StoreError> {
    let err = StoreError::sqlite;
    let mut seen = std::collections::BTreeSet::new();
    for message in messages {
        let (key, ours): (i64, bool) = tx
            .query_row(
                "SELECT coalesce(m.thread, -m.id),
                        EXISTS (SELECT 1 FROM journal_targets t JOIN journal j ON j.id = t.record
                                WHERE t.message = m.id
                                  AND j.state IN ('recorded', 'waiting', 'sending', 'checking')
                                  AND json_type(t.before, '$.inbox') IS NOT NULL)
                        OR coalesce((SELECT NOT json_extract(t.before, '$.inbox')
                                     FROM journal_targets t JOIN journal j ON j.id = t.record
                                     WHERE t.message = m.id AND t.state = 'done'
                                       AND json_type(t.before, '$.inbox') IS NOT NULL
                                     ORDER BY j.id DESC LIMIT 1), 0)
                 FROM messages m WHERE m.id = ?1",
                params![message],
                |r| Ok((r.get(0)?, r.get(1)?)),
            )
            .map_err(err("reading a message back in the inbox"))?;
        if ours || !seen.insert(key) {
            continue;
        }
        let conversation = owl_types::ConversationId::from_key(key);
        crate::journal::mark_elsewhere(tx, conversation, crate::store::now())?;
        tracing::info!(conversation = key, "back in the inbox from elsewhere");
    }
    Ok(())
}
