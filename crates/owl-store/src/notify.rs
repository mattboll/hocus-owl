//! Which mail notifies (daily-use.md, section 1.1), as the store sees it:
//! a conversation unread in the inbox and important (triage.md, section
//! 9's rule, the one the rows and the tray read) that holds new mail, new
//! to the user (stored by keeping up, under a day old) and not done with
//! yet; or one Plus tard brought back since it last notified. Each new
//! message is done with once (`notified_at`), in the transaction that
//! hands its conversation out: a restart, the phone flipping a flag or a
//! conversation leaving and coming back never tell it again.
//!
//! What the background process makes of them (the account's mode, a window
//! in front, the desktop's server) is its own; the store only hands out
//! owned values.

use std::collections::{BTreeMap, HashSet};

use owl_query::{Part, Place, Query, State, Term};
use owl_types::{ConversationId, LocalId};
use rusqlite::{Connection, params, params_from_iter};

use crate::error::StoreError;
use crate::important::Mark;
use crate::journal::back_by_key;
use crate::query::{Built, build, snapshot_now};
use crate::store::Store;

/// Mail older than this never notifies (rule 2: a week away does not bring
/// a week of notifications); new mail past it is done with.
pub const NOTIFY_WITHIN: i64 = 24 * 3600;

/// A conversation to tell the user of.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct ToTell {
    pub conversation: ConversationId,
    /// Its messages as they are now, oldest first: what a notification's
    /// buttons act on, never "the conversation" later.
    pub messages: Vec<LocalId>,
    /// Who wrote its newest new mail: the name the mail gives, else the
    /// address's domain. Never an address.
    pub sender: String,
    /// That mail's subject.
    pub subject: String,
    /// Its subject is not to be shown: the conversation is set apart, or
    /// the new mail's verdict is not known yet.
    pub apart: bool,
    /// That mail's date, seconds since the epoch, UTC.
    pub date: i64,
    /// Brought back by Plus tard, not new mail.
    pub returned: bool,
}

/// What one look hands out.
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct Telling {
    /// To tell, newest first: their new mail is done with.
    pub tell: Vec<ToTell>,
    /// Conversations whose newest new mail has no verdict yet (its body
    /// not here), by that mail: left for a later look, and every other
    /// with them, so mail that came together is told together.
    pub waiting: Vec<LocalId>,
    /// Of the conversations asked about, those that no longer need the
    /// user: read, out of the inbox, no longer important.
    pub done: Vec<ConversationId>,
}

/// One message of a conversation to tell, as the look reads it.
struct Row {
    id: LocalId,
    date: i64,
    subject: String,
    /// Not checked yet: no body, or checked under older rules.
    unchecked: bool,
    apart: bool,
}

