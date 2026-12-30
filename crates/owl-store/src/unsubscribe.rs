//! Unsubscribing (gmail-misses.md section 1.3, migration 0023): the
//! journal's record of each, written before anything leaves, held while
//! the user can still take it back, then sent by the background process
//! and settled; and the sources the user left, with when. The way is read
//! again from the message's fact here, never taken from a program.

use owl_facts::Unsubscribe;
use owl_types::LocalId;
use rusqlite::{Connection, OptionalExtension, params};

use crate::error::StoreError;
use crate::journal::{ChangeKind, add_change};
use crate::reader::Reader;
use crate::store::{Store, now};

/// A record's state: `held` (the user can take it back), `sending`,
/// then one of the last four.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum UnsubscribeState {
    Held,
    Sending,
    Done,
    /// The sender answered with this HTTP status.
    Refused(u16),
    /// No answer: no network, a timeout, a redirection, an answer that
    /// does not read. It may or may not have reached the sender.
    Failed,
    Cancelled,
}

/// Why a message cannot be unsubscribed from here.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum NotOffered {
    /// No such message, or it offers no way (its fact).
    None,
    /// Only its header fields are here: its authentication is not known.
    HeadersOnly,
    /// In Spam: unsubscribing confirms the address to a spammer.
    Spam,
    /// Its way is the sender's page: the window opens it, nothing is sent.
    Page,
    /// A record of it is held or sending already.
    Pending,
}

/// What the window shows of unsubscribing on a fold, a row or a
/// message's head: "Se désabonner" while `way` is some, "Désabonné le…"
/// while `left` is.
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct UnsubscribeShown {
    /// The way offered; `None` when it is not (no way, Spam, a header-only
    /// copy), or when its source was left and nothing came since: nothing
    /// to leave again.
    pub way: Option<Unsubscribe>,
    pub left: Option<Unsubscribed>,
}

/// A record just written.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Held {
    pub record: i64,
    pub way: Unsubscribe,
    /// The fold's title, else the sender: what the toast names.
    pub title: String,
}

/// A source the user left: when, and how many of its mails came since.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct Unsubscribed {
    pub at: i64,
    pub since: u64,
}

