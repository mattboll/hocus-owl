//! The shared vocabulary of hocus-owl, no I/O: account ids, message
//! identities, gestures, rights and who acts (foundations.md, section 1).

pub mod address;
pub mod apart;
pub mod code;
pub mod fold;
pub mod invitation;
pub mod subject;
pub mod utf7;
pub mod wall;
pub mod wire;

mod account;
mod acting;
mod conversation;
mod drafts;
mod message;
mod words;

pub use account::{AccountId, InvalidAccountId, same_identity, slug};
pub use acting::{
    ARCHIVE_NAMES, Actor, AgentName, AgentsDo, AgentsRead, Gesture, GestureKind, IMPORTANT_KEYWORD,
    IMPORTANT_LABELS, InvalidAgentName, LATER_LABELS, Origin, RecordState, later_day, later_label,
    later_root,
};
pub use conversation::{ConversationId, InvalidConversationId, ThreadId};
pub use drafts::{
    DraftId, DraftMode, DraftState, HOLD, LeftOut, Limits, OutboxId, OutboxState, ReplyWhy,
    SENT_NAMES, SendTrouble, SentCopy, SentCopyBy, VersionState, Written, sent_name_rank,
};
pub use message::{BlobHash, GmMsgId, LocalId, MessageIdentity, Uid, UidValidity};
pub use wire::{Wire, WireCounts};
pub use words::{Reason, Words};

/// The name people read (opening.md, section 1): the window's title, the
/// tray's, the notifications', the MCP server's. Everything a person
/// types or a machine keeps says `hocus-owl`: the command, the programs,
/// the folders, the keyring's attribute, the unit, the window's app id.
pub const NAME: &str = "Hocus Owl";
