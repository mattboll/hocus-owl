//! Plus tard in the store (triage.md, section 8): when each conversation
//! set aside comes back (`later`), kept to the labels the conversations
//! carry; the returns, recorded when due; the marks a return leaves
//! ("revenu", late or not); and the day labels hocus-owl created that it
//! may remove once past and empty.
//!
//! The date is the server's (the label), the time of day this computer's
//! (the row). A label of that form found without a row (another computer,
//! a reinstall, the phone) gets one at 9:00 of its day; a row whose label
//! the conversation no longer carries follows what it carries, or goes.
//! The store's view counts (foundations' rule 9): a gesture not sent yet
//! already moves its conversation in or out of Plus tard.

use std::collections::{BTreeMap, BTreeSet};

use owl_types::{Actor, ConversationId, GestureKind, LATER_LABELS, Origin, later_day};
use rusqlite::{Connection, OptionalExtension, Transaction, params};

use super::targets::{self, Attribute, Before, Member, Target};
use super::{Args, RecordId, Undoable, Who, insert_record};
use crate::apart::{Columns, stable_identity};
use crate::error::StoreError;
use crate::reading::members;
use crate::store::Store;

/// A return more than this many seconds after its time, which hocus-owl
/// missed (off or asleep then), is late (S13).
pub const LATE_AFTER: i64 = 10 * 60;

/// What one look at the Plus tard clock did.
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct Tick {
    /// The returns recorded, oldest due first: records of origin `later`.
    pub returned: Vec<RecordId>,
    /// Of those, the ones late.
    pub late: usize,
    /// Where the next look reads the change feed from: labels set since
    /// are looked at then.
    pub cursor: i64,
}

/// A conversation set aside, as kept.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Later {
    pub conversation: ConversationId,
    /// When it comes back, seconds since the epoch, UTC.
    pub due: i64,
    /// Its day's label (`Plus tard/2026-12-03`).
    pub label: String,
    /// The record that set it; `None` for a label set elsewhere.
    pub record: Option<RecordId>,
}

/// A conversation's local marks, as rows show them.
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq)]
pub struct Marks {
    /// Kept at the top since (Non lu), seconds since the epoch, UTC.
    pub on_top_since: Option<i64>,
    /// Back in the inbox at: from Plus tard, or put back elsewhere.
    pub back_at: Option<i64>,
    /// The time it was due back, for "prévu 9:00".
    pub back_planned: Option<i64>,
    /// Back more than ten minutes after its time: "revenu en retard".
    pub back_late: bool,
    /// Put back in the inbox elsewhere, hocus-owl holding no record on it
    /// (S15): "de retour dans la boîte".
    pub back_elsewhere: bool,
}

/// A row of `later`.
struct Row {
    id: i64,
    identity: Columns,
    due: i64,
    label: String,
    record: Option<i64>,
}

impl Store {
    /// The Plus tard clock (section 8), at `now` (seconds since the epoch,
    /// UTC): the rows kept to what the conversations carry, the labels set
    /// since `since` (the change feed's seq; all of them when `None`)
    /// looked at, then every return due recorded. `nine` gives the instant
    /// a day (`YYYY-MM-DD`) is at 9:00 here: when a label set elsewhere
    /// comes back. `last_look` is when the clock last looked before, in
    /// this run (`None`: it just started).
    ///
    /// Late means hocus-owl missed the time: no look at it (off, asleep),
    /// and back more than [`LATE_AFTER`] after it. A day's label set
    /// elsewhere after its 9:00, while hocus-owl was looking, comes back
    /// at once as planned, never late: it was never hocus-owl's to miss.
    pub fn later_tick(
        &mut self,
        now: i64,
        since: Option<i64>,
        last_look: Option<i64>,
        nine: &dyn Fn(&str) -> Option<i64>,
    ) -> Result<Tick, StoreError> {
        let err = StoreError::sqlite;
        let tx = self
            .db
            .transaction()
            .map_err(err("starting the Plus tard clock"))?;
        let cursor = super::last_seq(&tx)?;
        let mut keys = labelled_since(&tx, since)?;
        for row in &rows(&tx, None)? {
            match conversation_of(&tx, &row.identity)? {
                Some(key) => {
                    keys.insert(key);
                }
                None => delete_row(&tx, row.id)?,
            }
        }
        for key in keys {
            keep_to_labels(&tx, key, nine)?;
        }
        let due = rows(&tx, Some(now))?;
        let mut returned = Vec::new();
        let mut late = 0;
        for row in due {
            let Some(key) = conversation_of(&tx, &row.identity)? else {
                delete_row(&tx, row.id)?;
                continue;
            };
            let missed = last_look.is_none_or(|looked| looked < row.due);
            let late_now = missed && now - row.due > LATE_AFTER;
            if let Some(id) = record_return(&tx, key, &row)? {
                mark_back(&tx, &row.identity, now, row.due, late_now)?;
                returned.push(id);
                late += usize::from(late_now);
            }
            delete_row(&tx, row.id)?;
        }
        tx.commit().map_err(err("committing the Plus tard clock"))?;
        for id in &returned {
            self.apply(*id)?;
        }
        if !returned.is_empty() {
            tracing::info!(
                returns = returned.len(),
                late,
                "Plus tard: back in the inbox"
            );
        }
        Ok(Tick {
            returned,
            late,
            cursor,
        })
    }

