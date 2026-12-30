//! Drafts and the outbox on the link (writing.md, section 12): the
//! composer's requests' answers, and the `draft` and `outbox` events.

use owl_types::{
    AccountId, ConversationId, DraftMode, DraftState, LeftOut, LocalId, OutboxState, ReplyWhy,
    SentCopy,
};
use serde::{Deserialize, Serialize};

use crate::reading::Person;

/// What a draft's request writes of it: the whole of it, as the composer
/// has it.
#[derive(Debug, Clone, Default, PartialEq, Eq, Serialize, Deserialize)]
pub struct DraftFieldsLine {
    #[serde(default)]
    pub to: Vec<Person>,
    #[serde(default)]
    pub cc: Vec<Person>,
    /// In the envelope only, never in a header.
    #[serde(default)]
    pub bcc: Vec<Person>,
    #[serde(default)]
    pub subject: String,
    #[serde(default)]
    pub text: String,
    /// The From address's signature goes under the text as a block
    /// (richer-writing.md section 2.6); `false` once the user left it out
    /// of this mail.
    #[serde(default, skip_serializing_if = "std::ops::Not::not")]
    pub signed: bool,
    /// The text's formats as JSON (owl_compose::rich, richer-writing.md
    /// section 4.6); none in plain text ("Texte brut").
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub formats: Option<String>,
}

/// A file of a draft, its bytes in the store.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct DraftFile {
    /// For `draft_detach`.
    pub id: i64,
    /// As the user sees it.
    pub name: String,
    #[serde(rename = "type")]
    pub mime_type: String,
    pub size: u64,
}

/// `draft_open`'s answer: the draft as kept, created or found.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct DraftAnswer {
    pub draft: i64,
    /// A new draft; `false` when the conversation's, or the one named, was
    /// opened again.
    pub created: bool,
    pub mode: DraftMode,
    pub state: DraftState,
    /// The account's address, with its display name.
    pub from: Person,
    #[serde(flatten)]
    pub fields: DraftFieldsLine,
    #[serde(default)]
    pub attachments: Vec<DraftFile>,
    /// A reply's or a forward's conversation.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub conversation: Option<ConversationId>,
    /// The message answered or forwarded: the composer's folded quote is
    /// read from it.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub answered: Option<LocalId>,
    /// When it was last saved, UTC (RFC 3339).
    pub saved_at: String,
    /// What the `mailto:` link it was opened on asked and did not get, by
    /// kind (daily-use.md, section 6.1): the composer says it.
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub left_out: Vec<LeftOut>,
    /// A reply's lines, as it is made: why it goes where it goes
    /// (writing.md, section 3). Not kept: a draft opened again has none.
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub why: Vec<ReplyWhy>,
    /// The From address's signature as its plain part carries it: the
    /// composer's block under the text while `signed` (richer-writing.md
    /// section 2.6).
    #[serde(default, skip_serializing_if = "String::is_empty")]
    pub signature: String,
    /// A reply's or a forward's: the offered address the message answered
    /// was written to, De's "reçu ici" (richer-writing.md section 3.2).
    /// Not kept, as `why`.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub received: Option<String>,
}

/// `draft_save`'s, `draft_detach`'s and `draft_close`'s answer: the draft
/// as committed.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct DraftSavedAnswer {
    pub draft: i64,
    pub state: DraftState,
    /// UTC (RFC 3339).
    pub saved_at: String,
}

/// The user's answer to a draft changed elsewhere (writing.md section 4).
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum DraftChoice {
    /// "Garder celle-ci": ours goes, the other to the Trash.
    KeepMine,
    /// "Garder l'autre version": it becomes the draft.
    KeepTheirs,
    /// "Garder les deux": ours goes as a second draft.
    KeepBoth,
    /// "Le garder en brouillon": a draft gone elsewhere goes again.
    KeepGone,
    /// "Le laisser": it ends here; its versions stay.
    LeaveGone,
}

/// `draft_discard`'s answer: its record, which Annuler undoes.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct DiscardAnswer {
    pub journal: i64,
}

/// `send`'s answer: the outbox's entry, held.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct SendAnswer {
    pub entry: i64,
    pub state: OutboxState,
    /// The undo delay, during which Annuler cancels it.
    pub hold_ms: u64,
}

