//! The journal of gestures (foundations.md, section 6): every change a
//! person or an agent asks for is a record, committed before anything
//! happens, with its own undo. Readers show the server's state with the
//! records still waiting applied over it; the store's tables keep only
//! what the server said (section 3, rule 9).
//!
//! Spike 11's journal, reread: an entry carrying its own undo, and Annuler
//! naming whoever made the gesture, hold and are kept. What changed: the
//! record is written before the change, not after; undo restores deltas
//! (only what the gesture changed, and only where), never whole states,
//! so what the phone changed since is kept; an undo is itself a record;
//! agents' rights and limits are checked here, for every agent's record,
//! with the spike's words and its minute window per agent.
//!
//! Sprint 2 has two kinds, read/unread and archive/back to the inbox, on
//! Gmail's model: read is the `\Seen` flag, the inbox the `\Inbox` label.
//! Nothing is sent: [`Store::settle`] is what Sprint 6's sender will call.

use std::collections::{HashMap, HashSet, VecDeque};
use std::fmt;
use std::time::{Duration, Instant};

use owl_types::{Actor, AgentName, AgentsDo, Gesture, GestureKind, GmMsgId, LocalId, Origin};
use rusqlite::{Connection, OptionalExtension, Transaction, params};
use serde::{Deserialize, Serialize};

use crate::error::StoreError;
use crate::faults::{Step, hook, next_gesture};
use crate::store::Store;

/// An agent's gesture acts on at most this many conversations (decision
/// 0005).
pub const MAX_CONVERSATIONS: usize = 200;
/// An agent acts on at most this many conversations a minute (decision
/// 0005; counted per conversation, as spike 11 did).
pub const MAX_PER_MINUTE: usize = 600;
const MINUTE: Duration = Duration::from_secs(60);

/// The read flag and the inbox label, as Gmail's IMAP gives them.
pub(crate) const SEEN: &str = "\\Seen";
pub(crate) const INBOX: &str = "\\Inbox";

/// A record's number in its account's journal.
#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord, Hash, Serialize, Deserialize)]
#[serde(transparent)]
pub struct RecordId(pub i64);

/// Who asked, and from where.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Who {
    pub actor: Actor,
    pub origin: Origin,
}

/// A record's life: `recorded` → `waiting` (readers show it, not yet sent)
/// → `sending` → `done`; or `refused` by the server; or `undone`.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum RecordState {
    Recorded,
    Waiting,
    Sending,
    Done,
    Refused,
    Undone,
}

impl RecordState {
    const ALL: [RecordState; 6] = [
        RecordState::Recorded,
        RecordState::Waiting,
        RecordState::Sending,
        RecordState::Done,
        RecordState::Refused,
        RecordState::Undone,
    ];

    pub fn as_str(self) -> &'static str {
        match self {
            RecordState::Recorded => "recorded",
            RecordState::Waiting => "waiting",
            RecordState::Sending => "sending",
            RecordState::Done => "done",
            RecordState::Refused => "refused",
            RecordState::Undone => "undone",
        }
    }

    fn parse(s: &str) -> Option<RecordState> {
        RecordState::ALL
            .into_iter()
            .find(|state| state.as_str() == s)
    }
}

/// A message as readers show it: the server's state, then the records not
/// sent yet.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct View {
    pub seen: bool,
    pub inbox: bool,
}

impl View {
    fn get(self, attribute: Attribute) -> bool {
        match attribute {
            Attribute::Seen => self.seen,
            Attribute::Inbox => self.inbox,
        }
    }

    fn set(&mut self, attribute: Attribute, value: bool) {
        match attribute {
            Attribute::Seen => self.seen = value,
            Attribute::Inbox => self.inbox = value,
        }
    }
}

/// What a gesture of Sprint 2 touches: one attribute, set to one value.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
enum Attribute {
    Seen,
    Inbox,
}

fn effect(kind: GestureKind) -> Option<(Attribute, bool)> {
    match kind {
        GestureKind::MarkRead => Some((Attribute::Seen, true)),
        GestureKind::MarkUnread => Some((Attribute::Seen, false)),
        GestureKind::Archive => Some((Attribute::Inbox, false)),
        GestureKind::MoveToInbox => Some((Attribute::Inbox, true)),
        _ => None,
    }
}