impl Store {
    /// The conversations to tell the user of at `now` (seconds since the
    /// epoch, UTC), their new mail done with in the same transaction; and,
    /// of `open` (those told and still shown), the ones done. A
    /// conversation whose newest new mail has no verdict yet waits, unless
    /// that mail is in `waited` (waited long enough: told without its
    /// subject). New mail past [`NOTIFY_WITHIN`] is done with.
    pub fn take_to_tell(
        &mut self,
        now: i64,
        waited: &HashSet<LocalId>,
        open: &[ConversationId],
    ) -> Result<Telling, StoreError> {
        let err = StoreError::sqlite;
        let since = now - NOTIFY_WITHIN;
        let tx = self
            .db
            .transaction()
            .map_err(err("starting a look for notifications"))?;
        let rules: u32 = tx
            .query_row("SELECT apart_version FROM meta WHERE id = 1", [], |r| {
                r.get(0)
            })
            .map_err(err("reading the rules' version"))?;
        let Unread { important, fresh } = unread_important(&tx, since)?;
        // New mail by conversation, unread in the inbox.
        let mut by_conversation: BTreeMap<i64, Vec<LocalId>> = BTreeMap::new();
        for (c, id) in fresh {
            if important.contains(&c) {
                by_conversation.entry(c).or_default().push(id);
            }
        }
        let mut returned: Vec<i64> = Vec::new();
        for (c, marks) in back_by_key(&tx)? {
            let back = match marks.back_at {
                Some(at) if at >= since && marks.back_planned.is_some() => at,
                _ => continue,
            };
            if marks.back_elsewhere || !important.contains(&c) || by_conversation.contains_key(&c) {
                continue;
            }
            let told: Option<i64> = tx
                .query_row(
                    "SELECT max(notified_at) FROM messages WHERE coalesce(thread, -id) = ?1",
                    params![c],
                    |r| r.get(0),
                )
                .map_err(err("reading when a conversation last notified"))?;
            if told.is_none_or(|t| t < back) {
                returned.push(c);
            }
        }
        let mut telling = Telling::default();
        let mut done_with: Vec<LocalId> = Vec::new();
        let candidates = by_conversation
            .into_iter()
            .map(|(c, new)| (c, Some(new)))
            .chain(returned.into_iter().map(|c| (c, None)));
        for (c, new) in candidates {
            let rows = rows_of(&tx, c, rules)?;
            // The mail it tells of: the newest new one; for a return, its
            // newest unread in the inbox.
            let telling_of = match &new {
                Some(new) => rows.iter().rev().find(|r| new.contains(&r.id)),
                None => {
                    let unread = unread_in_inbox(&tx, c)?;
                    rows.iter().rev().find(|r| unread.contains(&r.id))
                }
            };
            let Some(newest) = telling_of else { continue };
            if newest.unchecked && !waited.contains(&newest.id) {
                telling.waiting.push(newest.id);
                continue;
            }
            let apart = newest.unchecked || rows.iter().any(|r| r.apart);
            telling.tell.push(ToTell {
                conversation: ConversationId::from_key(c),
                messages: rows.iter().map(|r| r.id).collect(),
                sender: sender_of(&tx, newest.id)?,
                subject: newest.subject.clone(),
                apart,
                date: newest.date,
                returned: new.is_none(),
            });
            match new {
                Some(new) => done_with.extend(new),
                // A return is told once: the conversation is done with
                // after it, its return then older than its notification.
                None => done_with.extend(rows.iter().map(|r| r.id)),
            }
        }
        // Mail that came together is told together (many at once, one
        // notification): while some of it waits for its body, the rest
        // waits with it.
        if !telling.waiting.is_empty() {
            telling.tell.clear();
            done_with.clear();
        }
        for id in &done_with {
            tx.execute(
                "UPDATE messages SET notified_at = ?2 WHERE id = ?1",
                params![id.0, now],
            )
            .map_err(err("keeping a message's notification"))?;
        }
        tx.execute(
            "UPDATE messages SET notified_at = ?1
             WHERE notified_at IS NULL AND internal_date < ?2",
            params![now, since],
        )
        .map_err(err("ending the notifications of older mail"))?;
        telling.done = open
            .iter()
            .filter(|c| !important.contains(&c.key()))
            .copied()
            .collect();
        tx.commit()
            .map_err(err("committing a look for notifications"))?;
        telling
            .tell
            .sort_by_key(|t| std::cmp::Reverse((t.date, t.messages.last().copied())));
        Ok(telling)
    }
}

/// The inbox's unread mail, as a look reads it.
struct Unread {
    /// The conversations unread in the inbox that are important, as the
    /// rows and the tray see them (gestures not sent yet included).
    important: HashSet<i64>,
    /// The unread inbox mail not done with, by conversation.
    fresh: Vec<(i64, LocalId)>,
}