    /// Every conversation set aside, by due time.
    pub fn later(&self) -> Result<Vec<Later>, StoreError> {
        let mut out = Vec::new();
        for row in rows(&self.db, None)? {
            let Some(key) = conversation_of(&self.db, &row.identity)? else {
                continue;
            };
            out.push(Later {
                conversation: ConversationId::from_key(key),
                due: row.due,
                label: row.label,
                record: row.record.map(RecordId),
            });
        }
        Ok(out)
    }

    /// A conversation's local marks.
    pub fn marks(&self, conversation: ConversationId) -> Result<Option<Marks>, StoreError> {
        marks_of(&self.db, conversation)
    }

    /// The Plus tard labels hocus-owl created whose day is before `today`
    /// (`YYYY-MM-DD`), which no message here carries and nothing waiting
    /// names: those it may remove, on Gmail, once `STATUS` says they are
    /// empty (section 12, "Safety", case 1).
    pub fn own_later_past(&self, today: &str) -> Result<Vec<String>, StoreError> {
        let err = StoreError::sqlite("reading Hocus Owl's own labels");
        let mut statement = self
            .db
            .prepare(
                "SELECT o.name FROM own_labels o
                 WHERE o.kind = 'later'
                   AND NOT EXISTS (SELECT 1 FROM labels WHERE label = o.name)
                   AND NOT EXISTS (SELECT 1 FROM later WHERE label = o.name)
                   AND NOT EXISTS (
                       SELECT 1 FROM journal j
                       WHERE j.state IN ('recorded', 'waiting', 'sending', 'checking')
                         AND (json_extract(j.args, '$.label') = o.name
                              OR EXISTS (SELECT 1 FROM journal_targets t
                                         WHERE t.record = j.id
                                           AND json_type(t.before, '$.\"label:' || o.name || '\"')
                                               IS NOT NULL)))
                 ORDER BY o.name",
            )
            .map_err(err)?;
        let names: Vec<String> = statement
            .query_map([], |r| r.get(0))
            .and_then(|rows| rows.collect())
            .map_err(StoreError::sqlite("reading Hocus Owl's own labels"))?;
        Ok(names
            .into_iter()
            .filter(|name| later_day(name).is_some_and(|day| day < today))
            .collect())
    }

    /// A label hocus-owl created that is no more on the server: it removed
    /// it, or it was gone.
    pub fn forget_own(&mut self, name: &str) -> Result<(), StoreError> {
        self.db
            .execute("DELETE FROM own_labels WHERE name = ?1", params![name])
            .map(drop)
            .map_err(StoreError::sqlite("forgetting one of Hocus Owl's labels"))
    }
}

/// Every conversation set aside, by its key: when it comes back and its
/// day's label, soonest first (the "Plus tard" place, its rows' chip).
pub(crate) fn later_by_key(db: &Connection) -> Result<Vec<(i64, i64, String)>, StoreError> {
    let mut out = Vec::new();
    for row in rows(db, None)? {
        if let Some(key) = conversation_of(db, &row.identity)? {
            out.push((key, row.due, row.label));
        }
    }
    Ok(out)
}

