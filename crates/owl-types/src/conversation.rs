use std::fmt;

use serde::{Deserialize, Serialize};

use crate::LocalId;

/// A conversation's row in its account's store.
#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord, Hash)]
pub struct ThreadId(pub i64);

/// A conversation, or a message not in one yet (off Gmail, before the sync
/// threads it): what the window and the tools name when they act, as the
/// phone does (SYNC-34). On the link, as its `Display` writes it.
#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord, Hash, Serialize, Deserialize)]
#[serde(try_from = "String", into = "String")]
pub enum ConversationId {
    Thread(ThreadId),
    Message(LocalId),
}

impl ConversationId {
    /// One signed number for both: a conversation's id, or minus a lone
    /// message's (the store's `coalesce(thread, -id)`).
    pub fn from_key(key: i64) -> ConversationId {
        if key > 0 {
            ConversationId::Thread(ThreadId(key))
        } else {
            ConversationId::Message(LocalId(-key))
        }
    }

    pub fn key(self) -> i64 {
        match self {
            ConversationId::Thread(ThreadId(id)) => id,
            ConversationId::Message(LocalId(id)) => -id,
        }
    }

    /// As [`ConversationId`]'s `Display` writes it: `t1832`, or `m4512`
    /// for a message not in a conversation yet.
    pub fn parse(text: &str) -> Option<ConversationId> {
        let (kind, number) = text.split_at_checked(1)?;
        let number: i64 = number.parse().ok().filter(|n| *n > 0)?;
        match kind {
            "t" => Some(ConversationId::Thread(ThreadId(number))),
            "m" => Some(ConversationId::Message(LocalId(number))),
            _ => None,
        }
    }
}

impl fmt::Display for ConversationId {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            ConversationId::Thread(ThreadId(id)) => write!(f, "t{id}"),
            ConversationId::Message(LocalId(id)) => write!(f, "m{id}"),
        }
    }
}

/// Text that names no conversation.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct InvalidConversationId(pub String);

impl fmt::Display for InvalidConversationId {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        write!(
            f,
            "`{}` is not a conversation's id: `t` or `m` and a number",
            self.0
        )
    }
}

impl std::error::Error for InvalidConversationId {}

impl TryFrom<String> for ConversationId {
    type Error = InvalidConversationId;

    fn try_from(text: String) -> Result<Self, Self::Error> {
        ConversationId::parse(&text).ok_or(InvalidConversationId(text))
    }
}

impl From<ConversationId> for String {
    fn from(id: ConversationId) -> String {
        id.to_string()
    }
}
