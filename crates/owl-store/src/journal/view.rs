//! What readers show (foundations' rule 9, triage.md section 4): the
//! server's state with the records not yet done applied on top, so a
//! gesture shows the moment it is recorded, online or not; and, for a
//! row, where its gesture is.

use std::collections::HashMap;

use owl_types::LocalId;
use rusqlite::{Connection, OptionalExtension, params};

use super::targets::{Attribute, TargetState, parse_before};
use super::{INBOX, SEEN, bad_row};
use super::{RecordId, RecordState};
use crate::error::StoreError;

/// A message as readers show it.
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq)]
pub struct View {
    pub seen: bool,
    pub inbox: bool,
    pub trashed: bool,
    /// In Spam (`\Junk`).
    pub spam: bool,
    /// Its newest gesture not done, if one is.
    pub pending: Option<Pending>,
}

impl View {
    /// Both on the same side of the Trash and of Spam: a conversation
    /// half in either is shown by each side's mail apart (triage.md,
    /// section 11, item 6; spam.md, section 3).
    pub(crate) fn beside(&self, other: &View) -> bool {
        self.trashed == other.trashed && self.spam == other.spam
    }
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
    pub(crate) spam: HashMap<LocalId, bool>,
    pub(crate) labels: HashMap<LocalId, Vec<(String, bool)>>,
    pub(crate) pending: HashMap<LocalId, Pending>,
    /// The refused record each refused message shows, newest last.
    pub(crate) refused: HashMap<LocalId, Refused>,
}

/// A record the server refused, as a row shows it until the user sends it
/// again or leaves it: what "Réessayer" and "Laisser" name, and the
/// server's words.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Refused {
    pub record: RecordId,
    pub words: Option<String>,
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
                "SELECT j.state, t.message, t.before, t.state, j.id, coalesce(t.words, j.words)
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
        type Fields = (String, i64, String, String, i64, Option<String>);
        let rows: Vec<Fields> = statement
            .query_map([], |r| {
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
            .map_err(StoreError::sqlite("reading the waiting records"))?;
        let mut waiting = Waiting::default();
        for (state, message, before, target, record, words) in rows {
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
            if pending == Pending::Refused {
                waiting.refused.insert(
                    message,
                    Refused {
                        record: RecordId(record),
                        words,
                    },
                );
            } else {
                waiting.refused.remove(&message);
            }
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
                    Attribute::Junk => {
                        waiting.spam.insert(message, value);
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

/// Messages' views, by message.
pub(crate) type Views = HashMap<LocalId, View>;

/// Each message's view: the server's state (`\Seen`; `\Inbox` or a place
/// in INBOX; `\Trash` or a place in the Trash), then every record not yet
/// done, oldest first.
pub(crate) fn views(
    db: &Connection,
    messages: &[LocalId],
) -> Result<HashMap<LocalId, View>, StoreError> {
    Ok(views_and_refused(db, messages)?.0)
}

/// The views of `messages`, and the refused record each refused one
/// shows: a row's chip and the reader's "Réessayer".
pub(crate) fn views_and_refused(
    db: &Connection,
    messages: &[LocalId],
) -> Result<(Views, HashMap<LocalId, Refused>), StoreError> {
    let mut statement = db
        .prepare_cached(
            "SELECT m.flags,
                    EXISTS (SELECT 1 FROM labels WHERE message = m.id AND label = ?2)
                    OR EXISTS (SELECT 1 FROM locations l JOIN mailboxes b ON b.id = l.mailbox
                               WHERE l.message = m.id AND b.special_use IS NULL
                                 AND upper(b.name) = 'INBOX'),
                    EXISTS (SELECT 1 FROM labels WHERE message = m.id AND label = '\\Trash')
                    OR EXISTS (SELECT 1 FROM locations l JOIN mailboxes b ON b.id = l.mailbox
                               WHERE l.message = m.id AND b.special_use = '\\Trash'),
                    EXISTS (SELECT 1 FROM locations l JOIN mailboxes b ON b.id = l.mailbox
                            WHERE l.message = m.id AND b.special_use = '\\Junk')
             FROM messages m WHERE m.id = ?1",
        )
        .map_err(StoreError::sqlite("reading a message's state"))?;
    let mut views = HashMap::with_capacity(messages.len());
    for id in messages {
        let row: Option<(String, bool, bool, bool)> = statement
            .query_row(params![id.0, INBOX], |r| {
                Ok((r.get(0)?, r.get(1)?, r.get(2)?, r.get(3)?))
            })
            .optional()
            .map_err(StoreError::sqlite("reading a message's state"))?;
        if let Some((flags, inbox, trashed, spam)) = row {
            let seen = flags.split(' ').any(|f| f == SEEN);
            views.insert(
                *id,
                View {
                    seen,
                    inbox,
                    trashed,
                    spam,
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
        if let Some(v) = waiting.spam.get(id) {
            view.spam = *v;
        }
        view.pending = waiting.pending.get(id).copied();
    }
    let refused = waiting
        .refused
        .into_iter()
        .filter(|(id, _)| views.contains_key(id))
        .collect();
    Ok((views, refused))
}

pub(crate) fn view_of(db: &Connection, id: LocalId) -> Result<Option<View>, StoreError> {
    Ok(views(db, &[id])?.remove(&id))
}

/// The conversations (by key) a refused record shows in: their rows take
/// a third line for its chip.
pub(crate) fn refused_conversations(
    db: &Connection,
) -> Result<std::collections::HashSet<i64>, StoreError> {
    let waiting = Waiting::read(db)?;
    let mut statement = db
        .prepare_cached("SELECT coalesce(thread, -id) FROM messages WHERE id = ?1")
        .map_err(StoreError::sqlite(
            "reading a refused message's conversation",
        ))?;
    let mut keys = std::collections::HashSet::new();
    for message in waiting.refused.keys() {
        let key: Option<i64> = statement
            .query_row(params![message.0], |r| r.get(0))
            .optional()
            .map_err(StoreError::sqlite(
                "reading a refused message's conversation",
            ))?;
        keys.extend(key);
    }
    Ok(keys)
}

/// The records not done yet, whoever made them: what waits here to be
/// sent ("<n> gestes attendent ici").
pub(crate) fn not_done(db: &Connection) -> Result<u64, StoreError> {
    db.query_row(
        "SELECT count(*) FROM journal
         WHERE state IN ('recorded', 'waiting', 'sending', 'checking')",
        [],
        |r| r.get::<_, i64>(0),
    )
    .map(|n| n.max(0) as u64)
    .map_err(StoreError::sqlite("counting the records not done"))
}