/// The conversations back in the inbox ("revenu", late or not, or "de
/// retour dans la boîte"), by key: few rows, until opened or archived.
pub(crate) fn back_by_key(
    db: &Connection,
) -> Result<std::collections::HashMap<i64, Marks>, StoreError> {
    let err = StoreError::sqlite("reading the conversations back");
    let mut statement = db
        .prepare_cached(
            "SELECT gm_thrid, root, on_top_since, back_at, back_planned, back_late,
                    back_elsewhere
             FROM conversation_marks WHERE back_at IS NOT NULL",
        )
        .map_err(err)?;
    let marks: Vec<(Columns, Marks)> = statement
        .query_map([], |r| {
            Ok((
                (r.get(0)?, r.get(1)?),
                Marks {
                    on_top_since: r.get(2)?,
                    back_at: r.get(3)?,
                    back_planned: r.get(4)?,
                    back_late: r.get(5)?,
                    back_elsewhere: r.get(6)?,
                },
            ))
        })
        .and_then(|rows| rows.collect())
        .map_err(StoreError::sqlite("reading the conversations back"))?;
    let mut out = std::collections::HashMap::new();
    for (identity, marks) in marks {
        if let Some(key) = conversation_of(db, &identity)? {
            out.insert(key, marks);
        }
    }
    Ok(out)
}

pub(crate) fn marks_of(
    db: &Connection,
    conversation: ConversationId,
) -> Result<Option<Marks>, StoreError> {
    let Some((gm, root)) = stable_identity(db, conversation)? else {
        return Ok(None);
    };
    db.query_row(
        "SELECT on_top_since, back_at, back_planned, back_late, back_elsewhere
         FROM conversation_marks WHERE gm_thrid = ?1 OR root = ?2",
        params![gm, root],
        |r| {
            Ok(Marks {
                on_top_since: r.get(0)?,
                back_at: r.get(1)?,
                back_planned: r.get(2)?,
                back_late: r.get(3)?,
                back_elsewhere: r.get(4)?,
            })
        },
    )
    .optional()
    .map_err(StoreError::sqlite("reading a conversation's marks"))
}

/// A `later` gesture recorded: each conversation it named comes back at
/// `until`, under `label`, whatever it had before (a snooze replaced).
pub(super) fn keep(
    tx: &Transaction<'_>,
    record: RecordId,
    until: i64,
    label: &str,
    conversations: &BTreeSet<i64>,
) -> Result<(), StoreError> {
    for key in conversations {
        let Some(identity) = stable_identity(tx, ConversationId::from_key(*key))? else {
            // Nothing stable names it (a plain server's mail without a
            // Message-ID): its label is on the server, its time is not.
            tracing::warn!(
                conversation = key,
                "Plus tard on a conversation without identity"
            );
            continue;
        };
        upsert(tx, &identity, until, label, Some(record))?;
    }
    Ok(())
}

/// The conversations whose local marks a gesture taking them out of the
/// inbox ends: "kept at the top", "revenu", "de retour dans la boîte".
pub(super) fn drop_marks(
    tx: &Transaction<'_>,
    conversations: &BTreeSet<i64>,
) -> Result<(), StoreError> {
    for key in conversations {
        if let Some((gm, root)) = stable_identity(tx, ConversationId::from_key(*key))? {
            tx.execute(
                "DELETE FROM conversation_marks WHERE gm_thrid = ?1 OR root = ?2",
                params![gm, root],
            )
            .map_err(StoreError::sqlite("ending a conversation's marks"))?;
        }
    }
    Ok(())
}

/// A conversation back in the inbox from elsewhere, hocus-owl holding no
/// record on it (S15), at `at`.
pub(crate) fn mark_elsewhere(
    tx: &Transaction<'_>,
    conversation: ConversationId,
    at: i64,
) -> Result<(), StoreError> {
    let Some(identity) = stable_identity(tx, conversation)? else {
        return Ok(());
    };
    set_marks(tx, &identity, at, None, false, true)
}

