//! What an agent may do, how fast, and the words of a refusal (decision
//! 0005, spike 11): checked here for every agent's record.

use std::collections::{HashMap, VecDeque};
use std::fmt;
use std::time::{Duration, Instant};

use owl_types::{AgentName, AgentsDo, GestureKind, LocalId};

use crate::error::StoreError;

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
}

impl Rights<'_> {
    pub(super) fn allow(&self, kind: GestureKind) -> Result<(), Refusal> {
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
    pub(super) fn take(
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