/// The gesture that puts back what `kind` changed.
fn inverse(kind: GestureKind) -> GestureKind {
    match kind {
        GestureKind::MarkRead => GestureKind::MarkUnread,
        GestureKind::MarkUnread => GestureKind::MarkRead,
        GestureKind::Archive => GestureKind::MoveToInbox,
        GestureKind::MoveToInbox => GestureKind::Archive,
        other => other,
    }
}

/// A gesture in the words Annuler says.
fn words(kind: GestureKind) -> &'static str {
    match kind {
        GestureKind::MarkRead => "mark as read",
        GestureKind::MarkUnread => "mark as unread",
        GestureKind::Archive => "archive",
        GestureKind::MoveToInbox => "back to the inbox",
        GestureKind::AddLabel => "add a label",
        GestureKind::RemoveLabel => "remove a label",
        GestureKind::Later => "later",
        GestureKind::MarkImportant => "mark as important",
        GestureKind::UnmarkImportant => "mark as not important",
        GestureKind::CreateDraft => "new draft",
        GestureKind::UpdateDraft => "draft changed",
    }
}

/// A target by stable identity: the local id, and Gmail's id when there is
/// one; never a UID recorded earlier (SYNC-41).
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
struct Target {
    message: LocalId,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    gm_msgid: Option<GmMsgId>,
}

/// A record's undo: each target's touched attribute as readers saw it.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
struct Undo {
    attribute: Attribute,
    before: Vec<Was>,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
struct Was {
    message: LocalId,
    was: bool,
}

/// A record's arguments: none for Sprint 2's kinds but an undo's.
#[derive(Debug, Clone, Default, PartialEq, Eq, Serialize, Deserialize)]
struct Args {
    /// The record this one undoes. Annuler never picks it: the next
    /// Annuler goes further back, never redoes.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    undoes: Option<RecordId>,
}

/// A record, as kept for diagnosis.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Record {
    pub id: RecordId,
    /// Seconds since the epoch, UTC.
    pub at: i64,
    pub who: Who,
    pub kind: GestureKind,
    pub messages: Vec<LocalId>,
    pub state: RecordState,
    pub undoes: Option<RecordId>,
    pub server_answer: Option<String>,
}

/// What the account's settings allow agents, and its name for the words.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct Rights<'a> {
    /// The account's name, as the user named it.
    pub account: &'a str,
    /// "Les agents (MCP)": off stops every agent at once.
    pub agents_on: bool,
    pub agents_do: AgentsDo,
}

impl Rights<'_> {
    fn allow(&self, kind: GestureKind) -> Result<(), Refusal> {
        if !self.agents_on {
            return Err(Refusal::AgentsOff);
        }
        let needs = kind.needs();
        if self.agents_do < needs {
            return Err(Refusal::NotAllowed {
                account: self.account.to_owned(),
                may: self.agents_do,
                needs,
            });
        }
        Ok(())
    }
}

/// Each agent's gestures over the last minute, on the monotonic clock. The
/// background process keeps one for all its accounts.
#[derive(Debug, Default)]
pub struct Pace {
    recent: HashMap<AgentName, VecDeque<(Instant, usize)>>,
}

impl Pace {
    pub fn new() -> Pace {
        Pace::default()
    }

    /// Counts `n` more for `agent` at `now`, unless that makes more than
    /// [`MAX_PER_MINUTE`] within a minute.
    fn take(&mut self, agent: &AgentName, n: usize, now: Instant) -> Result<(), Refusal> {
        let recent = self.recent.entry(agent.clone()).or_default();
        while recent
            .front()
            .is_some_and(|(at, _)| now.saturating_duration_since(*at) >= MINUTE)
        {
            recent.pop_front();
        }
        let used: usize = recent.iter().map(|(_, n)| n).sum();
        if used + n > MAX_PER_MINUTE {
            return Err(Refusal::TooFast);
        }
        recent.push_back((now, n));
        Ok(())
    }
}

