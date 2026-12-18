//! The journal of gestures (foundations.md, section 6; triage.md, sections
//! 2, 3 and 13): every change a person or an agent asks for is a record,
//! committed before anything happens, with its own undo. Readers show the
//! server's state with the records not yet done applied over it; the
//! store's tables keep only what the server said (section 3, rule 9).
//!
//! Spike 11's journal, reread: an entry carrying its own undo, and Annuler
//! naming whoever made the gesture, hold and are kept. What changed: the
//! record is written before the change, not after; undo restores deltas
//! (only what the gesture changed, and only where), never whole states,
//! so what the phone changed since is kept; an undo is itself a record;
//! agents' rights and limits are checked here, for every agent's record,
//! with the spike's words and its minute window per agent.
//!
//! A gesture names conversations, as the phone acts (SYNC-34); its record
//! holds the messages each kind touches, by stable identity, each with the
//! attributes it changes as they were ([`Target`]). Sending is the
//! sender's (`owl-sync`): it takes a record out ([`Store::begin`]), decides
//! an undo from the server's state itself, and writes each target's
//! outcome and the server's answers back ([`Store::settle_answered`]).
//! [`Store::decide`] and [`Store::settle`] say the same rules for the
//! store's own tests.

use std::collections::BTreeSet;
use std::fmt;
use std::time::Instant;

pub use owl_types::RecordState;
use owl_types::{
    Actor, DraftId, Gesture, GestureKind, IMPORTANT_LABELS, LATER_LABELS, LocalId, Origin,
    later_day,
};
use rusqlite::{Connection, OptionalExtension, Transaction, params};
use serde::{Deserialize, Serialize};

use crate::error::StoreError;
use crate::faults::{Step, hook, next_gesture};
use crate::query::{Audience, apart_among};
use crate::store::Store;

mod erase;
mod feed;
mod later;
mod refused;
mod rights;
mod send;
mod sending;
mod targets;
mod view;

pub use erase::{EraseError, Erased, Kept, TrashedAndGone};
pub use feed::{Change, ChangeKind, Moved};
pub(crate) use feed::{
    add_change, add_draft_change, add_outbox_change, changes_since, feed_floor, last_seq,
    moved_since,
};
pub use later::{LATE_AFTER, Later, Marks, Tick};
pub(crate) use later::{back_by_key, later_by_key, mark_elsewhere, marks_of};
pub use rights::{
    CurrentRights, GestureError, MAX_CONVERSATIONS, MAX_PER_MINUTE, Pace, Refusal, Rights,
};
pub use send::{Outcome, Requeued, TargetResult};
pub use sending::{Answer, Answered, Place};
pub use targets::{Attribute, Before, Target, TargetState};
pub use view::{Pending, Refused, View};
pub(crate) use view::{
    Waiting, not_done, refused_conversations, view_of, views, views_and_refused,
};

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

impl Who {
    /// The user, in the window.
    pub fn user() -> Who {
        Who {
            actor: Actor::User,
            origin: Origin::Window,
        }
    }
}

/// Whether Annuler may pick a record: not an opening's read, nor a Plus
/// tard return (section 5).
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(crate) enum Undoable {
    Yes,
    No,
}

/// How a record comes: a gesture, or the window opening a conversation
/// (from Spam: `spam`), a read Annuler skips.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum Made {
    Gesture,
    Opening { spam: bool },
}

/// The gesture that puts back what `kind` changed.
fn inverse(kind: GestureKind) -> GestureKind {
    match kind {
        GestureKind::MarkRead => GestureKind::MarkUnread,
        GestureKind::MarkUnread => GestureKind::MarkRead,
        GestureKind::Archive | GestureKind::Later => GestureKind::MoveToInbox,
        GestureKind::MoveToInbox => GestureKind::Archive,
        GestureKind::AddLabel => GestureKind::RemoveLabel,
        GestureKind::RemoveLabel => GestureKind::AddLabel,
        GestureKind::MarkImportant => GestureKind::UnmarkImportant,
        GestureKind::UnmarkImportant => GestureKind::MarkImportant,
        GestureKind::Trash => GestureKind::Untrash,
        GestureKind::Untrash => GestureKind::Trash,
        GestureKind::Spam => GestureKind::NotSpam,
        GestureKind::NotSpam => GestureKind::Spam,
        // An agent's draft undone is removed (writing.md, section 7); a
        // discard undone uploads the draft again (section 4).
        GestureKind::CreateDraft => GestureKind::DiscardDraft,
        GestureKind::DiscardDraft => GestureKind::SaveDraft,
        // Never undone: the editor has its own undo.
        other @ (GestureKind::UpdateDraft | GestureKind::SaveDraft) => other,
    }
}

/// What a gesture did to conversations, in the words Annuler says.
fn words(kind: GestureKind) -> &'static str {
    match kind {
        GestureKind::MarkRead => "marked as read",
        GestureKind::MarkUnread => "marked as unread",
        GestureKind::Archive => "read and archived",
        GestureKind::MoveToInbox => "put back in the inbox",
        GestureKind::AddLabel => "labelled",
        GestureKind::RemoveLabel => "unlabelled",
        GestureKind::Later => "set for later",
        GestureKind::MarkImportant => "marked as important",
        GestureKind::UnmarkImportant => "marked as not important",
        // A draft's: "Undone: a draft prepared by secretaire".
        GestureKind::CreateDraft => "prepared",
        GestureKind::UpdateDraft => "changed",
        GestureKind::SaveDraft => "saved",
        GestureKind::DiscardDraft => "discarded",
        GestureKind::Trash => "put in the Trash",
        GestureKind::Untrash => "taken out of the Trash",
        GestureKind::Spam => "reported as spam",
        GestureKind::NotSpam => "put back in the inbox from Spam",
    }
}

