//! The change feed: one row a thing that happened to a message, in
//! order, which readers and subscribers follow by its `seq`.

use owl_types::LocalId;
use rusqlite::{Connection, Transaction, params};

use super::{RecordId, bad_row};
use crate::error::StoreError;

/// One entry of the change feed.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct Change {
    pub seq: i64,
    pub what: ChangeKind,
    pub message: Option<LocalId>,
    pub record: Option<RecordId>,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum ChangeKind {
    /// A message stored.
    Message,
    /// An attachment's text found, or why there is none.
    Attachment,
    /// A message's file found missing or altered.
    Damaged,
    /// A message put in a conversation, or its conversation merged into
    /// another.
    Thread,
    /// A message's places on the server changed: it left a mailbox, or
    /// the server altogether (kept here, marked; SYNC-01).
    Place,
    /// A record shown on its messages.
    Gesture,
    /// A waiting record cancelled: its messages are back as they were.
    Cancelled,
    /// The server answered a record.
    Settled,
    /// A message found set apart after it was stored (an attachment's
    /// text, a text checked again on its way to an agent), or its
    /// conversation set apart by hand, or no longer.
    Apart,
    /// Messages' facts worked out again by their rescan, naming no
    /// message: readers reload what they show.
    Facts,
    /// A message the user trashed and the server purged, erased here
    /// (triage.md, section 12, "Safety", case 2): readers drop it.
    Erased,
}

impl ChangeKind {
    const ALL: [ChangeKind; 11] = [
        ChangeKind::Message,
        ChangeKind::Attachment,
        ChangeKind::Damaged,
        ChangeKind::Thread,
        ChangeKind::Place,
        ChangeKind::Gesture,
        ChangeKind::Cancelled,
        ChangeKind::Settled,
        ChangeKind::Apart,
        ChangeKind::Facts,
        ChangeKind::Erased,
    ];

    pub fn as_str(self) -> &'static str {
        match self {
            ChangeKind::Message => "message",
            ChangeKind::Attachment => "attachment",
            ChangeKind::Damaged => "damaged",
            ChangeKind::Thread => "thread",
            ChangeKind::Place => "place",
            ChangeKind::Gesture => "gesture",
            ChangeKind::Cancelled => "cancelled",
            ChangeKind::Settled => "settled",
            ChangeKind::Apart => "apart",
            ChangeKind::Facts => "facts",
            ChangeKind::Erased => "erased",
        }
    }
}

pub(crate) fn add_change(
    tx: &Transaction<'_>,
    what: ChangeKind,
    message: Option<LocalId>,
    record: Option<RecordId>,
) -> Result<(), StoreError> {
    tx.execute(
        "INSERT INTO changes (what, message, journal) VALUES (?1, ?2, ?3)",
        params![what.as_str(), message.map(|m| m.0), record.map(|r| r.0)],
    )
    .map(|_| ())
    .map_err(StoreError::sqlite("recording a change"))
}

pub(crate) fn last_seq(db: &Connection) -> Result<i64, StoreError> {
    db.query_row("SELECT coalesce(max(seq), 0) FROM changes", [], |r| {
        r.get(0)
    })
    .map_err(StoreError::sqlite("reading the change feed"))
}

pub(crate) fn changes_since(
    db: &Connection,
    after: i64,
    limit: u32,
) -> Result<Vec<Change>, StoreError> {
    let mut statement = db
        .prepare_cached(
            "SELECT seq, what, message, journal FROM changes WHERE seq > ?1 ORDER BY seq LIMIT ?2",
        )
        .map_err(StoreError::sqlite("reading the change feed"))?;
    let rows: Vec<(i64, String, Option<i64>, Option<i64>)> = statement
        .query_map(params![after, limit], |r| {
            Ok((r.get(0)?, r.get(1)?, r.get(2)?, r.get(3)?))
        })
        .and_then(|rows| rows.collect())
        .map_err(StoreError::sqlite("reading the change feed"))?;
    rows.into_iter()
        .map(|(seq, what, message, record)| {
            let what = ChangeKind::ALL
                .into_iter()
                .find(|k| k.as_str() == what)
                .ok_or_else(|| bad_row("reading the change feed")(what))?;
            Ok(Change {
                seq,
                what,
                message: message.map(LocalId),
                record: record.map(RecordId),
            })
        })
        .collect()
}