/// Why a gesture or an undo was not recorded: a stable `code` for programs
/// and plain words for people, which say what to change (spike 11).
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum Refusal {
    /// "Les agents (MCP)" is off.
    AgentsOff,
    /// The account's "do" right is short of what the gesture needs.
    NotAllowed {
        account: String,
        may: AgentsDo,
        needs: AgentsDo,
    },
    /// An agent's gesture on more than [`MAX_CONVERSATIONS`].
    TooMany {
        conversations: usize,
    },
    /// More than [`MAX_PER_MINUTE`] in a minute.
    TooFast,
    /// A kind of a later sprint.
    NotYet(GestureKind),
    NoMessages,
    NoSuchMessage(LocalId),
    NothingToUndo {
        account: String,
    },
}

impl Refusal {
    pub fn code(&self) -> &'static str {
        match self {
            Refusal::AgentsOff => "agents_off",
            Refusal::NotAllowed { .. } => "not_allowed",
            Refusal::TooMany { .. } => "too_many",
            Refusal::TooFast => "too_fast",
            Refusal::NotYet(_) => "not_yet",
            Refusal::NoMessages => "no_messages",
            Refusal::NoSuchMessage(_) => "no_such_message",
            Refusal::NothingToUndo { .. } => "nothing_to_undo",
        }
    }
}

impl fmt::Display for Refusal {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            Refusal::AgentsOff => f.write_str(
                "Agents are off: the user turned off \"Les agents (MCP)\" in hocus-owl's settings.",
            ),
            Refusal::NotAllowed {
                account,
                may,
                needs,
            } => {
                let may = match may {
                    AgentsDo::Read => "only read",
                    AgentsDo::Drafts => "read and prepare drafts only",
                    AgentsDo::Tidy => "tidy",
                };
                let needs = match needs {
                    AgentsDo::Read => "read",
                    AgentsDo::Drafts => "prepare drafts",
                    AgentsDo::Tidy => "tidy",
                };
                write!(
                    f,
                    "In \"{account}\", the user allows agents to {may}; this gesture needs \
                     \"{needs}\" in the account's settings."
                )
            }
            Refusal::TooMany { conversations } => write!(
                f,
                "Too many at once: at most {MAX_CONVERSATIONS} conversations a gesture; this \
                 one has {conversations}."
            ),
            Refusal::TooFast => write!(
                f,
                "Too many gestures: at most {MAX_PER_MINUTE} conversations a minute. Slow down \
                 and try again in a minute."
            ),
            Refusal::NotYet(kind) => write!(
                f,
                "\"{}\" is not available yet in this version of hocus-owl.",
                kind.name()
            ),
            Refusal::NoMessages => f.write_str("The gesture names no message."),
            Refusal::NoSuchMessage(id) => {
                write!(f, "There is no message {} in this account.", id.0)
            }
            Refusal::NothingToUndo { account } => write!(f, "Nothing to undo in {account}."),
        }
    }
}

/// Why [`Store::record`] or [`Store::undo`] did nothing.
#[derive(Debug)]
pub enum GestureError {
    Refused(Refusal),
    Store(StoreError),
}

impl fmt::Display for GestureError {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            GestureError::Refused(r) => r.fmt(f),
            GestureError::Store(e) => write!(f, "the gesture could not be recorded: {e}"),
        }
    }
}

impl std::error::Error for GestureError {
    fn source(&self) -> Option<&(dyn std::error::Error + 'static)> {
        match self {
            GestureError::Refused(_) => None,
            GestureError::Store(e) => Some(e),
        }
    }
}

impl From<Refusal> for GestureError {
    fn from(r: Refusal) -> Self {
        GestureError::Refused(r)
    }
}

impl From<StoreError> for GestureError {
    fn from(e: StoreError) -> Self {
        GestureError::Store(e)
    }
}

/// A gesture recorded and shown: its record, and the change feed's `seq`
/// readers wake on.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct Recorded {
    pub id: RecordId,
    pub seq: i64,
}

/// What an undo did.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Undone {
    /// The record undone, and who had made it.
    pub record: RecordId,
    pub kind: GestureKind,
    pub by: Actor,
    pub how: UndoneHow,
    pub seq: i64,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum UndoneHow {
    /// It was still waiting: nothing reaches the server.
    Cancelled,
    /// It was sent: a new record puts back what it changed.
    Reversed(RecordId),
    /// It was sent, and everything it changed is already back as it was.
    AlreadyAsBefore,
}