/// A record's arguments.
#[derive(Debug, Clone, Default, PartialEq, Eq, Serialize, Deserialize)]
struct Args {
    /// The record this one undoes. Annuler never picks it: the next
    /// Annuler goes further back, never redoes.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    undoes: Option<RecordId>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    until: Option<i64>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    label: Option<String>,
    /// The conversations it named, as the gesture's answer counts them.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    conversations: Option<usize>,
    /// A refused record the user left ("Laisser"): it ends refused, and
    /// readers show the server's state again (section 4).
    #[serde(default, skip_serializing_if = "std::ops::Not::not")]
    dropped: bool,
    /// A draft's record: the draft it names (writing.md, section 11).
    #[serde(default, skip_serializing_if = "Option::is_none")]
    draft: Option<DraftId>,
    /// An upload of a draft in step with its base: it reads Drafts and
    /// appends nothing (writing.md section 4, #283). Set by its SQL.
    #[serde(default, skip_serializing_if = "std::ops::Not::not")]
    in_step: bool,
}

/// A record, as kept.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Record {
    pub id: RecordId,
    /// Seconds since the epoch, UTC.
    pub at: i64,
    pub who: Who,
    pub kind: GestureKind,
    /// Its targets' messages, in order.
    pub messages: Vec<LocalId>,
    pub targets: Vec<Target>,
    pub state: RecordState,
    pub undoable: bool,
    pub undoes: Option<RecordId>,
    /// `later`: when they come back, seconds since the epoch, UTC.
    pub until: Option<i64>,
    pub label: Option<String>,
    /// Sprint 2's answer column, kept.
    pub server_answer: Option<String>,
    /// A refusal, in the server's words.
    pub words: Option<String>,
    /// The conversations it named when it was recorded.
    pub conversations: usize,
    /// Refused, and left so by the user: no longer shown.
    pub dropped: bool,
    /// A draft's record: the draft it names; it has no targets.
    pub draft: Option<DraftId>,
}

impl Record {
    /// Its targets in `state`.
    pub fn count(&self, state: TargetState) -> usize {
        self.targets.iter().filter(|t| t.state == state).count()
    }
}

/// A gesture recorded and shown: its record, the change feed's `seq`
/// readers wake on, and what it touches (MCP's answer).
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct Recorded {
    pub id: RecordId,
    pub seq: i64,
    pub conversations: usize,
    pub messages: usize,
}

/// What an undo did.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Undone {
    /// The record undone, and who had made it.
    pub record: RecordId,
    pub kind: GestureKind,
    pub by: Actor,
    /// The conversations it named.
    pub conversations: usize,
    pub how: UndoneHow,
    pub seq: i64,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum UndoneHow {
    /// It was still waiting: nothing reaches the server.
    Cancelled,
    /// It was sent, or is on its way: a new record puts back what it
    /// changed.
    Reversed(RecordId),
    /// It was sent, and everything it changed is already back as it was.
    AlreadyAsBefore,
}

/// "Undone: 4 conversations read and archived by secretaire": what was
/// undone, so nothing is undone blind (section 5).
impl fmt::Display for Undone {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        if self.kind.names_a_draft() {
            write!(f, "Undone: a draft {}", words(self.kind))?;
        } else {
            let n = self.conversations;
            let many = if n == 1 { "" } else { "s" };
            write!(f, "Undone: {n} conversation{many} {}", words(self.kind))?;
        }
        match &self.by {
            Actor::User => Ok(()),
            Actor::Agent(name) => write!(f, " by {name}"),
        }
    }
}

impl Store {
    /// Records a gesture, then shows it: two commits, so a kill between
    /// leaves a `recorded` record the next start applies, once. An agent's
    /// gesture is checked against the account's settings as they are when
    /// it is written, in the record's own transaction (its "do" right, set
    /// apart, the user's own kinds), and against `pace`: a setting changed
    /// before the write, the kill switch first, wins over the request's. A
    /// refused one is not recorded.
    pub fn record<R: CurrentRights>(
        &mut self,
        who: &Who,
        gesture: &Gesture,
        rights: &R,
        pace: &mut Pace,
        now: Instant,
    ) -> Result<Recorded, GestureError> {
        self.record_as(who, gesture, rights, pace, now, Made::Gesture)
    }

    /// Opening a conversation marks it read (section 2): the user's, from
    /// the window, a record Annuler skips ("Non lu" is its inverse). It
    /// also ends the conversation's "kept at the top" and "revenu". Opened
    /// from Spam (`spam`), its mail in Spam is marked read, and only that
    /// (spam.md, section 3); elsewhere its mail out of Spam.
    pub fn record_opening(
        &mut self,
        conversation: owl_types::ConversationId,
        spam: bool,
    ) -> Result<Recorded, GestureError> {
        // The user's own gesture: no agent's right is checked.
        const UNCHECKED: Audience = Audience::User;
        self.end_marks_on_opening(conversation)?;
        let rights = Rights {
            account: "",
            agents_on: false,
            agents_do: owl_types::AgentsDo::Read,
            agents_read: &UNCHECKED,
        };
        self.record_as(
            &Who::user(),
            &Gesture::on(GestureKind::MarkRead, vec![conversation]),
            &rights,
            &mut Pace::new(),
            Instant::now(),
            Made::Opening { spam },
        )
    }

