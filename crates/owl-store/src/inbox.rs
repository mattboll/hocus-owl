//! What the sidebar and the tray's dot read of an account's inbox
//! (window-reading.md, section 11, as daily-use.md section 7 amends it):
//! its unread conversations, its new ones (mail that came since the user
//! last looked, still unread there), and those among them whose row shows
//! the red dot (triage.md, section 9: a mail written to the user directly,
//! or marked, never a suspect one; by conversation, so a new reply in a
//! marked conversation counts red as its row is). The inbox and the read
//! flag are Sprint 4's `in:inbox is:unread`, as the user sees them (a
//! gesture not sent yet counts), so the dot and the window's inbox never
//! disagree.

use owl_query::{Part, Place, Query, State, Term};
use rusqlite::{Connection, params_from_iter};

use crate::error::StoreError;
use crate::important::Mark;
use crate::query::{Built, build, snapshot_now};
use crate::store::Store;

/// An account's inbox, unread, counted by conversation: the sidebar's
/// count.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
pub struct InboxUnread {
    /// Conversations with an unread message in the inbox.
    pub unread: u64,
    /// Of those, the ones whose row shows the red dot.
    pub important: u64,
}

/// What came to an account's inbox since the user last looked
/// (daily-use.md, section 7.1), counted by conversation as the window's
/// rows are.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
pub struct InboxNew {
    /// Conversations with new mail.
    pub new: u64,
    /// Of those, the ones whose row shows the red dot.
    pub important: u64,
}

/// Sprint 4's `in:inbox is:unread`.
fn inbox_unread_query() -> Query {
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

/// The conversations with unread mail in the inbox at `snapshot`, as the
/// user sees them: a fold's head is lit when one of them is its
/// (opening.md, section 6.4.2).
pub(crate) fn inbox_unread_conversations(
    db: &Connection,
    snapshot: i64,
) -> Result<std::collections::HashSet<i64>, StoreError> {
    let Built { ctes, bind } = build(db, &inbox_unread_query(), None, snapshot)?;
    let sql = format!("WITH {} SELECT DISTINCT c FROM matched", ctes.join(", "));
    db.prepare(&sql)
        .and_then(|mut s| {
            s.query_map(params_from_iter(&bind), |r| r.get(0))?
                .collect()
        })
        .map_err(StoreError::sqlite(
            "listing the inbox's unread conversations",
        ))
}

pub(crate) fn inbox_unread(db: &Connection) -> Result<InboxUnread, StoreError> {
    let Built { ctes, bind } = build(db, &inbox_unread_query(), None, snapshot_now(db)?)?;
    let important = Mark::read(db)?.conversation("u.c");
    let sql = format!(
        "WITH {}, unread (c) AS (SELECT DISTINCT c FROM matched)
         SELECT count(*), coalesce(sum({important}), 0) FROM unread u",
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

impl Store {
    /// The user looked at `at` (milliseconds since the epoch, UTC): mail
    /// that came before is no longer new (daily-use.md, section 7.2). An
    /// older look than the one kept changes nothing.
    pub fn set_looked_at(&mut self, at: i64) -> Result<(), StoreError> {
        self.db
            .execute(
                "UPDATE meta SET looked_at = max(coalesce(looked_at, ?1), ?1) WHERE id = 1",
                [at],
            )
            .map(drop)
            .map_err(StoreError::sqlite("keeping when the user looked"))
    }

    /// When the user last looked, as this store keeps it.
    pub fn looked_at(&self) -> Result<Option<i64>, StoreError> {
        looked_at(&self.db)
    }
}

/// When the user last looked, as this store keeps it (milliseconds since
/// the epoch, UTC); `None` before he ever did.
pub(crate) fn looked_at(db: &Connection) -> Result<Option<i64>, StoreError> {
    db.query_row("SELECT looked_at FROM meta WHERE id = 1", [], |r| r.get(0))
        .map_err(StoreError::sqlite("reading when the user last looked"))
}

/// The inbox's new mail: in the inbox since after `since` (milliseconds
/// since the epoch; `None`: any mail that came new) and still unread
/// there. Read or archived elsewhere, or by a gesture not sent yet, it no
/// longer counts.
pub(crate) fn inbox_new(db: &Connection, since: Option<i64>) -> Result<InboxNew, StoreError> {
    let since = since.unwrap_or(i64::MIN);
    // Mail that never came new has none: the index holds the few that did,
    // and the inbox is read only when one is newer than the look.
    let any: bool = db
        .query_row(
            "SELECT EXISTS (SELECT 1 FROM messages WHERE arrived_at > ?1)",
            [since],
            |r| r.get(0),
        )
        .map_err(StoreError::sqlite("looking for new mail"))?;
    if !any {
        return Ok(InboxNew::default());
    }
    let Built { ctes, mut bind } = build(db, &inbox_unread_query(), None, snapshot_now(db)?)?;
    // Bound after the query's own, by its number.
    bind.push(rusqlite::types::Value::from(since));
    let at = bind.len();
    let important = Mark::read(db)?.conversation("u.c");
    let sql = format!(
        "WITH {}, new (c) AS (
             SELECT DISTINCT x.c FROM matched x JOIN messages m ON m.id = x.id
             WHERE m.arrived_at > ?{at})
         SELECT count(*), coalesce(sum({important}), 0) FROM new u",
        ctes.join(", ")
    );
    db.query_row(&sql, params_from_iter(&bind), |r| {
        Ok(InboxNew {
            new: r.get::<_, i64>(0)? as u64,
            important: r.get::<_, i64>(1)? as u64,
        })
    })
    .map_err(StoreError::sqlite("counting the inbox's new mail"))
}