impl fmt::Display for Undone {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        write!(f, "Undone: {}", words(self.kind))?;
        match &self.by {
            Actor::User => Ok(()),
            Actor::Agent(name) => write!(f, " by {name}"),
        }
    }
}

/// What the server answered a record (Sprint 6's sender).
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum Settled {
    Done,
    /// With the server's words.
    Refused(String),
}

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
}

impl ChangeKind {
    const ALL: [ChangeKind; 9] = [
        ChangeKind::Message,
        ChangeKind::Attachment,
        ChangeKind::Damaged,
        ChangeKind::Thread,
        ChangeKind::Place,
        ChangeKind::Gesture,
        ChangeKind::Cancelled,
        ChangeKind::Settled,
        ChangeKind::Apart,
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
        }
    }
}

impl Store {
    /// Records a gesture, then shows it: two commits, so a kill between
    /// leaves a `recorded` record the next start applies, once. An agent's
    /// gesture is checked first against `rights` and `pace`; a refused one
    /// is not recorded.
    pub fn record(
        &mut self,
        who: &Who,
        gesture: &Gesture,
        rights: &Rights<'_>,
        pace: &mut Pace,
        now: Instant,
    ) -> Result<Recorded, GestureError> {
        let (attribute, _) = effect(gesture.kind).ok_or(Refusal::NotYet(gesture.kind))?;
        if gesture.messages.is_empty() {
            return Err(Refusal::NoMessages.into());
        }
        if let Actor::Agent(_) = who.actor {
            rights.allow(gesture.kind)?;
        }
        let mut seen = HashSet::new();
        let messages: Vec<LocalId> = gesture
            .messages
            .iter()
            .copied()
            .filter(|id| seen.insert(*id))
            .collect();
        let (targets, conversations) = targets(&self.db, &messages)?;
        if let Actor::Agent(name) = &who.actor {
            if conversations > MAX_CONVERSATIONS {
                return Err(Refusal::TooMany { conversations }.into());
            }
            pace.take(name, conversations, now)?;
        }
        let views = views(&self.db, &messages)?;
        let undo = Undo {
            attribute,
            before: messages
                .iter()
                .map(|id| Was {
                    message: *id,
                    was: views.get(id).is_some_and(|v| v.get(attribute)),
                })
                .collect(),
        };
        next_gesture();
        let tx = self
            .db
            .transaction()
            .map_err(StoreError::sqlite("starting a record"))?;
        let id = insert_record(&tx, who, gesture.kind, &targets, &undo, &Args::default())?;
        tx.commit()
            .map_err(StoreError::sqlite("committing a record"))?;
        tracing::info!(
            record = id.0,
            kind = gesture.kind.name(),
            actor = %who.actor,
            messages = messages.len(),
            "gesture recorded"
        );
        hook(Step::GestureRecorded)
            .map_err(|e| StoreError::io("recording a gesture", &self.dir, e))?;
        let seq = self.apply(id)?;
        Ok(Recorded { id, seq })
    }

    /// Shows a `recorded` record: `waiting`, and its messages in the change
    /// feed. A record already past `recorded` is left: nothing twice.
    fn apply(&mut self, id: RecordId) -> Result<i64, StoreError> {
        let tx = self
            .db
            .transaction()
            .map_err(StoreError::sqlite("starting to apply a record"))?;
        let targets: Option<String> = tx
            .query_row(
                "UPDATE journal SET state = 'waiting' WHERE id = ?1 AND state = 'recorded'
                 RETURNING targets",
                params![id.0],
                |r| r.get(0),
            )
            .optional()
            .map_err(StoreError::sqlite("applying a record"))?;
        if let Some(targets) = targets {
            for target in parse_targets(&targets)? {
                add_change(&tx, ChangeKind::Gesture, Some(target.message), Some(id))?;
            }
        }
        tx.commit()
            .map_err(StoreError::sqlite("committing a record's application"))?;
        last_seq(&self.db)
    }