impl Store {
    /// Holds an unsubscribing from `message` by its one-click way: the
    /// record, written before anything leaves. By mail, the outbox's entry
    /// is the record (the caller builds it); `way` says which.
    pub fn unsubscribe_hold(
        &mut self,
        message: LocalId,
    ) -> Result<Result<Held, NotOffered>, StoreError> {
        let err = StoreError::sqlite;
        let tx = self
            .db
            .transaction()
            .map_err(err("starting an unsubscribing"))?;
        let found = offered(&tx, message)?;
        let (way, source, title) = match found {
            Ok(found) => found,
            Err(why) => return Ok(Err(why)),
        };
        let pending: bool = tx
            .query_row(
                "SELECT EXISTS (SELECT 1 FROM unsubscribes WHERE state IN ('held', 'sending')
                                AND (message = ?1 OR (source IS NOT NULL AND source = ?2)))",
                params![message.0, source],
                |r| r.get(0),
            )
            .map_err(err("reading the unsubscribings held"))?;
        if pending {
            return Ok(Err(NotOffered::Pending));
        }
        let kind = match way {
            Unsubscribe::OneClick { .. } => "one_click",
            Unsubscribe::Mail { .. } => "mail",
            Unsubscribe::Page { .. } => return Ok(Err(NotOffered::Page)),
            Unsubscribe::None => return Ok(Err(NotOffered::None)),
        };
        tx.execute(
            "INSERT INTO unsubscribes (message, source, way, held_at) VALUES (?1, ?2, ?3, ?4)",
            params![message.0, source, kind, now()],
        )
        .map_err(err("holding an unsubscribing"))?;
        let record = tx.last_insert_rowid();
        add_change(&tx, ChangeKind::Unsubscribe, Some(message), None)?;
        tx.commit().map_err(err("committing an unsubscribing"))?;
        Ok(Ok(Held { record, way, title }))
    }

    /// By mail: the outbox's entry that sends it.
    pub fn unsubscribe_by_entry(&mut self, record: i64, entry: i64) -> Result<(), StoreError> {
        self.db
            .execute(
                "UPDATE unsubscribes SET outbox = ?2 WHERE id = ?1",
                params![record, entry],
            )
            .map(|_| ())
            .map_err(StoreError::sqlite("naming an unsubscribing's mail"))
    }

    /// The user took it back while it was held: whether it was.
    pub fn unsubscribe_cancel(&mut self, record: i64) -> Result<bool, StoreError> {
        self.unsubscribe_move(record, "held", "cancelled", None)
    }

    /// Annuler: whether it was held, and by mail, its outbox entry
    /// (`Some(None)` for one-click); `None` when it was no longer held.
    pub fn unsubscribe_cancel_entry(
        &mut self,
        record: i64,
    ) -> Result<Option<Option<i64>>, StoreError> {
        let entry: Option<Option<i64>> = self
            .db
            .query_row(
                "SELECT outbox FROM unsubscribes WHERE id = ?1 AND state = 'held'",
                [record],
                |r| r.get(0),
            )
            .optional()
            .map_err(StoreError::sqlite("reading an unsubscribing"))?;
        Ok(match entry {
            Some(entry) if self.unsubscribe_cancel(record)? => Some(entry),
            _ => None,
        })
    }

    /// By mail, its hold is over: `sending` while its outbox entry is not
    /// cancelled (the outbox sends it); whether it is.
    pub fn unsubscribe_sending_mail(&mut self, record: i64) -> Result<bool, StoreError> {
        let cancelled: bool = self
            .db
            .query_row(
                "SELECT EXISTS (SELECT 1 FROM unsubscribes u JOIN outbox o ON o.id = u.outbox
                                WHERE u.id = ?1 AND o.state = 'cancelled')",
                [record],
                |r| r.get(0),
            )
            .map_err(StoreError::sqlite("reading an unsubscribing's mail"))?;
        if cancelled {
            self.unsubscribe_move(record, "held", "cancelled", None)?;
            return Ok(false);
        }
        self.unsubscribe_move(record, "held", "sending", None)
    }

    /// Its hold is over: `sending`, with the URI read again from its
    /// message's fact; `None` when it is no longer held (taken back) or
    /// its message no longer offers one-click.
    pub fn unsubscribe_sending(&mut self, record: i64) -> Result<Option<String>, StoreError> {
        let err = StoreError::sqlite;
        let message: Option<i64> = self
            .db
            .query_row(
                "SELECT message FROM unsubscribes WHERE id = ?1 AND state = 'held'
                    AND way = 'one_click'",
                [record],
                |r| r.get(0),
            )
            .optional()
            .map_err(err("reading an unsubscribing"))?;
        let Some(message) = message else {
            return Ok(None);
        };
        let uri = match offered(&self.db, LocalId(message))? {
            Ok((Unsubscribe::OneClick { uri }, ..)) => uri,
            _ => {
                self.unsubscribe_move(record, "held", "cancelled", None)?;
                return Ok(None);
            }
        };
        Ok(self
            .unsubscribe_move(record, "held", "sending", None)?
            .then_some(uri))
    }

    /// What the sender answered, or that it did not: a record `sending`
    /// becomes `done`, `refused` or `failed`. Done, its source is
    /// remembered with the day.
    pub fn unsubscribe_settled(
        &mut self,
        record: i64,
        state: UnsubscribeState,
    ) -> Result<(), StoreError> {
        let (to, status) = match state {
            UnsubscribeState::Done => ("done", None),
            UnsubscribeState::Refused(status) => ("refused", Some(status)),
            UnsubscribeState::Failed => ("failed", None),
            UnsubscribeState::Held | UnsubscribeState::Sending | UnsubscribeState::Cancelled => {
                return Ok(());
            }
        };
        if !self.unsubscribe_move(record, "sending", to, status)? || to != "done" {
            return Ok(());
        }
        self.db
            .execute(
                "INSERT INTO unsubscribed (source, at, way)
                 SELECT coalesce(u.source, m.fold_source,
                                 (SELECT address FROM addresses WHERE message = u.message
                                  AND role = 'from' ORDER BY rowid LIMIT 1)),
                        ?2, u.way
                 FROM unsubscribes u LEFT JOIN messages m ON m.id = u.message
                 WHERE u.id = ?1
                 ON CONFLICT (source) DO UPDATE SET at = excluded.at, way = excluded.way",
                params![record, now()],
            )
            .map(|_| ())
            .map_err(StoreError::sqlite("remembering a source left"))
    }

    /// At start: a record held when the last run stopped is taken back
    /// (no one saw its toast end); one sending may have left: `failed`.
    pub fn unsubscribes_at_start(&mut self) -> Result<(), StoreError> {
        self.db
            .execute_batch(
                "UPDATE unsubscribes SET state = 'cancelled' WHERE state = 'held';
                 UPDATE unsubscribes SET state = 'failed' WHERE state = 'sending';",
            )
            .map_err(StoreError::sqlite("settling the unsubscribings left"))
    }

    fn unsubscribe_move(
        &mut self,
        record: i64,
        from: &str,
        to: &str,
        status: Option<u16>,
    ) -> Result<bool, StoreError> {
        let err = StoreError::sqlite;
        let tx = self
            .db
            .transaction()
            .map_err(err("starting to move an unsubscribing"))?;
        let message: Option<i64> = tx
            .query_row(
                "UPDATE unsubscribes SET state = ?3, status = ?4,
                    done_at = CASE WHEN ?3 IN ('held', 'sending') THEN NULL ELSE ?5 END
                 WHERE id = ?1 AND state = ?2 RETURNING message",
                params![record, from, to, status, now()],
                |r| r.get(0),
            )
            .optional()
            .map_err(err("moving an unsubscribing"))?;
        if let Some(message) = message {
            add_change(&tx, ChangeKind::Unsubscribe, Some(LocalId(message)), None)?;
        }
        tx.commit()
            .map_err(err("committing an unsubscribing's move"))?;
        Ok(message.is_some())
    }
}