/// "Non lu" recorded (S14): each conversation it named that is in the
/// inbox is kept at its top from `now`, newest mark first, until it is
/// opened or leaves the inbox. One out of the inbox gets no mark: nothing
/// would show it, and it would surface on top if it ever came back.
pub(super) fn keep_on_top(
    tx: &Transaction<'_>,
    conversations: &BTreeSet<i64>,
    now: i64,
) -> Result<(), StoreError> {
    for key in conversations {
        let Some(identity) = stable_identity(tx, ConversationId::from_key(*key))? else {
            tracing::warn!(
                conversation = key,
                "Non lu on a conversation without identity: not kept at the top"
            );
            continue;
        };
        marks_row(tx, &identity)?;
        tx.execute(
            "UPDATE conversation_marks SET on_top_since = ?3 WHERE gm_thrid = ?1 OR root = ?2",
            params![identity.0, identity.1, now],
        )
        .map_err(StoreError::sqlite("keeping a conversation at the top"))?;
    }
    Ok(())
}

/// "Non lu" undone: its conversations are no longer kept at the top; their
/// other marks stay.
pub(super) fn end_on_top(
    tx: &Transaction<'_>,
    conversations: &BTreeSet<i64>,
) -> Result<(), StoreError> {
    for key in conversations {
        if let Some((gm, root)) = stable_identity(tx, ConversationId::from_key(*key))? {
            tx.execute(
                "UPDATE conversation_marks SET on_top_since = NULL
                 WHERE gm_thrid = ?1 OR root = ?2",
                params![gm, root],
            )
            .map_err(StoreError::sqlite("ending a conversation's top"))?;
            tx.execute(
                "DELETE FROM conversation_marks
                 WHERE (gm_thrid = ?1 OR root = ?2)
                   AND on_top_since IS NULL AND back_at IS NULL AND back_elsewhere = 0",
                params![gm, root],
            )
            .map_err(StoreError::sqlite("ending a conversation's top"))?;
        }
    }
    Ok(())
}

/// The conversation's row of marks, made empty when it has none.
fn marks_row(tx: &Transaction<'_>, identity: &Columns) -> Result<(), StoreError> {
    tx.execute(
        "INSERT INTO conversation_marks (gm_thrid, root)
         SELECT ?1, ?2 WHERE NOT EXISTS (SELECT 1 FROM conversation_marks
                                         WHERE gm_thrid = ?1 OR root = ?2)",
        params![identity.0, identity.1],
    )
    .map(drop)
    .map_err(StoreError::sqlite("marking a conversation"))
}

/// What the conversations of messages labelled since `since` are: those
/// whose Plus tard labels or folders may have changed. All of them, when
/// `None`.
fn labelled_since(db: &Connection, since: Option<i64>) -> Result<BTreeSet<i64>, StoreError> {
    let globs: Vec<String> = LATER_LABELS
        .iter()
        .flat_map(|root| [format!("{root}/*"), format!("{root}.*")])
        .collect();
    let any = |column: &str| {
        globs
            .iter()
            .map(|g| format!("{column} GLOB '{}'", g.replace('\'', "''")))
            .collect::<Vec<_>>()
            .join(" OR ")
    };
    let carries = format!(
        "(EXISTS (SELECT 1 FROM labels l WHERE l.message = m.id AND ({labels}))
          OR EXISTS (SELECT 1 FROM locations p JOIN mailboxes b ON b.id = p.mailbox
                     WHERE p.message = m.id AND b.special_use IS NULL AND ({names})))",
        labels = any("l.label"),
        names = any("b.name"),
    );
    let sql = match since {
        None => {
            format!("SELECT DISTINCT coalesce(m.thread, -m.id) FROM messages m WHERE {carries}")
        }
        Some(_) => format!(
            "SELECT DISTINCT coalesce(m.thread, -m.id)
             FROM changes c JOIN messages m ON m.id = c.message
             WHERE c.seq > ?1 AND {carries}"
        ),
    };
    let err = StoreError::sqlite("finding Plus tard's labels");
    let mut statement = db.prepare(&sql).map_err(err)?;
    let keys: Result<Vec<i64>, _> = match since {
        None => statement
            .query_map([], |r| r.get(0))
            .and_then(|rows| rows.collect()),
        Some(seq) => statement
            .query_map(params![seq], |r| r.get(0))
            .and_then(|rows| rows.collect()),
    };
    let keys = keys.map_err(StoreError::sqlite("finding Plus tard's labels"))?;
    Ok(keys.into_iter().collect())
}

