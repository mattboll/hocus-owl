//! What is set apart for agents in an account, for the user's own review
//! before opening it (search-mcp.md, section 9: `hocus-owl dev set-apart
//! --list`): counts by reason, then each conversation's sender, date and
//! subject, newest first. An agent never reads it.

use owl_types::LocalId;
use rusqlite::{Connection, params_from_iter};

use crate::apart::{BY_HAND, UNCHECKED};
use crate::error::StoreError;
use crate::query::{APART_UNSURE, Bind, ConversationId, counted, senders_sets};
use crate::reading::{Person, from_of};

/// owl-apart's bits in a conversation's state.
const SECRET: u8 = 1;
const CONFIDENTIAL: u8 = 2;

/// Why a conversation is set apart.
#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord, Hash)]
pub enum ApartReason {
    Secret,
    Confidential,
    /// Its sender is in the account's `set-apart-senders`.
    Sender,
    ByHand,
    /// What could not be checked: encrypted, damaged.
    Unsure,
    /// Not checked yet under today's rules: the rescan will.
    Unchecked,
}

impl ApartReason {
    /// The reasons of a conversation's state, in this order.
    fn of(state: u8, by_sender: bool) -> Vec<ApartReason> {
        [
            (state & SECRET != 0, ApartReason::Secret),
            (state & CONFIDENTIAL != 0, ApartReason::Confidential),
            (by_sender, ApartReason::Sender),
            (state & BY_HAND != 0, ApartReason::ByHand),
            (state & APART_UNSURE != 0, ApartReason::Unsure),
            (state & UNCHECKED != 0, ApartReason::Unchecked),
        ]
        .into_iter()
        .filter_map(|(is, reason)| is.then_some(reason))
        .collect()
    }
}

/// Conversations set apart, by reason: one may count under several.
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq)]
pub struct ApartCounts {
    pub conversations: u64,
    pub secret: u64,
    pub confidential: u64,
    pub sender: u64,
    pub by_hand: u64,
    pub unsure: u64,
    pub unchecked: u64,
}

/// A conversation set apart, by its newest message.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct ApartListed {
    pub conversation: ConversationId,
    pub reasons: Vec<ApartReason>,
    /// The newest message's INTERNALDATE, seconds since the epoch.
    pub date: i64,
    pub from: Option<Person>,
    pub subject: String,
    pub messages: u64,
}

/// Where the next page starts: the last conversation listed.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct ApartCursor {
    date: i64,
    key: i64,
}

impl std::fmt::Display for ApartCursor {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        write!(f, "{}:{}", self.date, self.key)
    }
}

impl ApartCursor {
    pub fn parse(text: &str) -> Option<ApartCursor> {
        let (date, key) = text.split_once(':')?;
        Some(ApartCursor {
            date: date.parse().ok()?,
            key: key.parse().ok()?,
        })
    }
}

/// A page of the list, with the counts of all of it.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct ApartList {
    pub counts: ApartCounts,
    pub listed: Vec<ApartListed>,
    pub next: Option<ApartCursor>,
}

/// The conversations set apart under the account's toggles (`mask`, as
/// `messages.apart`'s bits) and senders, as an agent would find them: their
/// state (`r`, masked) and whether a named sender sets them apart (`s`).
fn listed_cte(mask: u8, senders: &[String], bind: &mut Bind) -> String {
    let counted = counted(mask);
    let sets = senders_sets(senders, bind);
    let by_senders = if sets.is_empty() {
        "SELECT NULL WHERE 0".to_owned()
    } else {
        sets.join(" UNION ")
    };
    format!(
        "state(c, r) AS (
            SELECT conversation, reasons & {counted} FROM apart_conversations
            WHERE (reasons & {counted}) <> 0),
         by_senders(c) AS ({by_senders}),
         listed(c, r, s) AS (
            SELECT c, r, c IN by_senders FROM state
            UNION ALL
            SELECT DISTINCT c, 0, 1 FROM by_senders WHERE c NOT IN (SELECT c FROM state))"
    )
}

pub(crate) fn list(
    db: &Connection,
    mask: u8,
    senders: &[String],
    limit: u32,
    cursor: Option<ApartCursor>,
) -> Result<ApartList, StoreError> {
    let err = StoreError::sqlite;
    let mut bind = Bind::default();
    let listed = listed_cte(mask, senders, &mut bind);
    let counts = db
        .prepare(&format!(
            "WITH {listed} SELECT count(*),
                 coalesce(sum((r & {SECRET}) <> 0), 0),
                 coalesce(sum((r & {CONFIDENTIAL}) <> 0), 0),
                 coalesce(sum(s), 0),
                 coalesce(sum((r & {BY_HAND}) <> 0), 0),
                 coalesce(sum((r & {APART_UNSURE}) <> 0), 0),
                 coalesce(sum((r & {UNCHECKED}) <> 0), 0)
             FROM listed"
        ))
        .and_then(|mut s| {
            s.query_row(params_from_iter(&bind.0), |r| {
                // Counts: never negative.
                let n = |i| r.get::<_, i64>(i).map(|n| n as u64);
                Ok(ApartCounts {
                    conversations: n(0)?,
                    secret: n(1)?,
                    confidential: n(2)?,
                    sender: n(3)?,
                    by_hand: n(4)?,
                    unsure: n(5)?,
                    unchecked: n(6)?,
                })
            })
        })
        .map_err(err("counting what is set apart"))?;
    let (date, key) = cursor.map_or((i64::MAX, i64::MAX), |c| (c.date, c.key));
    let date = bind.add(date);
    let key = bind.add(key);
    // One more than the page: whether a next page exists.
    let limit_at = bind.add(i64::from(limit) + 1);
    let sql = format!(
        "WITH {listed},
         newest(c, r, s, m) AS (
            SELECT c, r, s, CASE WHEN c > 0 THEN (
                SELECT id FROM messages WHERE thread = listed.c
                ORDER BY internal_date DESC, id DESC LIMIT 1) ELSE -c END
            FROM listed)
         SELECT n.c, n.r, n.s, n.m, x.internal_date, x.subject,
                CASE WHEN n.c > 0 THEN (SELECT count(*) FROM messages WHERE thread = n.c)
                     ELSE 1 END
         FROM newest n JOIN messages x ON x.id = n.m
         WHERE (x.internal_date, n.c) < ({date}, {key})
         ORDER BY x.internal_date DESC, n.c DESC LIMIT {limit_at}"
    );
    type Row = (i64, u8, bool, i64, i64, String, i64);
    let mut rows: Vec<Row> = db
        .prepare(&sql)
        .and_then(|mut s| {
            s.query_map(params_from_iter(&bind.0), |r| {
                Ok((
                    r.get(0)?,
                    r.get(1)?,
                    r.get(2)?,
                    r.get(3)?,
                    r.get(4)?,
                    r.get(5)?,
                    r.get(6)?,
                ))
            })?
            .collect()
        })
        .map_err(err("listing what is set apart"))?;
    let next = if rows.len() > limit as usize {
        rows.truncate(limit as usize);
        rows.last().map(|r| ApartCursor {
            date: r.4,
            key: r.0,
        })
    } else {
        None
    };
    let mut listed = Vec::with_capacity(rows.len());
    for (key, state, by_sender, newest, date, subject, messages) in rows {
        listed.push(ApartListed {
            conversation: ConversationId::from_key(key),
            reasons: ApartReason::of(state, by_sender),
            date,
            from: from_of(db, LocalId(newest))?,
            subject,
            messages: messages as u64,
        });
    }
    Ok(ApartList {
        counts,
        listed,
        next,
    })
}
