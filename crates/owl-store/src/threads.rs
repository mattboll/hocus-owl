//! Conversations (copy.md, section 9). On Gmail a message is put in its
//! `X-GM-THRID`'s conversation as it is stored (`store.rs`). Elsewhere it is
//! stored without one, and the sync threads it afterwards: the store lists
//! what waits, answers the lookups the sync's rules need, and applies their
//! decision, merges included, in one transaction per batch. The rules
//! themselves are the sync's (`owl_sync::threads`).

use owl_types::LocalId;
use rusqlite::{Connection, OptionalExtension, Transaction, params};

use crate::error::StoreError;
use crate::store::Store;

/// A conversation's row.
#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord, Hash)]
pub struct ThreadId(pub i64);

/// A message not in a conversation yet, as threading reads it.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Unthreaded {
    pub id: LocalId,
    pub message_id: Option<String>,
    /// References' and In-Reply-To's ids, in order: the last is the parent.
    pub references: Vec<String>,
    pub subject: String,
    /// Seconds since the epoch, UTC.
    pub internal_date: i64,
    /// Every address it names, normalised.
    pub people: Vec<String>,
}

/// A message the subject fallback may join, already in a conversation.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct SameSubject {
    pub id: LocalId,
    pub thread: ThreadId,
    pub people: Vec<String>,
}

/// Where a message goes.
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct Decision {
    /// The conversations it links: none makes a new one; several are
    /// merged into the oldest.
    pub join: Vec<ThreadId>,
    /// The key a later message joins it by, for a message without
    /// references.
    pub base_subject: Option<String>,
}

/// A message of a conversation, as its tree is built from.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Member {
    pub id: LocalId,
    pub message_id: Option<String>,
    pub references: Vec<String>,
    pub internal_date: i64,
}

/// What a decision may look up, inside the threading's transaction: the
/// messages threaded before it in the same batch are seen.
pub struct Lookup<'a> {
    db: &'a Connection,
}

impl Lookup<'_> {
    /// The conversations, off Gmail, of the messages that have one of
    /// `ids` as their Message-ID or among their references.
    pub fn threads_of(&self, ids: &[String]) -> Result<Vec<ThreadId>, StoreError> {
        let mut statement = self
            .db
            .prepare_cached(
                "SELECT thread FROM messages
                 WHERE message_id = ?1 AND thread IS NOT NULL AND gm_thrid IS NULL
                 UNION
                 SELECT m.thread FROM refs r JOIN messages m ON m.id = r.message
                 WHERE r.referenced = ?1 AND m.thread IS NOT NULL AND m.gm_thrid IS NULL",
            )
            .map_err(StoreError::sqlite("looking up a conversation"))?;
        let mut threads = Vec::new();
        for id in ids {
            let found = statement
                .query_map(params![id], |r| r.get(0).map(ThreadId))
                .and_then(|rows| rows.collect::<Result<Vec<_>, _>>())
                .map_err(StoreError::sqlite("looking up a conversation"))?;
            threads.extend(found);
        }
        threads.sort();
        threads.dedup();
        Ok(threads)
    }

    /// The messages in a conversation, off Gmail, whose base subject is
    /// `base`, received between `from` and `to` (seconds, UTC).
    pub fn same_subject(
        &self,
        base: &str,
        from: i64,
        to: i64,
    ) -> Result<Vec<SameSubject>, StoreError> {
        let mut statement = self
            .db
            .prepare_cached(
                "SELECT id, thread FROM messages
                 WHERE base_subject = ?1 AND internal_date BETWEEN ?2 AND ?3
                   AND thread IS NOT NULL AND gm_thrid IS NULL
                 ORDER BY id",
            )
            .map_err(StoreError::sqlite("looking up a subject"))?;
        let found: Vec<(i64, i64)> = statement
            .query_map(params![base, from, to], |r| Ok((r.get(0)?, r.get(1)?)))
            .and_then(|rows| rows.collect())
            .map_err(StoreError::sqlite("looking up a subject"))?;
        found
            .into_iter()
            .map(|(id, thread)| {
                Ok(SameSubject {
                    id: LocalId(id),
                    thread: ThreadId(thread),
                    people: people(self.db, id)?,
                })
            })
            .collect()
    }
}

