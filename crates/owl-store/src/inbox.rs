//! What the tray's dot reads of an account (window-reading.md, section
//! 11): its unread conversations in the inbox, and those with an unread
//! important mail. The inbox and the read flag are Sprint 4's `in:inbox
//! is:unread`, as the user sees them (a gesture not sent yet counts), so
//! the dot and the window's inbox never disagree; an important one is an
//! unread inbox mail a person wrote to the user directly.

use owl_query::{Part, Place, Query, State, Term};
use rusqlite::{Connection, params_from_iter};

use crate::error::StoreError;
use crate::query::{Built, build, snapshot_now};

/// An account's inbox, unread, counted by conversation.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
pub struct InboxUnread {
    /// Conversations with an unread message in the inbox.
    pub unread: u64,
    /// Of those, the ones whose unread inbox message is important: in
    /// Sprint 5, a person wrote to the user directly (section 5).
    pub important: u64,
}

/// Which messages are important, on `m`, a `messages` row: in Sprint 5,
/// a person wrote to the user directly (owl-facts, migration 0006).
const IMPORTANT: &str = "m.direct = 1";

pub(crate) fn inbox_unread(db: &Connection) -> Result<InboxUnread, StoreError> {
    let part = |term| Part {
        span: 0..0,
        negated: false,
        operator: None,
        value: String::new(),
        term,
    };
    let query = Query {
        parts: vec![part(Term::In(Place::Inbox)), part(Term::Is(State::Unread))],
    };
    let Built { ctes, bind } = build(db, &query, None, snapshot_now(db)?)?;
    let sql = format!(
        "WITH {} SELECT count(DISTINCT x.c),
                        count(DISTINCT CASE WHEN {IMPORTANT} THEN x.c END)
         FROM matched x JOIN messages m ON m.id = x.id",
        ctes.join(", ")
    );
    db.query_row(&sql, params_from_iter(&bind), |r| {
        Ok(InboxUnread {
            unread: r.get::<_, i64>(0)? as u64,
            important: r.get::<_, i64>(1)? as u64,
        })
    })
    .map_err(StoreError::sqlite("counting the inbox's unread mail"))
}