    /// After a crash: every record left `recorded` is applied, once.
    pub(crate) fn resume_records(&mut self) -> Result<u64, StoreError> {
        let mut statement = self
            .db
            .prepare("SELECT id FROM journal WHERE state = 'recorded' ORDER BY id")
            .map_err(StoreError::sqlite("listing records to resume"))?;
        let ids: Vec<i64> = statement
            .query_map([], |r| r.get(0))
            .and_then(|rows| rows.collect())
            .map_err(StoreError::sqlite("listing records to resume"))?;
        drop(statement);
        for id in &ids {
            self.apply(RecordId(*id))?;
            tracing::info!(record = id, "record resumed after a stop");
        }
        Ok(ids.len() as u64)
    }

    /// Annuler: undoes the account's last record not undone, whoever made
    /// it. A record still waiting is cancelled; one sent is reversed by a
    /// new record that puts back, as deltas, only what it changed and only
    /// where it changed it, so what changed since is kept.
    pub fn undo(&mut self, who: &Who, rights: &Rights<'_>) -> Result<Undone, GestureError> {
        let last = self
            .db
            .query_row(
                "SELECT id FROM journal
                 WHERE state IN ('recorded', 'waiting', 'sending', 'done')
                   AND json_extract(args, '$.undoes') IS NULL
                 ORDER BY id DESC LIMIT 1",
                [],
                |r| r.get(0),
            )
            .optional()
            .map_err(StoreError::sqlite("finding the last record"))?;
        let Some(id) = last.map(RecordId) else {
            return Err(Refusal::NothingToUndo {
                account: rights.account.to_owned(),
            }
            .into());
        };
        let (record, undo, targets) = read_record(&self.db, id)?;
        if let Actor::Agent(_) = who.actor {
            rights.allow(record.kind)?;
        }
        let how = match record.state {
            RecordState::Recorded | RecordState::Waiting => {
                let tx = self
                    .db
                    .transaction()
                    .map_err(StoreError::sqlite("starting a cancel"))?;
                tx.execute(
                    "UPDATE journal SET state = 'undone' WHERE id = ?1",
                    params![id.0],
                )
                .map_err(StoreError::sqlite("cancelling a record"))?;
                for message in &record.messages {
                    add_change(&tx, ChangeKind::Cancelled, Some(*message), Some(id))?;
                }
                tx.commit()
                    .map_err(StoreError::sqlite("committing a cancel"))?;
                UndoneHow::Cancelled
            }
            _ => self.reverse(who, &record, &undo, &targets)?,
        };
        tracing::info!(record = id.0, actor = %who.actor, "record undone");
        Ok(Undone {
            record: id,
            kind: record.kind,
            by: record.who.actor,
            how,
            seq: last_seq(&self.db)?,
        })
    }

    fn reverse(
        &mut self,
        who: &Who,
        record: &Record,
        undo: &Undo,
        targets: &[Target],
    ) -> Result<UndoneHow, StoreError> {
        let (attribute, value) = effect(record.kind)
            .ok_or_else(|| bad_row("reversing a record")(record.kind.name().to_owned()))?;
        let ids: Vec<LocalId> = undo.before.iter().map(|w| w.message).collect();
        let now = views(&self.db, &ids)?;
        // Only where the gesture changed something, and only where it is
        // not already back as it was.
        let back: Vec<Was> = undo
            .before
            .iter()
            .filter(|w| {
                w.was != value
                    && now
                        .get(&w.message)
                        .is_some_and(|v| v.get(attribute) != w.was)
            })
            .copied()
            .collect();
        let tx = self
            .db
            .transaction()
            .map_err(StoreError::sqlite("starting an undo"))?;
        tx.execute(
            "UPDATE journal SET state = 'undone' WHERE id = ?1",
            params![record.id.0],
        )
        .map_err(StoreError::sqlite("marking a record undone"))?;
        if back.is_empty() {
            tx.commit()
                .map_err(StoreError::sqlite("committing an undo"))?;
            return Ok(UndoneHow::AlreadyAsBefore);
        }
        let messages: Vec<LocalId> = back.iter().map(|w| w.message).collect();
        let targets: Vec<Target> = targets
            .iter()
            .filter(|t| messages.contains(&t.message))
            .copied()
            .collect();
        let own_undo = Undo {
            attribute,
            before: messages
                .iter()
                .map(|m| Was {
                    message: *m,
                    was: now.get(m).is_some_and(|v| v.get(attribute)),
                })
                .collect(),
        };
        next_gesture();
        let new = insert_record(
            &tx,
            who,
            inverse(record.kind),
            &targets,
            &own_undo,
            &Args {
                undoes: Some(record.id),
            },
        )?;
        tx.commit()
            .map_err(StoreError::sqlite("committing an undo"))?;
        hook(Step::GestureRecorded)
            .map_err(|e| StoreError::io("recording an undo", &self.dir, e))?;
        self.apply(new)?;
        Ok(UndoneHow::Reversed(new))
    }

