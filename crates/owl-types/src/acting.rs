use std::fmt;

use serde::{Deserialize, Serialize};

use crate::{ConversationId, LocalId};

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
/// (a send is the outbox's, made by the window's own request: writing.md,
/// section 6) and none deletes, so an agent's send or delete cannot even
/// be recorded; `Trash`, `Untrash`, `Spam`, `NotSpam` and `DiscardDraft`
/// are the user's own (needs §6.3): no right lets an agent's record hold
/// them
/// ([`GestureKind::needs`]).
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
    /// A draft's version uploaded (writing.md, section 4).
    SaveDraft,
    /// Supprimer: the draft's versions to the server's Trash.
    DiscardDraft,
    Trash,
    Untrash,
    /// Signaler comme spam: to `\Junk` (spam.md, section 4).
    Spam,
    /// Pas un spam: out of `\Junk`, back in the inbox.
    NotSpam,
}

impl GestureKind {
    pub const ALL: [GestureKind; 17] = [
        GestureKind::MarkRead,
        GestureKind::MarkUnread,
        GestureKind::Archive,
        GestureKind::MoveToInbox,
        GestureKind::AddLabel,
        GestureKind::RemoveLabel,
        GestureKind::Later,
        GestureKind::MarkImportant,
        GestureKind::UnmarkImportant,
        GestureKind::CreateDraft,
        GestureKind::UpdateDraft,
        GestureKind::SaveDraft,
        GestureKind::DiscardDraft,
        GestureKind::Trash,
        GestureKind::Untrash,
        GestureKind::Spam,
        GestureKind::NotSpam,
    ];

    /// Its name on the link and in the journal.
    pub fn name(self) -> &'static str {
        match self {
            GestureKind::MarkRead => "mark_read",
            GestureKind::MarkUnread => "mark_unread",
            GestureKind::Archive => "archive",
            GestureKind::MoveToInbox => "move_to_inbox",
            GestureKind::AddLabel => "add_label",
            GestureKind::RemoveLabel => "remove_label",
            GestureKind::Later => "later",
            GestureKind::MarkImportant => "mark_important",
            GestureKind::UnmarkImportant => "unmark_important",
            GestureKind::CreateDraft => "create_draft",
            GestureKind::UpdateDraft => "update_draft",
            GestureKind::SaveDraft => "save_draft",
            GestureKind::DiscardDraft => "discard_draft",
            GestureKind::Trash => "trash",
            GestureKind::Untrash => "untrash",
            GestureKind::Spam => "spam",
            GestureKind::NotSpam => "not_spam",
        }
    }

    pub fn from_name(name: &str) -> Option<GestureKind> {
        GestureKind::ALL.into_iter().find(|k| k.name() == name)
    }

    /// The right an agent needs for it; `None` for the user's own kinds,
    /// which no right gives an agent.
    pub fn needs(self) -> Option<AgentsDo> {
        match self {
            GestureKind::CreateDraft | GestureKind::UpdateDraft | GestureKind::SaveDraft => {
                Some(AgentsDo::Drafts)
            }
            GestureKind::MarkRead
            | GestureKind::MarkUnread
            | GestureKind::Archive
            | GestureKind::MoveToInbox
            | GestureKind::AddLabel
            | GestureKind::RemoveLabel
            | GestureKind::Later
            | GestureKind::MarkImportant
            | GestureKind::UnmarkImportant => Some(AgentsDo::Tidy),
            GestureKind::Trash
            | GestureKind::Untrash
            | GestureKind::Spam
            | GestureKind::NotSpam
            | GestureKind::DiscardDraft => None,
        }
    }

    /// A draft's record: it names a draft, not messages.
    pub fn names_a_draft(self) -> bool {
        matches!(
            self,
            GestureKind::CreateDraft
                | GestureKind::UpdateDraft
                | GestureKind::SaveDraft
                | GestureKind::DiscardDraft
        )
    }
}

/// A change asked for, in one account: a batch is one gesture, and one
/// undo (foundations.md, section 6). It names conversations, as the phone
/// acts (SYNC-34), or, as Sprint 2's link did, messages by their local
/// ids; the background process records the messages each kind touches.
/// Fields a kind does not use are left out on the link, so a client that
/// sends none of them keeps the protocol's number.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct Gesture {
    pub kind: GestureKind,
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub messages: Vec<LocalId>,
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub conversations: Vec<ConversationId>,
    /// `later`: when they come back, seconds since the epoch, UTC.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub until: Option<i64>,
    /// `add_label`, `remove_label`: the label. `later`: the day's label,
    /// and `mark_important`, `unmark_important`: the mark's, both named by
    /// the background process from the account's settings.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub label: Option<String>,
}

impl Gesture {
    /// `kind` on conversations.
    pub fn on(kind: GestureKind, conversations: Vec<ConversationId>) -> Gesture {
        Gesture {
            kind,
            messages: Vec::new(),
            conversations,
            until: None,
            label: None,
        }
    }

    /// `kind` on messages.
    pub fn on_messages(kind: GestureKind, messages: Vec<LocalId>) -> Gesture {
        Gesture {
            kind,
            messages,
            conversations: Vec::new(),
            until: None,
            label: None,
        }
    }

