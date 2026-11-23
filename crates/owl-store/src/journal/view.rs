//! What readers show (foundations' rule 9, triage.md section 4): the
//! server's state with the records not yet done applied on top, so a
//! gesture shows the moment it is recorded, online or not; and, for a
//! row, where its gesture is.

use std::collections::HashMap;

use owl_types::LocalId;
use rusqlite::{Connection, OptionalExtension, params};

use super::RecordState;
use super::targets::{Attribute, TargetState, parse_before};
use super::{INBOX, SEEN, bad_row};
use crate::error::StoreError;

/// A message as readers show it.
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq)]
pub struct View {
    pub seen: bool,
    pub inbox: bool,
    pub trashed: bool,
    /// Its newest gesture not done, if one is.
    pub pending: Option<Pending>,
}

/// Where a message's newest gesture not done is.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Pending {
    /// Not sent: offline, signed out, limited, or next in line. The row's
    /// clock.
    Waiting,
    /// On its way.
    Sending,
    /// Sent without an answer seen: the server is read before anything is
    /// sent again.
    Checking,
    /// The server refused it: the row shows what the gesture asked, and
    /// its chip says it was not done there, until the user sends it again
    /// or leaves it (then the server's state shows again).
    Refused,
}

/// What the records not yet done change of the view: for each message
/// they touch, the value its last one gives, by attribute, and where that
/// record is. Few rows: the search applies them over the server's state.
#[derive(Debug, Default)]
pub(crate) struct Waiting {
    pub(crate) seen: HashMap<LocalId, bool>,
    pub(crate) inbox: HashMap<LocalId, bool>,
    pub(crate) trash: HashMap<LocalId, bool>,
    pub(crate) labels: HashMap<LocalId, Vec<(String, bool)>>,
    pub(crate) pending: HashMap<LocalId, Pending>,
}

impl Waiting {
    /// The targets still waiting of records waiting, out or checked, in
    /// the order they were made; and the refused targets of records
    /// refused, shown as the gesture asked with their row's chip until the
    /// user leaves them ("Laisser") or a later gesture acts on the message
    /// (section 4).
    pub(crate) fn read(db: &Connection) -> Result<Waiting, StoreError> {
        let mut statement = db
            .prepare_cached(
                "SELECT j.state, t.message, t.before, t.state
                 FROM journal j JOIN journal_targets t ON t.record = j.id
                 WHERE (j.state IN ('waiting', 'sending', 'checking') AND t.state = 'waiting')
                    OR (j.state = 'refused' AND t.state = 'refused'
                        AND coalesce(json_extract(j.args, '$.dropped'), 0) = 0
                        AND NOT EXISTS (SELECT 1 FROM journal_targets n
                                        JOIN journal l ON l.id = n.record
                                        WHERE n.message = t.message AND l.id > j.id
                                          AND l.state <> 'cancelled'))
                 ORDER BY j.id",
            )
            .map_err(StoreError::sqlite("reading the waiting records"))?;
        let rows: Vec<(String, i64, String, String)> = statement
            .query_map([], |r| Ok((r.get(0)?, r.get(1)?, r.get(2)?, r.get(3)?)))
            .and_then(|rows| rows.collect())
            .map_err(StoreError::sqlite("reading the waiting records"))?;
        let mut waiting = Waiting::default();
        for (state, message, before, target) in rows {
            let bad = bad_row("reading the waiting records");
            let state = RecordState::parse(&state).ok_or_else(|| bad(state.clone()))?;
            let target = TargetState::parse(&target).ok_or_else(|| bad(target.clone()))?;
            let message = LocalId(message);
            let pending = match (state, target) {
                (RecordState::Refused, _) => Pending::Refused,
                (RecordState::Sending, _) => Pending::Sending,
                (RecordState::Checking, _) => Pending::Checking,
                _ => Pending::Waiting,
            };
            waiting.pending.insert(message, pending);
            for (attribute, was) in parse_before(&before)? {
                let value = !was;
                match attribute {
                    Attribute::Seen => {
                        waiting.seen.insert(message, value);
                    }
                    Attribute::Inbox => {
                        waiting.inbox.insert(message, value);
                    }
                    Attribute::Trash => {
                        waiting.trash.insert(message, value);
                    }
                    Attribute::Label(name) => {
                        let labels = waiting.labels.entry(message).or_default();
                        labels.retain(|(n, _)| *n != name);
                        labels.push((name, value));
                    }
                }
            }
        }
        Ok(waiting)
    }
}

/// Each message's view: the server's state (`\Seen`; `\Inbox` or a place
/// in INBOX; `\Trash` or a place in the Trash), then every record not yet
/// done, oldest first.
pub(crate) fn views(
    db: &Connection,
    messages: &[LocalId],
) -> Result<HashMap<LocalId, View>, StoreError> {
    let mut statement = db
        .prepare_cached(
            "SELECT m.flags,
                    EXISTS (SELECT 1 FROM labels WHERE message = m.id AND label = ?2)
                    OR EXISTS (SELECT 1 FROM locations l JOIN mailboxes b ON b.id = l.mailbox
                               WHERE l.message = m.id AND b.special_use IS NULL
                                 AND upper(b.name) = 'INBOX'),
                    EXISTS (SELECT 1 FROM labels WHERE message = m.id AND label = '\\Trash')
                    OR EXISTS (SELECT 1 FROM locations l JOIN mailboxes b ON b.id = l.mailbox
                               WHERE l.message = m.id AND b.special_use = '\\Trash')
             FROM messages m WHERE m.id = ?1",
        )
        .map_err(StoreError::sqlite("reading a message's state"))?;
    let mut views = HashMap::with_capacity(messages.len());
    for id in messages {
        let row: Option<(String, bool, bool)> = statement
            .query_row(params![id.0, INBOX], |r| {
                Ok((r.get(0)?, r.get(1)?, r.get(2)?))
            })
            .optional()
            .map_err(StoreError::sqlite("reading a message's state"))?;
        if let Some((flags, inbox, trashed)) = row {
            let seen = flags.split(' ').any(|f| f == SEEN);
            views.insert(
                *id,
                View {
                    seen,
                    inbox,
                    trashed,
                    pending: None,
                },
            );
        }
    }
    let waiting = Waiting::read(db)?;
    for (id, view) in &mut views {
        if let Some(v) = waiting.seen.get(id) {
            view.seen = *v;
        }
        if let Some(v) = waiting.inbox.get(id) {
            view.inbox = *v;
        }
        if let Some(v) = waiting.trash.get(id) {
            view.trashed = *v;
        }
        view.pending = waiting.pending.get(id).copied();
    }
    Ok(views)
}

pub(crate) fn view_of(db: &Connection, id: LocalId) -> Result<Option<View>, StoreError> {
    Ok(views(db, &[id])?.remove(&id))
}
