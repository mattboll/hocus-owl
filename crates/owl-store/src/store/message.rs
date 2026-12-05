//! What the store is given: a message as the sync found it, its parts,
//! and what became of it.

use owl_facts::Facts;
use owl_types::{GmMsgId, LocalId, Uid};

use crate::apart::Apart;

/// Where the message's date shown comes from (SYNC-90).
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq)]
pub enum DateSource {
    Header,
    #[default]
    Internal,
    Guessed,
}

impl DateSource {
    pub(crate) fn as_str(self) -> &'static str {
        match self {
            DateSource::Header => "header",
            DateSource::Internal => "internal",
            DateSource::Guessed => "guessed",
        }
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum AddressRole {
    From,
    Sender,
    ReplyTo,
    To,
    Cc,
    Bcc,
}

impl AddressRole {
    pub(super) fn as_str(self) -> &'static str {
        match self {
            AddressRole::From => "from",
            AddressRole::Sender => "sender",
            AddressRole::ReplyTo => "reply_to",
            AddressRole::To => "to",
            AddressRole::Cc => "cc",
            AddressRole::Bcc => "bcc",
        }
    }
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Address {
    pub role: AddressRole,
    pub name: Option<String>,
    pub address: String,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct NewAttachment {
    /// The MIME part's number, `2.1`.
    pub part: String,
    pub name: Option<String>,
    pub mime_type: String,
    pub size: u64,
}

/// A fetch-log row, written once the blob is durable and before the
/// message's rows (spike 8): its blob survives a crash in between.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Fetch {
    pub mailbox: String,
    pub uidvalidity: u32,
    pub uid: u32,
    /// The local day the bytes count against, `YYYY-MM-DD`.
    pub day: String,
}

/// What of a message the store is given.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Content<'a> {
    /// The whole message, exactly as the server sent it (CONT-29).
    Full(&'a [u8]),
    /// Its headers only (the copy's first phase): no blob until
    /// [`Store::complete`]. `size` is the server's RFC822.SIZE.
    Headers { size: u64 },
}

impl Default for Content<'_> {
    fn default() -> Self {
        Content::Full(&[])
    }
}

impl Content<'_> {
    pub(crate) fn size(&self) -> u64 {
        match self {
            Content::Full(raw) => raw.len() as u64,
            Content::Headers { size } => *size,
        }
    }

    pub(super) fn as_str(&self) -> &'static str {
        match self {
            Content::Full(_) => "full",
            Content::Headers { .. } => "headers",
        }
    }
}

/// Whether the parser read the message. One it could not read is kept all
/// the same, with what IMAP said of it (copy.md, section 8).
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq)]
pub enum Parsed {
    #[default]
    Ok,
    Failed,
}

impl Parsed {
    pub(crate) fn as_str(self) -> &'static str {
        match self {
            Parsed::Ok => "ok",
            Parsed::Failed => "failed",
        }
    }
}

/// A message to store, as the sync found it.
#[derive(Debug, Clone, Default)]
pub struct NewMessage<'a> {
    pub content: Content<'a>,
    pub gm_msgid: Option<GmMsgId>,
    pub gm_thrid: Option<u64>,
    /// Seconds since the epoch, UTC.
    pub internal_date: i64,
    pub date: Option<i64>,
    pub date_source: DateSource,
    pub message_id: Option<String>,
    pub in_reply_to: Option<String>,
    /// References' and In-Reply-To's ids, in their order (CONT-49).
    pub references: Vec<String>,
    pub subject: String,
    /// The sender as lists show it.
    pub sender: String,
    pub flags: Vec<String>,
    pub locations: Vec<Uid>,
    pub labels: Vec<String>,
    pub addresses: Vec<Address>,
    pub attachments: Vec<NewAttachment>,
    /// The text a reader sees, and only it: what is hidden is never
    /// indexed (spike 11). Deciding it is the caller's.
    pub visible_text: String,
    /// `visible_text` as set-apart's rules folded it, when the caller has
    /// it: the index takes its words from it ([`crate::index_form`])
    /// rather than folding the text again. `None`: the store folds it.
    pub visible_folded: Option<String>,
    /// Characters a reader does not see, left out of `visible_text`.
    pub hidden_chars: u64,
    /// The parser's damage flags, by name.
    pub damage: Vec<String>,
    /// The charset guessed for a part that named none (CONT-42).
    pub charset_guess: Option<String>,
    pub parsed: Parsed,
    /// Only with [`Content::Full`].
    pub fetch: Option<Fetch>,
    /// The set-apart check's verdict, committed with the index entry: the
    /// caller's, by `owl-apart`. Left at its default, the message is
    /// never checked, and set apart for agents until it is.
    pub apart: Apart,
    /// What a row says of it (owl-facts), committed with the index entry
    /// under the rules' version. `None`: not worked out, left to the
    /// rescan.
    pub facts: Option<Facts>,
}

/// What became of a message given to [`Store::put`].
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Put {
    Stored(LocalId),
    /// Already here (same Gmail id, or same place on the server): stored
    /// once (SYNC-10); only places it was not known at are added.
    Known(LocalId),
}

impl Put {
    pub fn id(self) -> LocalId {
        match self {
            Put::Stored(id) | Put::Known(id) => id,
        }
    }
}