    pub fn with_label(mut self, label: &str) -> Gesture {
        self.label = Some(label.to_owned());
        self
    }

    pub fn until(mut self, until: i64) -> Gesture {
        self.until = Some(until);
        self
    }
}

/// The names Plus tard's day labels take (triage.md, section 8): one per
/// day, in the account's language at first use, both recognised, with the
/// server's hierarchy delimiter (`/` on Gmail, often `.` elsewhere).
pub const LATER_LABELS: [&str; 2] = ["Plus tard", "Later"];

/// The names the agents' mark takes on Gmail (triage.md, section 9), in
/// the account's language at first use, in [`LATER_LABELS`]' order. On a
/// plain server the mark is the keyword [`IMPORTANT_KEYWORD`].
pub const IMPORTANT_LABELS: [&str; 2] = ["Marqué important", "Marked important"];

/// The names a plain server's archive folder is found by, after its
/// `\Archive` (triage.md, section 2); the last is the one the first
/// Ranger creates when there is none.
pub const ARCHIVE_NAMES: [&str; 2] = ["Archive", "Archives"];

/// The mark on a plain server (RFC 8457).
pub const IMPORTANT_KEYWORD: &str = "$Important";

/// The day a Plus tard label names, `YYYY-MM-DD`; `None` for any other
/// label.
pub fn later_day(label: &str) -> Option<&str> {
    LATER_LABELS.iter().find_map(|prefix| {
        let rest = label.strip_prefix(prefix)?;
        let day = rest.strip_prefix('/').or_else(|| rest.strip_prefix('.'))?;
        let b = day.as_bytes();
        let digits = |r: std::ops::Range<usize>| b[r].iter().all(u8::is_ascii_digit);
        (b.len() == 10
            && b[4] == b'-'
            && b[7] == b'-'
            && digits(0..4)
            && digits(5..7)
            && digits(8..10))
        .then_some(day)
    })
}

/// A Plus tard label or folder by the name the journal gives it, with `/`
/// whatever the server's delimiter (`Plus tard.2026-12-03` is
/// `Plus tard/2026-12-03`): a plain server's folder and the gesture's label
/// then compare equal. `None` for any other name.
pub fn later_label(name: &str) -> Option<String> {
    let day = later_day(name)?;
    Some(format!("{}/{day}", later_root(name)?))
}

/// A Plus tard label's or folder's root (`Plus tard`), before its day.
pub fn later_root(name: &str) -> Option<&str> {
    let day = later_day(name)?;
    Some(&name[..name.len() - day.len() - 1])
}

/// An agent's name, as its MCP server was started with (`--agent NAME`).
#[derive(Debug, Clone, PartialEq, Eq, Hash, Serialize, Deserialize)]
#[serde(try_from = "String", into = "String")]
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

impl TryFrom<String> for AgentName {
    type Error = InvalidAgentName;

    fn try_from(name: String) -> Result<Self, Self::Error> {
        AgentName::new(&name)
    }
}

impl From<AgentName> for String {
    fn from(name: AgentName) -> String {
        name.0
    }
}

impl fmt::Display for AgentName {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.write_str(&self.0)
    }
}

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
    /// The Plus tard clock bringing mail back (triage.md, section 8).
    Later,
    /// A send's end: its draft's versions to the Trash (writing.md,
    /// section 6).
    Send,
}

/// A record's life (triage.md, section 3): `recorded` → `waiting`
/// (readers show it, not yet sent) → `sending` → `done`; or `checking`;
/// or `refused`; or `cancelled`; or `undone`. The store keeps it as text,
/// the link's `gesture` event says it.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum RecordState {
    Recorded,
    /// Shown here, not sent yet: offline, signed out, limited, or next.
    Waiting,
    Sending,
    /// Sent without an answer seen: the server is read before anything
    /// is sent again.
    Checking,
    Done,
    /// Some messages refused, in the server's words.
    Refused,
    /// Undone before it was sent: nothing reached the server.
    Cancelled,
    /// A later record put it back.
    Undone,
}

impl RecordState {
    pub const ALL: [RecordState; 8] = [
        RecordState::Recorded,
        RecordState::Waiting,
        RecordState::Sending,
        RecordState::Checking,
        RecordState::Done,
        RecordState::Refused,
        RecordState::Cancelled,
        RecordState::Undone,
    ];

    pub fn as_str(self) -> &'static str {
        match self {
            RecordState::Recorded => "recorded",
            RecordState::Waiting => "waiting",
            RecordState::Sending => "sending",
            RecordState::Checking => "checking",
            RecordState::Done => "done",
            RecordState::Refused => "refused",
            RecordState::Cancelled => "cancelled",
            RecordState::Undone => "undone",
        }
    }

    pub fn parse(s: &str) -> Option<RecordState> {
        RecordState::ALL
            .into_iter()
            .find(|state| state.as_str() == s)
    }

    /// Out to the server, or maybe: what an undo must reverse rather than
    /// cancel, and what only the server's answer settles.
    pub fn out(self) -> bool {
        matches!(self, RecordState::Sending | RecordState::Checking)
    }
}