    /// The server's answer to a record sent (Sprint 6's sender; tests now).
    /// Done: what the gesture set becomes the server's state, as the server
    /// now says it. Refused: kept with its words, and readers show the
    /// server's state again. `None` when the record was not out.
    pub fn settle(&mut self, id: RecordId, answer: Settled) -> Result<Option<i64>, StoreError> {
        let (record, _, _) = read_record(&self.db, id)?;
        if !matches!(
            record.state,
            RecordState::Waiting | RecordState::Sending | RecordState::Undone
        ) {
            return Ok(None);
        }
        let tx = self
            .db
            .transaction()
            .map_err(StoreError::sqlite("starting a settle"))?;
        // A record undone while it was out stays undone: its reverse is
        // the one to show.
        let state = |s: RecordState| {
            if record.state == RecordState::Undone {
                RecordState::Undone
            } else {
                s
            }
        };
        match &answer {
            Settled::Done => {
                if let Some((attribute, value)) = effect(record.kind) {
                    for message in &record.messages {
                        set_server(&tx, *message, attribute, value)?;
                    }
                }
                tx.execute(
                    "UPDATE journal SET state = ?2, server_answer = 'OK' WHERE id = ?1",
                    params![id.0, state(RecordState::Done).as_str()],
                )
            }
            Settled::Refused(words) => tx.execute(
                "UPDATE journal SET state = ?2, server_answer = ?3 WHERE id = ?1",
                params![id.0, state(RecordState::Refused).as_str(), words],
            ),
        }
        .map_err(StoreError::sqlite("settling a record"))?;
        for message in &record.messages {
            add_change(&tx, ChangeKind::Settled, Some(*message), Some(id))?;
        }
        tx.commit()
            .map_err(StoreError::sqlite("committing a settle"))?;
        Ok(Some(last_seq(&self.db)?))
    }

    /// A record, as kept.
    pub fn record_of(&self, id: RecordId) -> Result<Option<Record>, StoreError> {
        let exists: Option<i64> = self
            .db
            .query_row("SELECT id FROM journal WHERE id = ?1", params![id.0], |r| {
                r.get(0)
            })
            .optional()
            .map_err(StoreError::sqlite("finding a record"))?;
        match exists {
            Some(_) => read_record(&self.db, id).map(|(r, _, _)| Some(r)),
            None => Ok(None),
        }
    }

    /// The records waiting to be sent, oldest first.
    pub fn waiting(&self) -> Result<Vec<RecordId>, StoreError> {
        let mut statement = self
            .db
            .prepare("SELECT id FROM journal WHERE state = 'waiting' ORDER BY id")
            .map_err(StoreError::sqlite("listing waiting records"))?;
        statement
            .query_map([], |r| Ok(RecordId(r.get(0)?)))
            .and_then(|rows| rows.collect())
            .map_err(StoreError::sqlite("listing waiting records"))
    }

    pub fn view(&self, id: LocalId) -> Result<Option<View>, StoreError> {
        view_of(&self.db, id)
    }

    pub fn changes_since(&self, after: i64, limit: u32) -> Result<Vec<Change>, StoreError> {
        changes_since(&self.db, after, limit)
    }

    pub fn last_seq(&self) -> Result<i64, StoreError> {
        last_seq(&self.db)
    }
}

fn insert_record(
    tx: &Transaction<'_>,
    who: &Who,
    kind: GestureKind,
    targets: &[Target],
    undo: &Undo,
    args: &Args,
) -> Result<RecordId, StoreError> {
    let json = |v: serde_json::Result<String>| {
        v.map_err(|e| StoreError::Sqlite {
            doing: "writing a record's JSON",
            error: rusqlite::Error::ToSqlConversionFailure(Box::new(e)),
        })
    };
    tx.execute(
        "INSERT INTO journal (at, actor, origin, kind, args, targets, undo, state)
         VALUES (?1, ?2, ?3, ?4, ?5, ?6, ?7, 'recorded')",
        params![
            crate::store::now(),
            who.actor.to_string(),
            origin_name(who.origin),
            kind.name(),
            json(serde_json::to_string(args))?,
            json(serde_json::to_string(targets))?,
            json(serde_json::to_string(undo))?,
        ],
    )
    .map_err(StoreError::sqlite("writing a record"))?;
    Ok(RecordId(tx.last_insert_rowid()))
}