/// `unsubscribe`'s answer: the record, held `hold_ms`.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct UnsubscribeAnswer {
    pub record: i64,
    /// `one_click` or `mail`.
    pub way: String,
    /// The fold's title, else the sender: what the toast names.
    pub title: String,
    /// By mail: the address it goes to.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub to: Option<String>,
    /// By mail: the outbox's entry, which Annuler cancels.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub entry: Option<i64>,
    pub hold_ms: u64,
}

/// What the outbox's bar asks of an entry.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum OutboxAction {
    /// Annuler, during the hold.
    Cancel,
    /// Renvoyer: the same bytes, back in the queue.
    Resend,
    /// Garder en brouillon.
    KeepAsDraft,
    /// Rouvrir en brouillon, after a refusal.
    Reopen,
}

/// `outbox`'s answer: the entry as it now is.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct OutboxAnswer {
    pub entry: i64,
    pub state: OutboxState,
}

/// A draft changed: saved, attached to, opened, closed, discarded,
/// brought back, sent. To the account's subscribers.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct DraftEvent {
    pub account: AccountId,
    pub draft: i64,
    pub state: DraftState,
    /// UTC (RFC 3339): "Enregistré ici, 8:52".
    pub saved_at: String,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub words: Option<String>,
    /// Why it waits here rather than on the server: the composer's foot.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub kept_here: Option<KeptHere>,
    /// When the version written elsewhere it shows was saved, UTC (RFC
    /// 3339): the conflict's other side, or the one taken. The composer
    /// reads it from the store.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub elsewhere_at: Option<String>,
}

/// Why a draft waits here rather than on the server (writing.md section
/// 4).
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum KeptHere {
    /// "Gardé ici : <Gmail> est plein".
    Quota,
    /// "Gardé ici ; ira sur Gmail demain".
    Day,
}

/// An outbox entry moved: the bar and Boîte d'envoi. To the account's
/// subscribers.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct OutboxEvent {
    pub account: AccountId,
    pub entry: i64,
    pub draft: i64,
    pub state: OutboxState,
    /// Held: the undo delay, from this event.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub hold_ms: Option<u64>,
    /// The server's words: a refusal, a deferral, a copy refused.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub words: Option<String>,
    /// Where its copy in Envoyés stands (opening.md section 3.2): a plain
    /// server's still owed (`pending`, `appending`) means nothing can be
    /// looked for, so an uncertain send asks at once.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub sent_copy: Option<SentCopy>,
    /// The address it went from.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub from: Option<String>,
    /// Sent: the From of its copy in Envoyés, another than `from` when
    /// Gmail replaced an address it does not send from (richer-writing.md
    /// section 3.1).
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub copy_from: Option<String>,
}

/// An agent's attachment for `create_draft` and `update_draft` (writing.md,
/// section 7): a file it gave, staged first by `draft_attach_bytes`, or an
/// attachment of the account's mail by its id. Never a path.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(untagged)]
pub enum AgentAttachment {
    Staged { staged: u64 },
    Mail { attachment: i64 },
}

/// `draft_attach_bytes`' answer: the file staged so far.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
pub struct StagedAnswer {
    pub staged: u64,
    /// Its bytes so far.
    pub size: u64,
}

/// `create_draft`'s and `update_draft`'s answer, as the agent reads it.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct AgentDraftAnswer {
    /// Such as "d41".
    pub draft: String,
    /// Its journal record.
    pub journal: i64,
    pub state: owl_types::RecordState,
    /// The draft's attachments now.
    pub attachments: u64,
}

/// A draft of a conversation, as `read_conversation` gives it to an agent.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct ConversationDraft {
    /// Ours, such as "d41"; one written elsewhere, its message's "m1832".
    pub draft: String,
    /// "you", "agent:<name>", or "elsewhere".
    pub by: String,
    #[serde(default)]
    pub edited_by_user: bool,
    pub to: Vec<Person>,
    #[serde(default)]
    pub cc: Vec<Person>,
    pub subject: String,
    /// The files' names.
    #[serde(default)]
    pub attachments: Vec<String>,
    pub text: String,
}
