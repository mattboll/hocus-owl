//! The change feed: one row a thing that happened to a message, in
//! order, which readers and subscribers follow by its `seq`.

use owl_types::{DraftId, LocalId, OutboxId};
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
    pub draft: Option<DraftId>,
    pub outbox: Option<OutboxId>,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum ChangeKind {
    /// A message stored, its flags or labels changed, or it is on the
    /// server again.
    Message,
    /// A message stored by its headers made whole: its body and its index
    /// entries (smoothness.md, section 1.3's `content`).
    Whole,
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
    /// A draft saved, attached to, discarded, brought back, or one of its
    /// records shown (writing.md, section 12's `draft` event).
    Draft,
    /// An outbox entry written or moved (section 12's `outbox` event).
    Outbox,
    /// An unsubscribing held, sent, settled or taken back
    /// (gmail-misses.md section 1.3).
    Unsubscribe,
}

impl ChangeKind {
    const ALL: [ChangeKind; 15] = [
        ChangeKind::Message,
        ChangeKind::Whole,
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
        ChangeKind::Draft,
        ChangeKind::Outbox,
        ChangeKind::Unsubscribe,
    ];

    pub fn as_str(self) -> &'static str {
        match self {
            ChangeKind::Message => "message",
            ChangeKind::Whole => "whole",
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
            ChangeKind::Draft => "draft",
            ChangeKind::Outbox => "outbox",
            ChangeKind::Unsubscribe => "unsubscribe",
        }
    }

    /// What a reader showing lists, counts and conversations may have to
    /// read again for it (smoothness.md, section 1.3).
    pub fn moved(self) -> Moved {
        match self {
            ChangeKind::Whole | ChangeKind::Attachment => Moved::CONTENT,
            // Stored, gone, back, or labels changed: either.
            ChangeKind::Message => Moved::ROWS.and(Moved::FLAGS),
            ChangeKind::Damaged | ChangeKind::Thread | ChangeKind::Place => Moved::ROWS,
            ChangeKind::Erased
            | ChangeKind::Draft
            | ChangeKind::Outbox
            | ChangeKind::Unsubscribe => Moved::ROWS.prompt(),
            // A gesture archives as well as it marks read.
            ChangeKind::Gesture | ChangeKind::Cancelled | ChangeKind::Settled => {
                Moved::ROWS.and(Moved::FLAGS).prompt()
            }
            // Set apart by hand, mostly.
            ChangeKind::Apart => Moved::FLAGS.prompt(),
            ChangeKind::Facts => Moved::ROWS.and(Moved::FLAGS),
        }
    }
}

/// What changes moved, as readers follow them: `rows` (a message added,
/// removed, or moved between lists), `flags` (read, important, labels,
/// set apart), `content` (bodies, attachments' texts, index entries).
/// `prompt`: among them, something a person waits to see (a new mail, a
/// gesture's result, an undo, a draft, the outbox), which never waits for
/// the pace a copy sets.
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq)]
pub struct Moved {
    pub rows: bool,
    pub flags: bool,
    pub content: bool,
    pub prompt: bool,
}

impl Moved {
    pub const ROWS: Moved = Moved {
        rows: true,
        flags: false,
        content: false,
        prompt: false,
    };
    pub const FLAGS: Moved = Moved {
        rows: false,
        flags: true,
        content: false,
        prompt: false,
    };
    pub const CONTENT: Moved = Moved {
        rows: false,
        flags: false,
        content: true,
        prompt: false,
    };
    pub const ALL: Moved = Moved {
        rows: true,
        flags: true,
        content: true,
        prompt: true,
    };

    #[must_use]
    pub fn and(self, other: Moved) -> Moved {
        Moved {
            rows: self.rows || other.rows,
            flags: self.flags || other.flags,
            content: self.content || other.content,
            prompt: self.prompt || other.prompt,
        }
    }

    /// The same, as something a person waits to see.
    #[must_use]
    pub fn prompt(self) -> Moved {
        Moved {
            prompt: true,
            ..self
        }
    }

    /// Only bodies, attachments' texts or index entries.
    pub fn content_only(self) -> bool {
        self.content && !self.rows && !self.flags
    }
}

