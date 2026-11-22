//! The rescans' walk: every message, newest first, a bounded page at a
//! time, keeping those whose verdict or facts were given under another
//! version than the program's. Two passes walk this way: set apart's
//! (search-mcp.md, section 7) and the facts' (window-reading.md, section
//! 14). Nothing but where a walk is crosses two steps, so a kill costs the
//! walk down to where it was, each message's version saying what is done.

use owl_types::LocalId;
use rusqlite::{Connection, params};

use crate::error::StoreError;

/// Where a rescan is, newest first: the last message it looked at.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct RescanAt {
    pub internal_date: i64,
    pub id: LocalId,
}

/// A message to check again.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct ToRecheck {
    pub id: LocalId,
    pub internal_date: i64,
    /// Only its headers are here: its subject is what there is to check.
    pub headers_only: bool,
    pub subject: String,
}

/// One step of a rescan.
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct RescanPage {
    pub to_check: Vec<ToRecheck>,
    /// Where the next step starts; `None` once the oldest was looked at.
    pub next: Option<RescanAt>,
}

/// The version column a pass holds messages to.
#[derive(Debug, Clone, Copy)]
pub(crate) enum Pass {
    Apart,
    Facts,
}

/// Of the `scan` messages after `after`, newest first, at most `limit`
/// whose `pass` version is not `current` (0, never given, is never
/// current). Bounded either way, so the writer never holds long.
pub(crate) fn walk(
    db: &Connection,
    pass: Pass,
    current: u32,
    after: Option<RescanAt>,
    scan: u32,
    limit: usize,
) -> Result<RescanPage, StoreError> {
    let doing = match pass {
        Pass::Apart => "finding messages to check again",
        Pass::Facts => "finding messages whose facts are due",
    };
    let sql = match pass {
        Pass::Apart => {
            "SELECT id, internal_date, apart_version, content = 'headers', subject
             FROM messages WHERE (internal_date, id) < (?1, ?2)
             ORDER BY internal_date DESC, id DESC LIMIT ?3"
        }
        Pass::Facts => {
            "SELECT id, internal_date, facts_version, content = 'headers', subject
             FROM messages WHERE (internal_date, id) < (?1, ?2)
             ORDER BY internal_date DESC, id DESC LIMIT ?3"
        }
    };
    let (date, id) = after.map_or((i64::MAX, i64::MAX), |a| (a.internal_date, a.id.0));
    let mut statement = db.prepare_cached(sql).map_err(StoreError::sqlite(doing))?;
    let rows: Vec<(i64, i64, u32, bool, String)> = statement
        .query_map(params![date, id, scan], |r| {
            Ok((r.get(0)?, r.get(1)?, r.get(2)?, r.get(3)?, r.get(4)?))
        })
        .and_then(|rows| rows.collect())
        .map_err(StoreError::sqlite(doing))?;
    let mut page = RescanPage::default();
    let mut last = None;
    for (id, internal_date, given, headers_only, subject) in rows.iter().cloned() {
        last = Some(RescanAt {
            internal_date,
            id: LocalId(id),
        });
        if given == current && current != 0 {
            continue;
        }
        page.to_check.push(ToRecheck {
            id: LocalId(id),
            internal_date,
            headers_only,
            subject,
        });
        if page.to_check.len() == limit {
            break;
        }
    }
    let ended = rows.len() < scan as usize && page.to_check.len() < limit;
    page.next = if ended { None } else { last };
    Ok(page)
}