    fn record_as<R: CurrentRights>(
        &mut self,
        who: &Who,
        gesture: &Gesture,
        rights: &R,
        pace: &mut Pace,
        now: Instant,
        made: Made,
    ) -> Result<Recorded, GestureError> {
        let (undoable, spam) = match made {
            Made::Gesture => (Undoable::Yes, false),
            Made::Opening { spam } => (Undoable::No, spam),
        };
        let kind = gesture.kind;
        if kind.names_a_draft() {
            return Err(Refusal::NotAGesture(kind).into());
        }
        let tx = self
            .db
            .transaction()
            .map_err(StoreError::sqlite("starting a record"))?;
        let (mut args, members, conversations) = rights.with(|rights| {
            if let Actor::Agent(_) = who.actor {
                rights.allow(kind)?;
            }
            let args = fields(&tx, gesture)?;
            if kind == GestureKind::Trash && !has_trash(&tx)? {
                return Err(GestureError::from(Refusal::NoTrash {
                    account: rights.account.to_owned(),
                }));
            }
            if matches!(kind, GestureKind::Spam | GestureKind::NotSpam) && !has_junk(&tx)? {
                return Err(GestureError::from(Refusal::NoJunk {
                    account: rights.account.to_owned(),
                }));
            }
            if gesture.messages.is_empty() && gesture.conversations.is_empty() {
                return Err(GestureError::from(Refusal::NoMessages));
            }
            let ids = match targets::named(&tx, &gesture.messages, &gesture.conversations)? {
                Ok(ids) => ids,
                Err(targets::Missing::Message(id)) => {
                    return Err(Refusal::NoSuchMessage(id).into());
                }
                Err(targets::Missing::Conversation(c)) => {
                    return Err(Refusal::NoSuchConversation(c).into());
                }
            };
            let members = targets::snapshot(&tx, &ids)?;
            let conversations: BTreeSet<i64> = members.iter().map(|m| m.conversation).collect();
            if let Actor::Agent(name) = &who.actor {
                if conversations.len() > MAX_CONVERSATIONS {
                    return Err(Refusal::TooMany {
                        conversations: conversations.len(),
                    }
                    .into());
                }
                refuse_apart(&tx, rights, &conversations)?;
                pace.take(name, conversations.len(), now)?;
            }
            Ok((args, members, conversations))
        })?;
        args.conversations = Some(conversations.len());
        let label = args.label.as_deref();
        // Lu and Non lu act on Spam's mail for the user only: opened from
        // Spam, or on conversations wholly there (spam.md, section 3). An
        // agent's never touch a spam.
        let spam = matches!(who.actor, Actor::User)
            && matches!(kind, GestureKind::MarkRead | GestureKind::MarkUnread)
            && (spam
                || (!members.iter().any(targets::Member::live)
                    && members.iter().any(targets::Member::in_spam)));
        let targets = targets::select(&tx, kind, targets::Fields { label, spam }, &members)?;
        if let (Some(label), false) = (label, targets.is_empty()) {
            claim(&tx, kind, label)?;
        }
        next_gesture();
        let id = insert_record(&tx, who, kind, &args, undoable)?;
        targets::insert_targets(&tx, id, &targets)?;
        if let (GestureKind::Later, Some(until), Some(label)) = (kind, args.until, label) {
            later::keep(&tx, id, until, label, &conversations)?;
        }
        if kind == GestureKind::MarkUnread {
            let in_inbox: BTreeSet<i64> = members
                .iter()
                .filter(|m| m.inbox)
                .map(|m| m.conversation)
                .collect();
            later::keep_on_top(&tx, &in_inbox, crate::store::now())?;
        }
        if matches!(
            kind,
            GestureKind::Archive | GestureKind::Later | GestureKind::Trash | GestureKind::Spam
        ) {
            // Out of the inbox: "kept at the top" and "revenu" end there.
            later::drop_marks(&tx, &conversations)?;
        }
        tx.commit()
            .map_err(StoreError::sqlite("committing a record"))?;
        tracing::info!(
            record = id.0,
            kind = kind.name(),
            actor = %who.actor,
            conversations = conversations.len(),
            messages = targets.len(),
            "gesture recorded"
        );
        hook(Step::GestureRecorded)
            .map_err(|e| StoreError::io("recording a gesture", &self.dir, e))?;
        let seq = self.apply(id)?;
        Ok(Recorded {
            id,
            seq,
            conversations: conversations.len(),
            messages: targets.len(),
        })
    }