/// What the feed's entries after `after` moved, together. A message
/// stored is `prompt` when it came as new mail (it has an `arrived_at`),
/// not by the copy.
pub(crate) fn moved_since(db: &Connection, after: i64) -> Result<Moved, StoreError> {
    let mut statement = db
        .prepare_cached(
            "SELECT DISTINCT c.what, m.arrived_at IS NOT NULL
             FROM changes c LEFT JOIN messages m ON c.what = 'message' AND m.id = c.message
             WHERE c.seq > ?1",
        )
        .map_err(StoreError::sqlite("reading the change feed"))?;
    let kinds: Vec<(String, bool)> = statement
        .query_map(params![after], |r| Ok((r.get(0)?, r.get(1)?)))
        .and_then(|rows| rows.collect())
        .map_err(StoreError::sqlite("reading the change feed"))?;
    let mut moved = Moved::default();
    for (what, arrived) in kinds {
        // A kind this program does not know: whatever it moved.
        let kind = ChangeKind::ALL
            .into_iter()
            .find(|k| k.as_str() == what)
            .map_or(Moved::ALL, ChangeKind::moved);
        moved = moved.and(if arrived { kind.prompt() } else { kind });
    }
    Ok(moved)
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

/// A change naming a draft, and the record that made it if any.
pub(crate) fn add_draft_change(
    tx: &Transaction<'_>,
    what: ChangeKind,
    draft: DraftId,
    record: Option<RecordId>,
) -> Result<(), StoreError> {
    tx.execute(
        "INSERT INTO changes (what, journal, draft) VALUES (?1, ?2, ?3)",
        params![what.as_str(), record.map(|r| r.0), draft.0],
    )
    .map(|_| ())
    .map_err(StoreError::sqlite("recording a change"))
}

/// A change naming an outbox entry and its draft.
pub(crate) fn add_outbox_change(
    tx: &Transaction<'_>,
    entry: OutboxId,
    draft: DraftId,
) -> Result<(), StoreError> {
    tx.execute(
        "INSERT INTO changes (what, draft, outbox) VALUES (?1, ?2, ?3)",
        params![ChangeKind::Outbox.as_str(), draft.0, entry.0],
    )
    .map(|_| ())
    .map_err(StoreError::sqlite("recording a change"))
}

/// The feed's last seq: its newest entry's, or the floor pruning left.
pub(crate) fn last_seq(db: &Connection) -> Result<i64, StoreError> {
    db.query_row(
        "SELECT max(coalesce((SELECT max(seq) FROM changes), 0),
                    (SELECT feed_floor FROM meta WHERE id = 1))",
        [],
        |r| r.get(0),
    )
    .map_err(StoreError::sqlite("reading the change feed"))
}

/// The highest seq pruned (daily-use.md, section 11.2): what came after an
/// older one is no longer all here.
pub(crate) fn feed_floor(db: &Connection) -> Result<i64, StoreError> {
    db.query_row("SELECT feed_floor FROM meta WHERE id = 1", [], |r| r.get(0))
        .map_err(StoreError::sqlite("reading the change feed's floor"))
}

/// The entries after `after`, `limit` at most; refused below the floor.
pub(crate) fn changes_since(
    db: &Connection,
    after: i64,
    limit: u32,
) -> Result<Vec<Change>, StoreError> {
    let floor = feed_floor(db)?;
    if after < floor {
        return Err(StoreError::FeedPruned { after, floor });
    }
    let mut statement = db
        .prepare_cached(
            "SELECT seq, what, message, journal, draft, outbox FROM changes
             WHERE seq > ?1 ORDER BY seq LIMIT ?2",
        )
        .map_err(StoreError::sqlite("reading the change feed"))?;
    type Row = (
        i64,
        String,
        Option<i64>,
        Option<i64>,
        Option<i64>,
        Option<i64>,
    );
    let rows: Vec<Row> = statement
        .query_map(params![after, limit], |r| {
            Ok((
                r.get(0)?,
                r.get(1)?,
                r.get(2)?,
                r.get(3)?,
                r.get(4)?,
                r.get(5)?,
            ))
        })
        .and_then(|rows| rows.collect())
        .map_err(StoreError::sqlite("reading the change feed"))?;
    rows.into_iter()
        .map(|(seq, what, message, record, draft, outbox)| {
            let what = ChangeKind::ALL
                .into_iter()
                .find(|k| k.as_str() == what)
                .ok_or_else(|| bad_row("reading the change feed")(what))?;
            Ok(Change {
                seq,
                what,
                message: message.map(LocalId),
                record: record.map(RecordId),
                draft: draft.map(DraftId),
                outbox: outbox.map(OutboxId),
            })
        })
        .collect()
}