/// The inbox's unread mail, its new mail since `since`.
fn unread_important(db: &Connection, since: i64) -> Result<Unread, StoreError> {
    let Built { ctes, bind } = build(db, &inbox_unread(), None, snapshot_now(db)?)?;
    let mark = Mark::read(db)?.conversation("u.c");
    let sql = format!(
        "WITH {}, unread (c) AS (SELECT DISTINCT c FROM matched)
         SELECT u.c FROM unread u WHERE {mark}",
        ctes.join(", ")
    );
    let mut statement = db
        .prepare(&sql)
        .map_err(StoreError::sqlite("reading the important unread mail"))?;
    let important: HashSet<i64> = statement
        .query_map(params_from_iter(&bind), |r| r.get(0))
        .and_then(|rows| rows.collect())
        .map_err(StoreError::sqlite("reading the important unread mail"))?;
    let sql = format!(
        "WITH {} SELECT x.c, x.id FROM matched x JOIN messages m ON m.id = x.id
         WHERE m.notified_at IS NULL AND m.internal_date >= {since}
         ORDER BY x.c, m.internal_date, m.id",
        ctes.join(", ")
    );
    let mut statement = db
        .prepare(&sql)
        .map_err(StoreError::sqlite("reading the new mail"))?;
    let fresh = statement
        .query_map(params_from_iter(&bind), |r| {
            Ok((r.get(0)?, LocalId(r.get(1)?)))
        })
        .and_then(|rows| rows.collect())
        .map_err(StoreError::sqlite("reading the new mail"))?;
    Ok(Unread { important, fresh })
}

/// Sprint 4's `in:inbox is:unread`.
fn inbox_unread() -> Query {
    let part = |term| Part {
        span: 0..0,
        negated: false,
        operator: None,
        value: String::new(),
        term,
    };
    Query::all(vec![
        part(Term::In(Place::Inbox)),
        part(Term::Is(State::Unread)),
    ])
}

/// The conversation's messages unread in the inbox.
fn unread_in_inbox(db: &Connection, c: i64) -> Result<HashSet<LocalId>, StoreError> {
    let Built { ctes, bind } = build(db, &inbox_unread(), None, snapshot_now(db)?)?;
    let sql = format!(
        "WITH {} SELECT id FROM matched WHERE c = {c}",
        ctes.join(", ")
    );
    let mut statement = db
        .prepare(&sql)
        .map_err(StoreError::sqlite("reading a conversation's unread mail"))?;
    statement
        .query_map(params_from_iter(&bind), |r| Ok(LocalId(r.get(0)?)))
        .and_then(|rows| rows.collect())
        .map_err(StoreError::sqlite("reading a conversation's unread mail"))
}

/// The conversation's messages, drafts left out, oldest first.
fn rows_of(db: &Connection, c: i64, rules: u32) -> Result<Vec<Row>, StoreError> {
    let mut statement = db
        .prepare_cached(
            "SELECT id, internal_date, subject, content = 'headers', apart_version,
                    conversation_apart <> 0 OR apart <> 0
             FROM messages WHERE coalesce(thread, -id) = ?1 AND draft = 0
             ORDER BY internal_date, id",
        )
        .map_err(StoreError::sqlite("reading a conversation to tell"))?;
    statement
        .query_map(params![c], |r| {
            let headers: bool = r.get(3)?;
            let version: u32 = r.get(4)?;
            Ok(Row {
                id: LocalId(r.get(0)?),
                date: r.get(1)?,
                subject: r.get(2)?,
                unchecked: headers || version == 0 || version != rules,
                apart: r.get(5)?,
            })
        })
        .and_then(|rows| rows.collect())
        .map_err(StoreError::sqlite("reading a conversation to tell"))
}

/// Who wrote `message`: the name its From gives, else the address's
/// domain; never the address.
fn sender_of(db: &Connection, message: LocalId) -> Result<String, StoreError> {
    let from: Option<(Option<String>, String)> = db
        .prepare_cached(
            "SELECT name, address FROM addresses WHERE message = ?1 AND role = 'from'
             ORDER BY rowid LIMIT 1",
        )
        .and_then(|mut s| {
            let mut rows = s.query(params![message.0])?;
            match rows.next()? {
                Some(r) => Ok(Some((r.get(0)?, r.get(1)?))),
                None => Ok(None),
            }
        })
        .map_err(StoreError::sqlite("reading who wrote a mail"))?;
    Ok(match from {
        Some((Some(name), _)) if !name.trim().is_empty() => name.trim().to_owned(),
        Some((_, address)) => address
            .rsplit_once('@')
            .map_or(String::new(), |(_, domain)| domain.to_owned()),
        None => String::new(),
    })
}