    /// Shows a `recorded` record: `waiting`, or `done` at once when it
    /// touches nothing, and its messages in the change feed. A record
    /// already past `recorded` is left: nothing twice.
    pub(crate) fn apply(&mut self, id: RecordId) -> Result<i64, StoreError> {
        let tx = self
            .db
            .transaction()
            .map_err(StoreError::sqlite("starting to apply a record"))?;
        // A draft's record always has something to send: its draft.
        let applied = tx
            .execute(
                "UPDATE journal SET state = CASE
                     WHEN EXISTS (SELECT 1 FROM journal_targets WHERE record = ?1)
                       OR json_extract(args, '$.draft') IS NOT NULL THEN 'waiting'
                     ELSE 'done' END
                 WHERE id = ?1 AND state = 'recorded'",
                params![id.0],
            )
            .map_err(StoreError::sqlite("applying a record"))?;
        if applied > 0
            && let Some(draft) = draft_of(&tx, id)?
        {
            add_draft_change(&tx, ChangeKind::Draft, draft, Some(id))?;
        } else if applied > 0 {
            let messages = target_messages(&tx, id)?;
            for message in &messages {
                add_change(&tx, ChangeKind::Gesture, Some(*message), Some(id))?;
            }
            // One that changed nothing is still news: its answer, its toast.
            if messages.is_empty() {
                add_change(&tx, ChangeKind::Gesture, None, Some(id))?;
            }
        }
        tx.commit()
            .map_err(StoreError::sqlite("committing a record's application"))?;
        last_seq(&self.db)
    }

    /// After a crash: every record left `recorded` is applied, once; every
    /// record left `sending` is `checking`: the server is read before
    /// anything is sent again (S30).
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
        let checking = self
            .db
            .execute(
                "UPDATE journal SET state = 'checking' WHERE state = 'sending'",
                [],
            )
            .map_err(StoreError::sqlite("checking the records left out"))?;
        if checking > 0 {
            tracing::info!(
                records = checking,
                "records left out after a stop: checking"
            );
        }
        Ok(ids.len() as u64)
    }

    /// Annuler: undoes the account's last record not undone, whoever made
    /// it, skipping openings and returns. A record still waiting is
    /// cancelled; one sent, or on its way, is reversed by a new record
    /// that puts back, as deltas, only what it changed and only where it
    /// changed it, so what changed since is kept. An agent's is checked as
    /// its gestures are, in the undo's own transaction.
    pub fn undo<R: CurrentRights>(
        &mut self,
        who: &Who,
        rights: &R,
    ) -> Result<Undone, GestureError> {
        self.undo_one(who, rights, None)
    }

    /// Annuler on one record named (a notification's, daily-use.md section
    /// 1.4), not the latest: undone as [`Store::undo`] undoes, when it is
    /// still one Annuler may pick; else nothing to undo.
    pub fn undo_record<R: CurrentRights>(
        &mut self,
        who: &Who,
        rights: &R,
        record: RecordId,
    ) -> Result<Undone, GestureError> {
        self.undo_one(who, rights, Some(record))
    }

    fn undo_one<R: CurrentRights>(
        &mut self,
        who: &Who,
        rights: &R,
        named: Option<RecordId>,
    ) -> Result<Undone, GestureError> {
        let tx = self
            .db
            .transaction()
            .map_err(StoreError::sqlite("starting an undo"))?;
        let last: Option<i64> = tx
            .query_row(
                "SELECT j.id FROM journal j
                 WHERE j.state IN ('recorded', 'waiting', 'sending', 'checking', 'done',
                                   'refused')
                   AND j.undoable = 1
                   AND json_extract(j.args, '$.undoes') IS NULL
                   AND NOT EXISTS (SELECT 1 FROM journal r
                                   WHERE json_extract(r.args, '$.undoes') = j.id
                                     AND r.state <> 'cancelled')
                   AND (?1 IS NULL OR j.id = ?1)
                 ORDER BY j.id DESC LIMIT 1",
                params![named.map(|r| r.0)],
                |r| r.get(0),
            )
            .optional()
            .map_err(StoreError::sqlite("finding the last record"))?;
        let record = rights.with(|rights| {
            if matches!(who.actor, Actor::Agent(_)) && !rights.agents_on {
                return Err(GestureError::from(Refusal::AgentsOff));
            }
            let Some(id) = last.map(RecordId) else {
                return Err(GestureError::from(Refusal::NothingToUndo {
                    account: rights.account.to_owned(),
                }));
            };
            let record = read_record(&tx, id)?;
            if let Actor::Agent(_) = who.actor {
                rights.allow(record.kind)?;
                // An agent's draft undone is a discard: the user's alone.
                rights.allow(inverse(record.kind))?;
                let members = targets::snapshot(&tx, &record.messages)?;
                let conversations = members.iter().map(|m| m.conversation).collect();
                refuse_apart(&tx, rights, &conversations)?;
            }
            Ok(record)
        })?;
        if record.kind == GestureKind::MarkUnread {
            // Its "kept at the top" goes with it, as the mockup's undo does.
            let conversations = targets::snapshot(&tx, &record.messages)?
                .iter()
                .map(|m| m.conversation)
                .collect();
            later::end_on_top(&tx, &conversations)?;
        }
        let how = match record.state {
            _ if record.kind.names_a_draft() => {
                let (how, new) = crate::drafts::undo(tx, who, &record)?;
                if let Some(new) = new {
                    hook(Step::GestureRecorded)
                        .map_err(|e| StoreError::io("recording an undo", &self.dir, e))?;
                    self.apply(new)?;
                }
                how
            }
            RecordState::Recorded | RecordState::Waiting => {
                cancel(&tx, record.id)?;
                tx.commit()
                    .map_err(StoreError::sqlite("committing a cancel"))?;
                UndoneHow::Cancelled
            }
            _ => {
                let how = reverse(tx, who, &record)?;
                if let UndoneHow::Reversed(new) = how {
                    hook(Step::GestureRecorded)
                        .map_err(|e| StoreError::io("recording an undo", &self.dir, e))?;
                    self.apply(new)?;
                }
                how
            }
        };
        tracing::info!(record = record.id.0, actor = %who.actor, "record undone");
        Ok(Undone {
            record: record.id,
            kind: record.kind,
            by: record.who.actor,
            conversations: record.conversations,
            how,
            seq: last_seq(&self.db)?,
        })
    }

    /// "Tout couper" (the kill switch): every agent's record not yet sent
    /// is cancelled (triage.md, section 3). Those out finish: what reached
    /// the server is the server's.
    pub fn cancel_agents(&mut self) -> Result<Vec<RecordId>, StoreError> {
        let tx = self
            .db
            .transaction()
            .map_err(StoreError::sqlite("starting to cancel agents' records"))?;
        let ids = cancel_agents(&tx)?;
        tx.commit()
            .map_err(StoreError::sqlite("committing agents' records cancelled"))?;
        Ok(ids)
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
            Some(_) => read_record(&self.db, id).map(Some),
            None => Ok(None),
        }
    }

    pub fn view(&self, id: LocalId) -> Result<Option<View>, StoreError> {
        view_of(&self.db, id)
    }

    pub fn changes_since(&self, after: i64, limit: u32) -> Result<Vec<Change>, StoreError> {
        changes_since(&self.db, after, limit)
    }

    /// The records the change feed names after `after`, each once, in the
    /// order of their first change there: whose state may have moved.
    pub fn records_changed_since(&self, after: i64) -> Result<Vec<RecordId>, StoreError> {
        let mut statement = self
            .db
            .prepare_cached(
                "SELECT journal FROM changes WHERE seq > ?1 AND journal IS NOT NULL
                 GROUP BY journal ORDER BY min(seq)",
            )
            .map_err(StoreError::sqlite("reading the records changed"))?;
        statement
            .query_map(params![after], |r| Ok(RecordId(r.get(0)?)))
            .and_then(|rows| rows.collect())
            .map_err(StoreError::sqlite("reading the records changed"))
    }

    /// An opening ends the conversation's local marks (section 2): "kept
    /// at the top" (Non lu), "revenu" and "de retour dans la boîte" alike,
    /// `on_top_since` and `back_at` cleared, so its row shows none of
    /// them. The row of marks goes, but for one put back elsewhere (S15),
    /// which keeps its `back_elsewhere` flag and nothing else.
    fn end_marks_on_opening(
        &mut self,
        conversation: owl_types::ConversationId,
    ) -> Result<(), StoreError> {
        let err = StoreError::sqlite;
        let tx = self
            .db
            .transaction()
            .map_err(err("starting to end a conversation's marks"))?;
        if let Some((gm, root)) = crate::apart::stable_identity(&tx, conversation)? {
            tx.execute(
                "UPDATE conversation_marks
                 SET on_top_since = NULL, back_at = NULL, back_planned = NULL, back_late = 0
                 WHERE gm_thrid = ?1 OR root = ?2",
                params![gm, root],
            )
            .map_err(err("ending a conversation's marks"))?;
            tx.execute(
                "DELETE FROM conversation_marks
                 WHERE (gm_thrid = ?1 OR root = ?2) AND back_elsewhere = 0",
                params![gm, root],
            )
            .map_err(err("ending a conversation's marks"))?;
        }
        tx.commit()
            .map_err(err("committing a conversation's marks"))
    }

    pub fn last_seq(&self) -> Result<i64, StoreError> {
        last_seq(&self.db)
    }

    /// What the feed's entries after `after` moved, together.
    pub fn moved_since(&self, after: i64) -> Result<Moved, StoreError> {
        moved_since(&self.db, after)
    }
}