impl Reader {
    /// A record's state, for the window's toast; `None` for no such record.
    pub fn unsubscribe_state(&self, record: i64) -> Result<Option<UnsubscribeState>, StoreError> {
        let row: Option<(String, Option<u16>)> = self
            .db
            .query_row(
                "SELECT state, status FROM unsubscribes WHERE id = ?1",
                [record],
                |r| Ok((r.get(0)?, r.get(1)?)),
            )
            .optional()
            .map_err(StoreError::sqlite("reading an unsubscribing"))?;
        Ok(row.map(|(state, status)| match state.as_str() {
            "held" => UnsubscribeState::Held,
            "sending" => UnsubscribeState::Sending,
            "done" => UnsubscribeState::Done,
            "refused" => UnsubscribeState::Refused(status.unwrap_or_default()),
            "cancelled" => UnsubscribeState::Cancelled,
            _ => UnsubscribeState::Failed,
        }))
    }

    /// When the user left `source`, and how many of its mails came since;
    /// `None` when they never did.
    pub fn unsubscribed(&self, source: &str) -> Result<Option<Unsubscribed>, StoreError> {
        left(&self.db, source)
    }

    /// What a message's head shows of unsubscribing (gmail-misses.md
    /// section 1.2): its way, and when its source was left.
    pub fn unsubscribe_shown(&self, message: LocalId) -> Result<UnsubscribeShown, StoreError> {
        shown(&self.db, message)
    }

    /// How `message` offers to unsubscribe, as the window shows it: its
    /// way, or why it is not offered.
    pub fn unsubscribe_offer(
        &self,
        message: LocalId,
    ) -> Result<Result<Unsubscribe, NotOffered>, StoreError> {
        Ok(offered(&self.db, message)?.map(|(way, ..)| way))
    }
}

/// When the user left `source`, and how many of its mails came since.
pub(crate) fn left(db: &Connection, source: &str) -> Result<Option<Unsubscribed>, StoreError> {
    db.prepare_cached(
        "SELECT u.at, (SELECT count(*) FROM messages m
                       WHERE m.fold_source = u.source AND m.internal_date > u.at)
         FROM unsubscribed u WHERE u.source = ?1",
    )
    .and_then(|mut s| {
        s.query_row([source], |r| {
            Ok(Unsubscribed {
                at: r.get(0)?,
                since: r.get::<_, i64>(1)?.max(0) as u64,
            })
        })
        .optional()
    })
    .map_err(StoreError::sqlite("reading a source left"))
}

/// What `message` shows of unsubscribing: its way, offered again once its
/// source's mail keeps coming after it was left (1.3).
pub(crate) fn shown(db: &Connection, message: LocalId) -> Result<UnsubscribeShown, StoreError> {
    let source: Option<String> = db
        .prepare_cached("SELECT fold_source FROM messages WHERE id = ?1")
        .and_then(|mut s| s.query_row([message.0], |r| r.get(0)).optional())
        .map_err(StoreError::sqlite("reading a mail's source"))?
        .flatten();
    let left = match &source {
        Some(source) => left(db, source)?,
        None => None,
    };
    let way = offered(db, message)?
        .ok()
        .map(|(way, ..)| way)
        .filter(|_| left.is_none_or(|l| l.since > 0));
    Ok(UnsubscribeShown { way, left })
}

/// A way offered, its fold's source and the title the toast names.
type Offered = (Unsubscribe, Option<String>, String);

/// `offered`'s row: the fact, headers only, in Spam, the fold's source and
/// title, the sender.
type OfferRow = (
    Option<String>,
    bool,
    bool,
    Option<String>,
    Option<String>,
    String,
);

/// The way `message` offers, its fold's source and the title the toast
/// names; or why none is offered here.
fn offered(db: &Connection, message: LocalId) -> Result<Result<Offered, NotOffered>, StoreError> {
    let row: Option<OfferRow> = db
        .query_row(
            "SELECT m.unsubscribe, m.content = 'headers',
                    EXISTS (SELECT 1 FROM locations sl JOIN mailboxes sb ON sb.id = sl.mailbox
                            WHERE sl.message = m.id AND sb.special_use = '\\Junk'),
                    m.fold_source, m.fold_title, m.sender
             FROM messages m WHERE m.id = ?1",
            [message.0],
            |r| {
                Ok((
                    r.get(0)?,
                    r.get(1)?,
                    r.get(2)?,
                    r.get(3)?,
                    r.get(4)?,
                    r.get(5)?,
                ))
            },
        )
        .optional()
        .map_err(StoreError::sqlite(
            "reading how a mail offers to unsubscribe",
        ))?;
    let Some((way, headers_only, spam, source, title, sender)) = row else {
        return Ok(Err(NotOffered::None));
    };
    let way = Unsubscribe::from_column(way.as_deref());
    Ok(if way.is_none() {
        Err(NotOffered::None)
    } else if headers_only {
        Err(NotOffered::HeadersOnly)
    } else if spam {
        Err(NotOffered::Spam)
    } else {
        Ok((way, source, title.unwrap_or(sender)))
    })
}
