//! What an agent may do, how fast, and the words of a refusal (decision
//! 0005, spike 11): checked here for every agent's record.

use std::collections::{HashMap, VecDeque};
use std::fmt;
use std::time::{Duration, Instant};

use owl_types::{AgentName, AgentsDo, ConversationId, GestureKind, LocalId, code};

use crate::error::StoreError;
use crate::query::Audience;

/// An agent's gesture acts on at most this many conversations (decision
/// 0005).
pub const MAX_CONVERSATIONS: usize = 200;
/// An agent acts on at most this many conversations a minute (decision
/// 0005; counted per conversation, as spike 11 did).
pub const MAX_PER_MINUTE: usize = 600;
const MINUTE: Duration = Duration::from_secs(60);

/// What the account's settings allow agents, and its name for the words.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct Rights<'a> {
    /// The account's name, as the user named it.
    pub account: &'a str,
    /// "Les agents (MCP)": off stops every agent at once.
    pub agents_on: bool,
    pub agents_do: AgentsDo,
    /// What agents read of the account: a conversation set apart for them
    /// is refused to their gestures too (triage.md, section 10).
    pub agents_read: &'a Audience,
}

impl Rights<'_> {
    pub(crate) fn allow(&self, kind: GestureKind) -> Result<(), Refusal> {
        if !self.agents_on {
            return Err(Refusal::AgentsOff);
        }
        let Some(needs) = kind.needs() else {
            return Err(Refusal::NeverForAgents(kind));
        };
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

/// The account's settings as they are at the moment a record is written:
/// the store asks for them inside the record's transaction, so a setting
/// changed before the write (the kill switch first) wins over the one the
/// request was made under. `Rights` itself, for settings that do not
/// change.
pub trait CurrentRights {
    fn with<T>(&self, f: impl FnOnce(&Rights<'_>) -> T) -> T;
}

impl CurrentRights for Rights<'_> {
    fn with<T>(&self, f: impl FnOnce(&Rights<'_>) -> T) -> T {
        f(self)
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
    pub(crate) fn take(
        &mut self,
        agent: &AgentName,
        n: usize,
        now: Instant,
    ) -> Result<(), Refusal> {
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
    /// The user's own kind (the Trash): no right gives it an agent.
    NeverForAgents(GestureKind),
    /// An agent's gesture on a conversation set apart for agents.
    SetApart {
        account: String,
    },
    /// An agent's gesture in an account whose mail agents may not read.
    ClosedToAgents {
        account: String,
    },
    /// A draft's kind asked as a gesture on conversations: drafts have
    /// requests of their own (writing.md, section 12).
    NotAGesture(GestureKind),
    /// An agent's change to a draft it did not prepare.
    NotItsDraft,
    /// An agent's change to its draft once the user edited or opened it
    /// (writing.md, section 7).
    TakenOver,
    NoMessages,
    NoSuchMessage(LocalId),
    NoSuchConversation(ConversationId),
    /// A kind that needs a label, without one.
    NeedsLabel(GestureKind),
    /// A label no gesture of this kind may set or remove: the system's,
    /// Gmail's own folders, hocus-owl's own; or, for `later`, not a day's.
    NotALabel {
        kind: GestureKind,
        label: String,
    },
    /// A label on an account off Gmail: labels are Gmail's (triage.md,
    /// section 10).
    LabelsOffGmail {
        account: String,
    },
    /// `later` without its time.
    NeedsUntil,
    /// `later` to a time already past.
    PastUntil,
    NothingToUndo {
        account: String,
    },
    /// `retry` or `drop` of a record the account's journal does not hold.
    NoSuchRecord {
        record: i64,
        account: String,
    },
    /// `retry` or `drop` of a record that is not refused, or was left.
    NotRefused {
        record: i64,
        dropped: bool,
    },
    /// `trash` in an account whose server has no `\Trash` mailbox: no
    /// Corbeille there (triage.md section 11).
    NoTrash {
        account: String,
    },
    /// `spam` or `not_spam` in an account whose server announces no
    /// `\Junk` mailbox, or moves without UIDPLUS: no Spam there (spam.md,
    /// section 1).
    NoJunk {
        account: String,
    },
}

impl Refusal {
    pub fn code(&self) -> &'static str {
        match self {
            Refusal::AgentsOff => code::AGENTS_OFF,
            Refusal::NotAllowed { .. } => code::NOT_ALLOWED,
            Refusal::TooMany { .. } => code::TOO_MANY,
            Refusal::TooFast => code::TOO_FAST,
            Refusal::NeverForAgents(_) => code::NEVER_FOR_AGENTS,
            Refusal::SetApart { .. } => code::SET_APART,
            Refusal::ClosedToAgents { .. } => code::CLOSED_TO_AGENTS,
            Refusal::NotAGesture(_) => code::NOT_A_GESTURE,
            Refusal::NotItsDraft => code::NOT_ITS_DRAFT,
            Refusal::TakenOver => code::TAKEN_OVER,
            Refusal::NoMessages => code::NO_MESSAGES,
            Refusal::NoSuchMessage(_) => code::NO_SUCH_MESSAGE,
            Refusal::NoSuchConversation(_) => code::NO_SUCH_CONVERSATION,
            Refusal::NeedsLabel(_) => code::NEEDS_LABEL,
            Refusal::NotALabel { .. } => code::NOT_A_LABEL,
            Refusal::LabelsOffGmail { .. } => code::GMAIL_ONLY,
            Refusal::NeedsUntil => code::NEEDS_UNTIL,
            Refusal::PastUntil => code::PAST_UNTIL,
            Refusal::NothingToUndo { .. } => code::NOTHING_TO_UNDO,
            Refusal::NoSuchRecord { .. } => code::NO_SUCH_RECORD,
            Refusal::NotRefused { .. } => code::NOT_REFUSED,
            Refusal::NoTrash { .. } => code::NO_TRASH,
            Refusal::NoJunk { .. } => code::NO_JUNK,
        }
    }
}

impl fmt::Display for Refusal {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            Refusal::AgentsOff => f.write_str(
                "Agents are off: the user turned off \"Les agents (MCP)\" in Hocus Owl's settings.",
            ),
            Refusal::NotAllowed {
                account,
                may,
                needs,
            } => {
                // Section 10's words: the setting named as the window says it.
                let may = match may {
                    AgentsDo::Read => "read only",
                    AgentsDo::Drafts => "read and prepare drafts only",
                    AgentsDo::Tidy => "tidy",
                };
                let needs = match needs {
                    AgentsDo::Read => "reading needs \"Lire seulement\"",
                    AgentsDo::Drafts => "drafts need \"Aussi préparer des brouillons\"",
                    AgentsDo::Tidy => "tidying needs \"Aussi ranger…\"",
                };
                write!(
                    f,
                    "In \"{account}\", the user allows agents to {may}; {needs} in the account's \
                     settings."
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
            Refusal::NeverForAgents(GestureKind::DiscardDraft) => f.write_str(
                "Agents never discard a draft: only the user does, in Hocus Owl's window. No \
                 tool sends, discards or deletes.",
            ),
            Refusal::NeverForAgents(_) => f.write_str(
                "Agents never put mail in the Trash nor take it out: only the user does, in \
                 Hocus Owl's window. No tool deletes or trashes.",
            ),
            Refusal::SetApart { account } => write!(
                f,
                "This conversation is set apart for agents in {account}: it can be neither \
                 read nor tidied."
            ),
            Refusal::ClosedToAgents { account } => write!(
                f,
                "In \"{account}\", the user lets agents read nothing; tidying needs reading."
            ),
            Refusal::NotAGesture(kind) => write!(
                f,
                "\"{}\" acts on a draft, not on conversations: drafts have requests of their own.",
                kind.name()
            ),
            Refusal::NotItsDraft => f.write_str(
                "This draft is not one you prepared: you may change only your own drafts.",
            ),
            Refusal::TakenOver => {
                f.write_str("The user has taken this draft over; create a new one if needed.")
            }
            Refusal::NoMessages => f.write_str("The gesture names no conversation or message."),
            Refusal::NoSuchMessage(id) => {
                write!(f, "There is no message {} in this account.", id.0)
            }
            Refusal::NoSuchConversation(id) => {
                write!(f, "There is no conversation {id} in this account.")
            }
            Refusal::NeedsLabel(kind) => write!(f, "\"{}\" needs a label.", kind.name()),
            Refusal::NotALabel { label, .. } if label.eq_ignore_ascii_case("\\Trash") => {
                f.write_str("\\Trash is not a label agents may set: no tool deletes or trashes.")
            }
            Refusal::NotALabel {
                kind: GestureKind::Later,
                label,
            } => write!(f, "\"{label}\" is not a Plus tard day's label."),
            Refusal::NotALabel { label, .. } => write!(
                f,
                "\"{label}\" is not a label this gesture may set or remove: system labels, \
                 Gmail's own folders and Hocus Owl's own labels are done by other gestures."
            ),
            Refusal::LabelsOffGmail { account } => write!(
                f,
                "Labels exist on Gmail accounts only; {account} is on another server."
            ),
            Refusal::NeedsUntil => f.write_str("\"later\" needs until: when they come back."),
            Refusal::PastUntil => f.write_str("until is in the past."),
            Refusal::NothingToUndo { account } => write!(f, "Nothing to undo in {account}."),
            Refusal::NoSuchRecord { record, account } => {
                write!(f, "There is no gesture {record} in {account}.")
            }
            Refusal::NotRefused {
                record,
                dropped: true,
            } => write!(f, "Gesture {record} was left as the server refused it."),
            Refusal::NotRefused { record, .. } => {
                write!(
                    f,
                    "Gesture {record} was not refused: there is nothing to send again."
                )
            }
            Refusal::NoTrash { account } => write!(
                f,
                "The server of \"{account}\" has no Trash: Hocus Owl puts nothing in a Trash \
                 there, and deletes nothing."
            ),
            Refusal::NoJunk { account } => write!(
                f,
                "The server of \"{account}\" has no Spam mailbox Hocus Owl can move mail to and \
                 from: nothing is reported as spam there."
            ),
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