fn origin_name(origin: Origin) -> &'static str {
    match origin {
        Origin::Window => "window",
        Origin::Mcp => "mcp",
        Origin::Cli => "cli",
    }
}

fn bad_row(doing: &'static str) -> impl Fn(String) -> StoreError {
    move |what| StoreError::Corrupt { doing, what }
}

fn parse_targets(json: &str) -> Result<Vec<Target>, StoreError> {
    serde_json::from_str(json).map_err(|e| bad_row("reading a record's targets")(e.to_string()))
}

fn read_record(db: &Connection, id: RecordId) -> Result<(Record, Undo, Vec<Target>), StoreError> {
    let row: (
        i64,
        String,
        String,
        String,
        String,
        String,
        String,
        String,
        Option<String>,
    ) = db
        .query_row(
            "SELECT at, actor, origin, kind, args, targets, undo, state, server_answer
             FROM journal WHERE id = ?1",
            params![id.0],
            |r| {
                Ok((
                    r.get(0)?,
                    r.get(1)?,
                    r.get(2)?,
                    r.get(3)?,
                    r.get(4)?,
                    r.get(5)?,
                    r.get(6)?,
                    r.get(7)?,
                    r.get(8)?,
                ))
            },
        )
        .map_err(StoreError::sqlite("reading a record"))?;
    let (at, actor, origin, kind, args, targets, undo, state, server_answer) = row;
    let bad = bad_row("reading a record");
    let actor = Actor::try_from(actor.clone()).map_err(|_| bad(actor))?;
    let origin = match origin.as_str() {
        "window" => Origin::Window,
        "mcp" => Origin::Mcp,
        "cli" => Origin::Cli,
        _ => return Err(bad(origin)),
    };
    let kind = GestureKind::from_name(&kind).ok_or_else(|| bad(kind.clone()))?;
    let state = RecordState::parse(&state).ok_or_else(|| bad(state.clone()))?;
    let args: Args = serde_json::from_str(&args).map_err(|e| bad(e.to_string()))?;
    let undo: Undo = serde_json::from_str(&undo).map_err(|e| bad(e.to_string()))?;
    let targets = parse_targets(&targets)?;
    let record = Record {
        id,
        at,
        who: Who { actor, origin },
        kind,
        messages: targets.iter().map(|t| t.message).collect(),
        state,
        undoes: args.undoes,
        server_answer,
    };
    Ok((record, undo, targets))
}

/// The targets of `messages`, each checked to exist, and how many
/// conversations they make (Gmail's thread, else the message alone).
fn targets(db: &Connection, messages: &[LocalId]) -> Result<(Vec<Target>, usize), GestureError> {
    let mut statement = db
        .prepare_cached("SELECT gm_msgid, gm_thrid FROM messages WHERE id = ?1")
        .map_err(StoreError::sqlite("finding a gesture's messages"))?;
    let mut targets = Vec::with_capacity(messages.len());
    let mut conversations = HashSet::new();
    for id in messages {
        let row: Option<(Option<i64>, Option<i64>)> = statement
            .query_row(params![id.0], |r| Ok((r.get(0)?, r.get(1)?)))
            .optional()
            .map_err(StoreError::sqlite("finding a gesture's messages"))?;
        let Some((gm_msgid, gm_thrid)) = row else {
            return Err(Refusal::NoSuchMessage(*id).into());
        };
        conversations.insert(match gm_thrid {
            Some(thread) => (true, thread),
            None => (false, id.0),
        });
        targets.push(Target {
            message: *id,
            gm_msgid: gm_msgid.map(|g| GmMsgId(g as u64)),
        });
    }
    Ok((targets, conversations.len()))
}