/// The arguments a kind needs, checked (section 10's refusals): a label
/// no gesture may set or remove (the system's, Gmail's own folders,
/// hocus-owl's own), a Plus tard without its time or to a time past.
fn fields(db: &Connection, gesture: &Gesture) -> Result<Args, GestureError> {
    let kind = gesture.kind;
    let label = || {
        gesture
            .label
            .as_deref()
            .map(str::trim)
            .filter(|l| !l.is_empty())
            .ok_or(Refusal::NeedsLabel(kind))
    };
    let not_a_label = |label: &str| Refusal::NotALabel {
        kind,
        label: label.to_owned(),
    };
    let mut args = Args::default();
    match kind {
        GestureKind::Later => {
            let until = gesture.until.ok_or(Refusal::NeedsUntil)?;
            if until <= crate::store::now() {
                return Err(Refusal::PastUntil.into());
            }
            let label = label()?;
            if later_day(label).is_none() {
                return Err(not_a_label(label).into());
            }
            args.until = Some(until);
            args.label = Some(label.to_owned());
        }
        GestureKind::AddLabel | GestureKind::RemoveLabel => {
            let label = label()?;
            // Whatever its name, the Trash is refused in the Trash's words.
            if names_the_trash(db, label)? {
                return Err(not_a_label("\\Trash").into());
            }
            if system_label(label) || gmail_s_own(db, label)? || hocus_owl_s_own(db, label)? {
                return Err(not_a_label(label).into());
            }
            args.label = Some(label.to_owned());
        }
        GestureKind::MarkImportant | GestureKind::UnmarkImportant => {
            let label = label()?;
            if system_label(label) {
                return Err(not_a_label(label).into());
            }
            args.label = Some(label.to_owned());
        }
        _ => {}
    }
    Ok(args)
}

