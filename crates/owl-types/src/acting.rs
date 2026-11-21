use std::fmt;

use serde::{Deserialize, Serialize};

/// What the user's agents may read in an account (decision 0005).
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, Serialize, Deserialize)]
#[serde(rename_all = "kebab-case")]
pub enum AgentsRead {
    All,
    /// Everything but the mails set apart (S33), whose sender and date only
    /// they see.
    AllButSetApart,
    Nothing,
}

/// What the user's agents may do in an account (decision 0005). Each
/// right includes the ones before it, hence the order.
#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord, Hash, Serialize, Deserialize)]
#[serde(rename_all = "kebab-case")]
pub enum AgentsDo {
    /// Read only.
    Read,
    /// Also write drafts.
    Drafts,
    /// Also tidy: read state, archive, labels, later, important.
    Tidy,
}

/// The changes a person or an agent can ask for (decision 0005). None sends
/// and none deletes, so an agent's send or delete cannot even be recorded.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum GestureKind {
    MarkRead,
    MarkUnread,
    Archive,
    MoveToInbox,
    AddLabel,
    RemoveLabel,
    Later,
    MarkImportant,
    UnmarkImportant,
    CreateDraft,
    UpdateDraft,
}

impl GestureKind {
    /// The right an agent needs for it.
    pub fn needs(self) -> AgentsDo {
        match self {
            GestureKind::CreateDraft | GestureKind::UpdateDraft => AgentsDo::Drafts,
            GestureKind::MarkRead
            | GestureKind::MarkUnread
            | GestureKind::Archive
            | GestureKind::MoveToInbox
            | GestureKind::AddLabel
            | GestureKind::RemoveLabel
            | GestureKind::Later
            | GestureKind::MarkImportant
            | GestureKind::UnmarkImportant => AgentsDo::Tidy,
        }
    }
}

/// An agent's name, as its MCP server was started with (`--agent NAME`).
#[derive(Debug, Clone, PartialEq, Eq, Hash)]
pub struct AgentName(String);

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct InvalidAgentName(pub String);

impl fmt::Display for InvalidAgentName {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        write!(
            f,
            "`{}` is not an agent's name: letters, digits, `-`, `_` and `.`, at most 64",
            self.0
        )
    }
}

impl std::error::Error for InvalidAgentName {}

impl AgentName {
    pub fn new(name: &str) -> Result<AgentName, InvalidAgentName> {
        let ok = !name.is_empty()
            && name.len() <= 64
            && name
                .chars()
                .all(|c| c.is_alphanumeric() || matches!(c, '-' | '_' | '.'));
        if ok {
            Ok(AgentName(name.to_owned()))
        } else {
            Err(InvalidAgentName(name.to_owned()))
        }
    }

    pub fn as_str(&self) -> &str {
        &self.0
    }
}

/// Who asked for a change: the journal names them, and undo says whose
/// gesture it undid.
#[derive(Debug, Clone, PartialEq, Eq, Hash, Serialize, Deserialize)]
#[serde(try_from = "String", into = "String")]
pub enum Actor {
    User,
    Agent(AgentName),
}

impl fmt::Display for Actor {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            Actor::User => f.write_str("user"),
            Actor::Agent(name) => write!(f, "agent:{}", name.0),
        }
    }
}

impl TryFrom<String> for Actor {
    type Error = InvalidAgentName;

    fn try_from(s: String) -> Result<Self, Self::Error> {
        match s.strip_prefix("agent:") {
            Some(name) => AgentName::new(name).map(Actor::Agent),
            None if s == "user" => Ok(Actor::User),
            None => Err(InvalidAgentName(s)),
        }
    }
}

impl From<Actor> for String {
    fn from(actor: Actor) -> String {
        actor.to_string()
    }
}

/// Where a change was asked from.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum Origin {
    Window,
    Mcp,
    Cli,
}