fn rows(db: &Connection, due_by: Option<i64>) -> Result<Vec<Row>, StoreError> {
    let mut statement = db
        .prepare_cached(
            "SELECT id, gm_thrid, root, due, label, record FROM later
             WHERE ?1 IS NULL OR due <= ?1 ORDER BY due, id",
        )
        .map_err(StoreError::sqlite("reading Plus tard"))?;
    statement
        .query_map(params![due_by], |r| {
            Ok(Row {
                id: r.get(0)?,
                identity: (r.get(1)?, r.get(2)?),
                due: r.get(3)?,
                label: r.get(4)?,
                record: r.get(5)?,
            })
        })
        .and_then(|rows| rows.collect())
        .map_err(StoreError::sqlite("reading Plus tard"))
}

/// The conversation a stable identity names now, by its key.
fn conversation_of(db: &Connection, identity: &Columns) -> Result<Option<i64>, StoreError> {
    let err = StoreError::sqlite("finding a conversation set aside");
    match identity {
        (Some(gm), _) => db
            .query_row(
                "SELECT coalesce(thread, -id) FROM messages WHERE gm_thrid = ?1
                 ORDER BY thread IS NULL LIMIT 1",
                params![gm],
                |r| r.get(0),
            )
            .optional()
            .map_err(err),
        (None, Some(root)) => db
            .query_row(
                "SELECT coalesce(thread, -id) FROM messages WHERE message_id = ?1 LIMIT 1",
                params![root],
                |r| r.get(0),
            )
            .optional()
            .map_err(err),
        (None, None) => Ok(None),
    }
}

/// The conversation's members as gestures see them, live only.
fn live_members(db: &Connection, key: i64) -> Result<Vec<Member>, StoreError> {
    let ids = members(db, ConversationId::from_key(key))?;
    Ok(targets::snapshot(db, &ids)?
        .into_iter()
        .filter(Member::live)
        .collect())
}

/// The Plus tard labels a conversation's live members carry, by day.
fn carried(members: &[Member]) -> BTreeMap<String, String> {
    members
        .iter()
        .flat_map(|m| m.labels.iter())
        .filter_map(|label| Some((later_day(label)?.to_owned(), label.clone())))
        .collect()
}

/// A conversation's row kept to the labels it carries: none, no row; the
/// row's label still there, as it is; another, or no row yet, that day at
/// 9:00 (a label set elsewhere).
fn keep_to_labels(
    tx: &Transaction<'_>,
    key: i64,
    nine: &dyn Fn(&str) -> Option<i64>,
) -> Result<(), StoreError> {
    let Some(identity) = stable_identity(tx, ConversationId::from_key(key))? else {
        return Ok(());
    };
    let members = live_members(tx, key)?;
    let carried = carried(&members);
    let row: Option<(i64, String)> = tx
        .query_row(
            "SELECT id, label FROM later WHERE gm_thrid = ?1 OR root = ?2",
            params![identity.0, identity.1],
            |r| Ok((r.get(0)?, r.get(1)?)),
        )
        .optional()
        .map_err(StoreError::sqlite("reading Plus tard"))?;
    match (row, carried.first_key_value()) {
        (Some((id, _)), None) => {
            tracing::info!(
                conversation = key,
                "Plus tard: its label gone, nothing comes back"
            );
            delete_row(tx, id)
        }
        (Some((_, label)), Some(_)) if carried.values().any(|l| *l == label) => Ok(()),
        (_, Some((day, label))) => {
            let Some(due) = nine(day) else {
                return Ok(());
            };
            if returned(tx, label, &members)? {
                // Back already under that label: what the store still
                // believes of it is not a new Plus tard.
                return Ok(());
            }
            tracing::info!(conversation = key, "Plus tard: a day's label set elsewhere");
            upsert(tx, &identity, due, label, None)
        }
        (None, None) => Ok(()),
    }
}

/// Whether a return under `label` was made for one of `members` already.
fn returned(tx: &Transaction<'_>, label: &str, members: &[Member]) -> Result<bool, StoreError> {
    let mut statement = tx
        .prepare_cached(
            "SELECT EXISTS (SELECT 1 FROM journal_targets t JOIN journal j ON j.id = t.record
                            WHERE t.message = ?1 AND j.origin = 'later'
                              AND json_extract(j.args, '$.label') = ?2)",
        )
        .map_err(StoreError::sqlite("reading Plus tard's returns"))?;
    for m in members {
        let found: bool = statement
            .query_row(params![m.id.0, label], |r| r.get(0))
            .map_err(StoreError::sqlite("reading Plus tard's returns"))?;
        if found {
            return Ok(true);
        }
    }
    Ok(false)
}