/// Whether the server has Spam for the user's two gestures (spam.md,
/// section 1): a `\Junk` mailbox, as the copy listed it, and UIDPLUS (or
/// not said otherwise yet). A folder merely named "Spam" is not one.
pub(crate) fn has_junk(db: &Connection) -> Result<bool, StoreError> {
    let junk: bool = db
        .query_row(
            "SELECT EXISTS (SELECT 1 FROM mailboxes WHERE special_use = '\\Junk')",
            [],
            |r| r.get(0),
        )
        .map_err(StoreError::sqlite("finding Spam"))?;
    Ok(junk && crate::lists::server_moves(db)?)
}

/// Whether the server has a `\Trash` mailbox, as the copy listed it:
/// without one, no Corbeille (section 11).
pub(crate) fn has_trash(db: &Connection) -> Result<bool, StoreError> {
    db.query_row(
        "SELECT EXISTS (SELECT 1 FROM mailboxes WHERE special_use = '\\Trash')",
        [],
        |r| r.get(0),
    )
    .map_err(StoreError::sqlite("finding the Trash"))
}

/// A label or folder hocus-owl created (Plus tard's days, the mark, the
/// archive folder).
fn own_label(db: &Connection, label: &str) -> Result<bool, StoreError> {
    db.query_row(
        "SELECT EXISTS (SELECT 1 FROM own_labels WHERE name = ?1)",
        params![label],
        |r| r.get(0),
    )
    .map_err(StoreError::sqlite("reading Hocus Owl's own labels"))
}

/// The label a Plus tard or a mark sets, kept among hocus-owl's own the
/// first time a record sets it (triage.md, section 13): the mark's always
/// (no gesture but the mark's sets or removes it), a day's only when the
/// server knows no such label yet, since hocus-owl may one day remove the
/// days it created (section 12, "Safety"). A keyword (`$Important`) is no
/// label to own.
fn claim(tx: &Transaction<'_>, kind: GestureKind, label: &str) -> Result<(), StoreError> {
    let err = StoreError::sqlite("keeping Hocus Owl's own labels");
    let owned = match kind {
        GestureKind::Later => "later",
        GestureKind::MarkImportant if !label.starts_with('$') => "mark",
        _ => return Ok(()),
    };
    if owned == "later" {
        let known: bool = tx
            .query_row(
                "SELECT EXISTS (SELECT 1 FROM labels WHERE label = ?1)
                     OR EXISTS (SELECT 1 FROM mailboxes WHERE name = ?1)",
                params![label],
                |r| r.get(0),
            )
            .map_err(err)?;
        if known {
            return Ok(());
        }
    }
    tx.execute(
        "INSERT OR IGNORE INTO own_labels (name, kind, created_at) VALUES (?1, ?2, ?3)",
        params![label, owned, crate::store::now()],
    )
    .map(|_| ())
    .map_err(StoreError::sqlite("keeping Hocus Owl's own labels"))
}

/// The undo of a record sent or on its way, written in `tx`: for each
/// target it changed (or may have, while it is out), the attributes still
/// as it set them, put back. A record done or refused is `undone` now; one
/// out stays as it is until the server answers it, then ends `undone` (its
/// undo exists). The sender decides the undo again from the server's state
/// before sending it. The new record is to apply.
fn reverse(tx: Transaction<'_>, who: &Who, record: &Record) -> Result<UndoneHow, StoreError> {
    let out = record.state.out();
    let candidates: Vec<&Target> = record
        .targets
        .iter()
        .filter(|t| t.state == TargetState::Done || (out && t.state == TargetState::Waiting))
        .collect();
    let ids: Vec<LocalId> = candidates.iter().map(|t| t.message).collect();
    let members = targets::snapshot(&tx, &ids)?;
    let back: Vec<Target> = candidates
        .iter()
        .filter_map(|t| {
            let m = members.iter().find(|m| m.id == t.message)?;
            let before: Before = t
                .before
                .iter()
                .filter(|(attribute, was)| m.get(attribute) == !**was)
                .map(|(attribute, was)| (attribute.clone(), !*was))
                .collect();
            Target::waiting(t.message, t.gm_msgid, before)
        })
        .collect();
    if !out {
        set_state(&tx, record.id, RecordState::Undone)?;
        // Its readers and its followers hear of it: a refused record's
        // intent, shown till now, is not any more.
        for message in &record.messages {
            add_change(&tx, ChangeKind::Settled, Some(*message), Some(record.id))?;
        }
        if back.is_empty() {
            tx.commit()
                .map_err(StoreError::sqlite("committing an undo"))?;
            return Ok(UndoneHow::AlreadyAsBefore);
        }
    }
    next_gesture();
    let conversations: BTreeSet<i64> = back
        .iter()
        .filter_map(|t| members.iter().find(|m| m.id == t.message))
        .map(|m| m.conversation)
        .collect();
    let args = Args {
        undoes: Some(record.id),
        conversations: Some(conversations.len()),
        ..Args::default()
    };
    let new = insert_record(&tx, who, inverse(record.kind), &args, Undoable::Yes)?;
    targets::insert_targets(&tx, new, &back)?;
    tx.commit()
        .map_err(StoreError::sqlite("committing an undo"))?;
    Ok(UndoneHow::Reversed(new))
}