/// Each message's view: the server's state (`\Seen`, `\Inbox`), then every
/// record waiting or out, oldest first.
pub(crate) fn views(
    db: &Connection,
    messages: &[LocalId],
) -> Result<HashMap<LocalId, View>, StoreError> {
    let mut statement = db
        .prepare_cached(
            "SELECT flags, EXISTS (SELECT 1 FROM labels WHERE message = ?1 AND label = ?2)
             FROM messages WHERE id = ?1",
        )
        .map_err(StoreError::sqlite("reading a message's state"))?;
    let mut views = HashMap::with_capacity(messages.len());
    for id in messages {
        let row: Option<(String, bool)> = statement
            .query_row(params![id.0, INBOX], |r| Ok((r.get(0)?, r.get(1)?)))
            .optional()
            .map_err(StoreError::sqlite("reading a message's state"))?;
        if let Some((flags, inbox)) = row {
            let seen = flags.split(' ').any(|f| f == SEEN);
            views.insert(*id, View { seen, inbox });
        }
    }
    let waiting = Waiting::read(db)?;
    for (attribute, values) in [
        (Attribute::Seen, &waiting.seen),
        (Attribute::Inbox, &waiting.inbox),
    ] {
        for (id, value) in values {
            if let Some(view) = views.get_mut(id) {
                view.set(attribute, *value);
            }
        }
    }
    Ok(views)
}

/// What the records waiting or out change of the view: for each message
/// they touch, the value its last one gives, by attribute. Few rows: the
/// search applies them over the server's state.
#[derive(Debug, Default)]
pub(crate) struct Waiting {
    pub(crate) seen: HashMap<LocalId, bool>,
    pub(crate) inbox: HashMap<LocalId, bool>,
}

impl Waiting {
    pub(crate) fn read(db: &Connection) -> Result<Waiting, StoreError> {
        let mut pending = db
            .prepare_cached(
                "SELECT kind, targets FROM journal WHERE state IN ('waiting', 'sending') ORDER BY id",
            )
            .map_err(StoreError::sqlite("reading the waiting records"))?;
        let rows: Vec<(String, String)> = pending
            .query_map([], |r| Ok((r.get(0)?, r.get(1)?)))
            .and_then(|rows| rows.collect())
            .map_err(StoreError::sqlite("reading the waiting records"))?;
        let mut waiting = Waiting::default();
        for (kind, targets) in rows {
            let Some((attribute, value)) = GestureKind::from_name(&kind).and_then(effect) else {
                continue;
            };
            let values = match attribute {
                Attribute::Seen => &mut waiting.seen,
                Attribute::Inbox => &mut waiting.inbox,
            };
            for target in parse_targets(&targets)? {
                values.insert(target.message, value);
            }
        }
        Ok(waiting)
    }
}

pub(crate) fn view_of(db: &Connection, id: LocalId) -> Result<Option<View>, StoreError> {
    Ok(views(db, &[id])?.remove(&id))
}

/// Writes what the server now says of one attribute of a message.
fn set_server(
    tx: &Transaction<'_>,
    message: LocalId,
    attribute: Attribute,
    value: bool,
) -> Result<(), StoreError> {
    let err = StoreError::sqlite("writing the server's state");
    match attribute {
        Attribute::Seen => {
            let flags: String = tx
                .query_row(
                    "SELECT flags FROM messages WHERE id = ?1",
                    params![message.0],
                    |r| r.get(0),
                )
                .map_err(StoreError::sqlite("writing the server's state"))?;
            let mut list: Vec<&str> = flags
                .split(' ')
                .filter(|f| !f.is_empty() && *f != SEEN)
                .collect();
            if value {
                list.push(SEEN);
            }
            tx.execute(
                "UPDATE messages SET flags = ?2 WHERE id = ?1",
                params![message.0, list.join(" ")],
            )
            .map_err(err)?;
        }
        Attribute::Inbox if value => {
            tx.execute(
                "INSERT OR IGNORE INTO labels (message, label) VALUES (?1, ?2)",
                params![message.0, INBOX],
            )
            .map_err(err)?;
        }
        Attribute::Inbox => {
            tx.execute(
                "DELETE FROM labels WHERE message = ?1 AND label = ?2",
                params![message.0, INBOX],
            )
            .map_err(err)?;
        }
    }
    Ok(())
}

fn add_change(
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