fn upsert(
    tx: &Transaction<'_>,
    identity: &Columns,
    due: i64,
    label: &str,
    record: Option<RecordId>,
) -> Result<(), StoreError> {
    let err = || StoreError::sqlite("keeping Plus tard");
    let changed = tx
        .execute(
            "UPDATE later SET due = ?3, label = ?4, record = ?5, late = 0
             WHERE gm_thrid = ?1 OR root = ?2",
            params![identity.0, identity.1, due, label, record.map(|r| r.0)],
        )
        .map_err(err())?;
    if changed == 0 {
        tx.execute(
            "INSERT INTO later (gm_thrid, root, due, label, record) VALUES (?1, ?2, ?3, ?4, ?5)",
            params![identity.0, identity.1, due, label, record.map(|r| r.0)],
        )
        .map_err(err())?;
    }
    Ok(())
}

fn delete_row(tx: &Transaction<'_>, id: i64) -> Result<(), StoreError> {
    tx.execute("DELETE FROM later WHERE id = ?1", params![id])
        .map(drop)
        .map_err(StoreError::sqlite("ending Plus tard"))
}

/// The return of the conversation `key` (section 8), written in `tx`, to
/// apply: a record of origin `later`, which Annuler skips, on its members
/// that carry a Plus tard label: `\Inbox` back, the labels gone, and its
/// newest one received unread (S12). The sender decides it from the
/// server again (the phone may have dealt with it). `None` when nothing
/// carries a label any more.
fn record_return(
    tx: &Transaction<'_>,
    key: i64,
    row: &Row,
) -> Result<Option<RecordId>, StoreError> {
    let members = live_members(tx, key)?;
    let labelled: Vec<&Member> = members
        .iter()
        .filter(|m| m.labels.iter().any(|l| later_day(l).is_some()))
        .collect();
    let newest = labelled
        .iter()
        .filter(|m| !m.sent)
        .max_by_key(|m| (m.date, m.id))
        .map(|m| m.id);
    let back: Vec<Target> = labelled
        .iter()
        .filter_map(|m| {
            let mut before: Before = targets::back_to_inbox(m);
            if Some(m.id) == newest && m.seen {
                before.insert(Attribute::Seen, true);
            }
            Target::waiting(m.id, m.gm_msgid, before)
        })
        .collect();
    if back.is_empty() {
        return Ok(None);
    }
    crate::faults::next_gesture();
    let who = Who {
        actor: Actor::User,
        origin: Origin::Later,
    };
    let args = Args {
        until: Some(row.due),
        label: Some(row.label.clone()),
        conversations: Some(1),
        ..Args::default()
    };
    let id = insert_record(tx, &who, GestureKind::MoveToInbox, &args, Undoable::No)?;
    targets::insert_targets(tx, id, &back)?;
    // Back in the inbox: new to the user until he looks (daily-use.md,
    // section 7.1), its unread mail lighting the tray's dot.
    tx.execute(
        "UPDATE messages SET arrived_at = ?2
         WHERE id IN (SELECT message FROM journal_targets WHERE record = ?1)",
        params![id.0, crate::store::now_ms()],
    )
    .map_err(StoreError::sqlite("keeping when a conversation came back"))?;
    Ok(Some(id))
}

/// "Revenu": back at `now`, as planned at `due`, late or not.
fn mark_back(
    tx: &Transaction<'_>,
    identity: &Columns,
    now: i64,
    due: i64,
    late: bool,
) -> Result<(), StoreError> {
    set_marks(tx, identity, now, Some(due), late, false)
}

/// The conversation's marks of a return, made first when it has none.
fn set_marks(
    tx: &Transaction<'_>,
    identity: &Columns,
    at: i64,
    planned: Option<i64>,
    late: bool,
    elsewhere: bool,
) -> Result<(), StoreError> {
    let err = || StoreError::sqlite("marking a conversation");
    marks_row(tx, identity)?;
    tx.execute(
        "UPDATE conversation_marks
         SET back_at = ?3, back_planned = ?4, back_late = ?5, back_elsewhere = ?6
         WHERE gm_thrid = ?1 OR root = ?2",
        params![identity.0, identity.1, at, planned, late, elsewhere],
    )
    .map(drop)
    .map_err(err())
}