/// A label no gesture sets or removes as a label: the system's (`\Inbox`,
/// `\Trash`…) and Gmail's own folders.
fn system_label(label: &str) -> bool {
    label.starts_with('\\')
        || label.starts_with("[Gmail]")
        || label.starts_with("[Google Mail]")
        || label.eq_ignore_ascii_case("INBOX")
}

/// Names Gmail keeps for its own labels, which a user's label cannot take
/// (in English; the account's own language is read from its folders).
const GMAIL_RESERVED: [&str; 14] = [
    "Inbox",
    "Sent",
    "Sent Mail",
    "Draft",
    "Drafts",
    "Important",
    "Starred",
    "Spam",
    "Junk",
    "All Mail",
    "Chats",
    "Snoozed",
    "Scheduled",
    "Outbox",
];

/// The leaf of a folder's name: `Corbeille` of `[Gmail]/Corbeille`.
fn leaf(name: &str) -> &str {
    name.rsplit(['/', '.']).next().unwrap_or(name)
}

/// The special-use folders' names (`[Gmail]/Corbeille`…), with `role`
/// only when given.
pub(crate) fn special_names(
    db: &Connection,
    role: Option<&str>,
) -> Result<Vec<String>, StoreError> {
    let err = StoreError::sqlite("reading the special folders");
    let mut statement = db
        .prepare_cached(
            "SELECT name FROM mailboxes
             WHERE special_use IS NOT NULL AND (?1 IS NULL OR special_use = ?1)
             ORDER BY name",
        )
        .map_err(err)?;
    statement
        .query_map(params![role], |r| r.get(0))
        .and_then(|rows| rows.collect())
        .map_err(StoreError::sqlite("reading the special folders"))
}

/// Whether `label` names the Trash, in any of the ways it can be written:
/// `\Trash`, the account's Trash folder or its leaf (`Corbeille`), or
/// English's names for it.
fn names_the_trash(db: &Connection, label: &str) -> Result<bool, StoreError> {
    if ["\\Trash", "Trash", "Bin"]
        .iter()
        .any(|t| label.eq_ignore_ascii_case(t))
    {
        return Ok(true);
    }
    Ok(special_names(db, Some("\\Trash"))?
        .iter()
        .any(|name| label == name || label.eq_ignore_ascii_case(leaf(name))))
}

/// Whether `label` is one of Gmail's own: a name it reserves, or the leaf
/// of one of the account's special folders (`Tous les messages`).
fn gmail_s_own(db: &Connection, label: &str) -> Result<bool, StoreError> {
    if GMAIL_RESERVED.iter().any(|r| label.eq_ignore_ascii_case(r)) {
        return Ok(true);
    }
    Ok(special_names(db, None)?
        .iter()
        .any(|name| label.eq_ignore_ascii_case(leaf(name))))
}

/// Whether `label` is hocus-owl's own: one it created, a Plus tard day or
/// root, the agents' mark in either language. Other gestures set those.
fn hocus_owl_s_own(db: &Connection, label: &str) -> Result<bool, StoreError> {
    let later = LATER_LABELS.iter().any(|root| {
        label == *root
            || label
                .strip_prefix(root)
                .is_some_and(|rest| rest.starts_with(['/', '.']))
    });
    Ok(later || IMPORTANT_LABELS.contains(&label) || own_label(db, label)?)
}

/// Refuses an agent's gesture on a conversation set apart for agents, or in
/// an account whose mail they may not read (section 10).
pub(crate) fn refuse_apart(
    db: &Connection,
    rights: &Rights<'_>,
    conversations: &BTreeSet<i64>,
) -> Result<(), GestureError> {
    if matches!(
        rights.agents_read,
        Audience::Agent {
            read: owl_types::AgentsRead::Nothing,
            ..
        }
    ) {
        return Err(Refusal::ClosedToAgents {
            account: rights.account.to_owned(),
        }
        .into());
    }
    let keys: Vec<i64> = conversations.iter().copied().collect();
    if !apart_among(db, rights.agents_read, &keys)?.is_empty() {
        return Err(Refusal::SetApart {
            account: rights.account.to_owned(),
        }
        .into());
    }
    Ok(())
}

/// Every agent's record not yet sent, cancelled in `tx`.
pub(crate) fn cancel_agents(tx: &Transaction<'_>) -> Result<Vec<RecordId>, StoreError> {
    let ids: Vec<RecordId> = tx
        .prepare(
            "SELECT id FROM journal
             WHERE actor LIKE 'agent:%' AND state IN ('recorded', 'waiting')
             ORDER BY id",
        )
        .and_then(|mut s| s.query_map([], |r| Ok(RecordId(r.get(0)?)))?.collect())
        .map_err(StoreError::sqlite("listing agents' records"))?;
    for id in &ids {
        cancel(tx, *id)?;
    }
    if !ids.is_empty() {
        tracing::info!(
            records = ids.len(),
            "agents cut off: their waiting records cancelled"
        );
    }
    Ok(ids)
}

/// A record still waiting, cancelled: nothing of it reaches the server,
/// and readers show its messages, or its draft, as they were.
pub(crate) fn cancel(tx: &Transaction<'_>, id: RecordId) -> Result<(), StoreError> {
    let cancelled = tx
        .execute(
            "UPDATE journal SET state = 'cancelled'
             WHERE id = ?1 AND state IN ('recorded', 'waiting')",
            params![id.0],
        )
        .map_err(StoreError::sqlite("cancelling a record"))?;
    if cancelled > 0 {
        for message in target_messages(tx, id)? {
            add_change(tx, ChangeKind::Cancelled, Some(message), Some(id))?;
        }
        if let Some(draft) = draft_of(tx, id)? {
            crate::drafts::cancelled(tx, id, draft)?;
        }
    }
    Ok(())
}