impl Store {
    /// Puts up to `limit` messages waiting for a conversation (off Gmail)
    /// in one, oldest stored first, in one transaction: `decide` says
    /// which conversations each links. How many were threaded; none left
    /// when fewer than `limit`.
    pub fn thread_pending(
        &mut self,
        limit: u32,
        mut decide: impl FnMut(&Lookup<'_>, &Unthreaded) -> Result<Decision, StoreError>,
    ) -> Result<usize, StoreError> {
        let done = self.thread_in_one(limit, &mut decide);
        if let Err(e) = &done
            && let Some(pause) = e.pause()
        {
            self.pause(pause);
        }
        done
    }

    fn thread_in_one(
        &mut self,
        limit: u32,
        decide: &mut impl FnMut(&Lookup<'_>, &Unthreaded) -> Result<Decision, StoreError>,
    ) -> Result<usize, StoreError> {
        let tx = self
            .db
            .transaction()
            .map_err(StoreError::sqlite("starting to thread messages"))?;
        let waiting = unthreaded(&tx, limit)?;
        for message in &waiting {
            let decision = decide(&Lookup { db: &tx }, message)?;
            apply(&tx, message.id, &decision)?;
        }
        tx.commit()
            .map_err(StoreError::sqlite("committing conversations"))?;
        Ok(waiting.len())
    }

    /// The message's conversation, if it has one yet.
    pub fn thread_of(&self, id: LocalId) -> Result<Option<ThreadId>, StoreError> {
        thread_of(&self.db, id)
    }

    /// Every message of a conversation, oldest first.
    pub fn conversation(&self, thread: ThreadId) -> Result<Vec<Member>, StoreError> {
        conversation(&self.db, thread)
    }
}

pub(crate) fn thread_of(db: &Connection, id: LocalId) -> Result<Option<ThreadId>, StoreError> {
    db.query_row(
        "SELECT thread FROM messages WHERE id = ?1",
        params![id.0],
        |r| r.get::<_, Option<i64>>(0),
    )
    .optional()
    .map(|t| t.flatten().map(ThreadId))
    .map_err(StoreError::sqlite("reading a message's conversation"))
}

pub(crate) fn conversation(db: &Connection, thread: ThreadId) -> Result<Vec<Member>, StoreError> {
    let mut statement = db
        .prepare(
            "SELECT id, message_id, internal_date FROM messages WHERE thread = ?1
             ORDER BY internal_date, id",
        )
        .map_err(StoreError::sqlite("reading a conversation"))?;
    let rows: Vec<(i64, Option<String>, i64)> = statement
        .query_map(params![thread.0], |r| Ok((r.get(0)?, r.get(1)?, r.get(2)?)))
        .and_then(|rows| rows.collect())
        .map_err(StoreError::sqlite("reading a conversation"))?;
    rows.into_iter()
        .map(|(id, message_id, internal_date)| {
            Ok(Member {
                id: LocalId(id),
                message_id,
                references: references(db, id)?,
                internal_date,
            })
        })
        .collect()
}

fn unthreaded(db: &Connection, limit: u32) -> Result<Vec<Unthreaded>, StoreError> {
    let mut statement = db
        .prepare(
            "SELECT id, message_id, subject, internal_date FROM messages
             WHERE thread IS NULL AND gm_thrid IS NULL ORDER BY id LIMIT ?1",
        )
        .map_err(StoreError::sqlite("listing messages to thread"))?;
    let rows: Vec<(i64, Option<String>, String, i64)> = statement
        .query_map(params![limit], |r| {
            Ok((r.get(0)?, r.get(1)?, r.get(2)?, r.get(3)?))
        })
        .and_then(|rows| rows.collect())
        .map_err(StoreError::sqlite("listing messages to thread"))?;
    rows.into_iter()
        .map(|(id, message_id, subject, internal_date)| {
            Ok(Unthreaded {
                id: LocalId(id),
                message_id,
                references: references(db, id)?,
                subject,
                internal_date,
                people: people(db, id)?,
            })
        })
        .collect()
}

fn references(db: &Connection, id: i64) -> Result<Vec<String>, StoreError> {
    let mut statement = db
        .prepare_cached("SELECT referenced FROM refs WHERE message = ?1 ORDER BY position")
        .map_err(StoreError::sqlite("reading references"))?;
    statement
        .query_map(params![id], |r| r.get(0))
        .and_then(|rows| rows.collect())
        .map_err(StoreError::sqlite("reading references"))
}

fn people(db: &Connection, id: i64) -> Result<Vec<String>, StoreError> {
    let mut statement = db
        .prepare_cached(
            "SELECT DISTINCT normalised FROM addresses WHERE message = ?1 ORDER BY normalised",
        )
        .map_err(StoreError::sqlite("reading addresses"))?;
    statement
        .query_map(params![id], |r| r.get(0))
        .and_then(|rows| rows.collect())
        .map_err(StoreError::sqlite("reading addresses"))
}

/// The message in its conversation; the others it links merged into the
/// oldest, their messages' changes recorded for readers.
fn apply(tx: &Transaction<'_>, id: LocalId, decision: &Decision) -> Result<(), StoreError> {
    let err = StoreError::sqlite;
    let mut join = decision.join.clone();
    join.sort();
    join.dedup();
    let target = match join.first() {
        Some(oldest) => *oldest,
        None => tx
            .query_row(
                "INSERT INTO threads (gm_thrid) VALUES (NULL) RETURNING id",
                [],
                |r| r.get(0).map(ThreadId),
            )
            .map_err(err("making a conversation"))?,
    };
    for other in join.iter().skip(1) {
        tx.execute(
            "INSERT INTO changes (what, message) SELECT 'thread', id FROM messages WHERE thread = ?1",
            params![other.0],
        )
        .and_then(|_| {
            tx.execute(
                "UPDATE messages SET thread = ?2 WHERE thread = ?1",
                params![other.0, target.0],
            )
        })
        .and_then(|_| tx.execute("DELETE FROM threads WHERE id = ?1", params![other.0]))
        .map_err(err("merging conversations"))?;
    }
    tx.execute(
        "UPDATE messages SET thread = ?2, base_subject = ?3 WHERE id = ?1",
        params![id.0, target.0, decision.base_subject],
    )
    .and_then(|_| {
        tx.execute(
            "INSERT INTO changes (what, message) VALUES ('thread', ?1)",
            params![id.0],
        )
    })
    .map_err(err("putting a message in its conversation"))?;
    Ok(())
}