/// The draft a draft's record names.
pub(crate) fn draft_of(db: &Connection, id: RecordId) -> Result<Option<DraftId>, StoreError> {
    db.query_row(
        "SELECT json_extract(args, '$.draft') FROM journal WHERE id = ?1",
        params![id.0],
        |r| r.get::<_, Option<i64>>(0),
    )
    .map(|d| d.map(DraftId))
    .map_err(StoreError::sqlite("reading a record's draft"))
}

pub(crate) fn set_state(
    tx: &Transaction<'_>,
    id: RecordId,
    state: RecordState,
) -> Result<(), StoreError> {
    tx.execute(
        "UPDATE journal SET state = ?2 WHERE id = ?1",
        params![id.0, state.as_str()],
    )
    .map(|_| ())
    .map_err(StoreError::sqlite("writing a record's state"))
}

fn target_messages(db: &Connection, id: RecordId) -> Result<Vec<LocalId>, StoreError> {
    let mut statement = db
        .prepare_cached("SELECT message FROM journal_targets WHERE record = ?1 ORDER BY message")
        .map_err(StoreError::sqlite("reading a record's targets"))?;
    statement
        .query_map(params![id.0], |r| r.get(0).map(LocalId))
        .and_then(|rows| rows.collect())
        .map_err(StoreError::sqlite("reading a record's targets"))
}

/// A draft's record, `recorded`: to apply once committed. `undoes` names
/// the record it undoes.
pub(crate) fn insert_draft_record(
    tx: &Transaction<'_>,
    who: &Who,
    kind: GestureKind,
    draft: DraftId,
    undoes: Option<RecordId>,
    undoable: Undoable,
) -> Result<RecordId, StoreError> {
    let args = Args {
        draft: Some(draft),
        undoes,
        conversations: Some(0),
        ..Args::default()
    };
    insert_record(tx, who, kind, &args, undoable)
}

fn insert_record(
    tx: &Transaction<'_>,
    who: &Who,
    kind: GestureKind,
    args: &Args,
    undoable: Undoable,
) -> Result<RecordId, StoreError> {
    let args = serde_json::to_string(args).map_err(|e| StoreError::Sqlite {
        doing: "writing a record's JSON",
        error: rusqlite::Error::ToSqlConversionFailure(Box::new(e)),
    })?;
    // Since 0007 a record's targets are rows (`journal_targets`); the JSON
    // columns hold Sprint 2's.
    tx.execute(
        "INSERT INTO journal (at, actor, origin, kind, args, targets, undo, state, undoable)
         VALUES (?1, ?2, ?3, ?4, ?5, '[]', '{}', 'recorded', ?6)",
        params![
            crate::store::now(),
            who.actor.to_string(),
            origin_name(who.origin),
            kind.name(),
            args,
            undoable == Undoable::Yes,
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
        Origin::Later => "later",
        Origin::Send => "send",
    }
}

fn bad_row(doing: &'static str) -> impl Fn(String) -> StoreError {
    move |what| StoreError::Corrupt { doing, what }
}

fn read_record(db: &Connection, id: RecordId) -> Result<Record, StoreError> {
    type Row = (
        i64,
        String,
        String,
        String,
        String,
        String,
        bool,
        Option<String>,
        Option<String>,
    );
    let row: Row = db
        .query_row(
            "SELECT at, actor, origin, kind, args, state, undoable, server_answer, words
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
    let (at, actor, origin, kind, args, state, undoable, server_answer, words) = row;
    let bad = bad_row("reading a record");
    let actor = Actor::try_from(actor.clone()).map_err(|_| bad(actor))?;
    let origin = match origin.as_str() {
        "window" => Origin::Window,
        "mcp" => Origin::Mcp,
        "cli" => Origin::Cli,
        "later" => Origin::Later,
        "send" => Origin::Send,
        _ => return Err(bad(origin)),
    };
    let kind = GestureKind::from_name(&kind).ok_or_else(|| bad(kind.clone()))?;
    let state = RecordState::parse(&state).ok_or_else(|| bad(state.clone()))?;
    let args: Args = serde_json::from_str(&args).map_err(|e| bad(e.to_string()))?;
    let targets = targets::read_targets(db, id)?;
    let conversations = match args.conversations {
        Some(n) => n,
        // Sprint 2's records: the conversations of their messages.
        None => {
            db.query_row(
                "SELECT count(DISTINCT coalesce(m.thread, -t.message))
                 FROM journal_targets t LEFT JOIN messages m ON m.id = t.message
                 WHERE t.record = ?1",
                params![id.0],
                |r| r.get::<_, i64>(0),
            )
            .map_err(StoreError::sqlite("counting a record's conversations"))? as usize
        }
    };
    Ok(Record {
        id,
        at,
        who: Who { actor, origin },
        kind,
        messages: targets.iter().map(|t| t.message).collect(),
        targets,
        state,
        undoable,
        undoes: args.undoes,
        until: args.until,
        label: args.label,
        server_answer,
        words,
        conversations,
        dropped: args.dropped,
        draft: args.draft,
    })
}
