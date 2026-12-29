//! Drafts, the composer's and agents', and sending (writing.md).

use std::path::PathBuf;

use owl_types::{AccountId, ConversationId, DraftId, DraftMode, LocalId, OutboxId};
use serde::{Deserialize, Serialize};

/// A draft's request, or sending one.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(tag = "req", rename_all = "snake_case")]
pub enum DraftRequest {
    /// The composer opens (writing.md, section 12): the draft named, or
    /// the conversation's own; else a new one, its fields resolved from
    /// the message answered (`message`, else the conversation's newest not
    /// from the user). Drafts stay on this computer. The user's programs
    /// only: [`DraftAnswer`](crate::DraftAnswer).
    DraftOpen {
        account: AccountId,
        mode: DraftMode,
        #[serde(default, skip_serializing_if = "Option::is_none")]
        conversation: Option<ConversationId>,
        #[serde(default, skip_serializing_if = "Option::is_none")]
        message: Option<LocalId>,
        /// A draft opened again (Brouillons, its row's chip).
        #[serde(default, skip_serializing_if = "Option::is_none")]
        draft: Option<DraftId>,
        /// A new message from a `mailto:` link (daily-use.md, section 6.1):
        /// To, Cc, the subject and the text only, read by `owl-compose`.
        #[serde(default, skip_serializing_if = "Option::is_none")]
        mailto: Option<String>,
    },
    /// The whole draft, committed before the answer; the window sends it
    /// at most once a second while it changes, and at once on Fermer and
    /// Envoyer: [`DraftSavedAnswer`](crate::DraftSavedAnswer).
    DraftSave {
        account: AccountId,
        draft: DraftId,
        #[serde(flatten)]
        fields: crate::DraftFieldsLine,
    },
    /// De changed in the composer: the draft goes from `from`, an address
    /// the account sends from, its signature swapped (richer-writing.md
    /// section 3.2): [`DraftAnswer`](crate::DraftAnswer).
    DraftFrom {
        account: AccountId,
        draft: DraftId,
        from: String,
    },
    /// A file the user chose, its bytes copied into the store at once.
    /// Never on an MCP connection: the background process opens no path
    /// an agent names. [`DraftFile`](crate::DraftFile).
    DraftAttach {
        account: AccountId,
        draft: DraftId,
        path: PathBuf,
    },
    /// A file taken off the draft:
    /// [`DraftSavedAnswer`](crate::DraftSavedAnswer).
    DraftDetach {
        account: AccountId,
        draft: DraftId,
        attachment: i64,
    },
    /// The composer closed; the draft stays:
    /// [`DraftSavedAnswer`](crate::DraftSavedAnswer).
    DraftClose { account: AccountId, draft: DraftId },
    /// Supprimer, which Annuler undoes. The window's alone:
    /// [`DiscardAnswer`](crate::DiscardAnswer).
    DraftDiscard { account: AccountId, draft: DraftId },
    /// The user's answer to a draft changed elsewhere (writing.md section
    /// 4): the conflict sheet's three, or "supprimé ou envoyé ailleurs"'s
    /// two. The window's alone: [`DraftSavedAnswer`](crate::DraftSavedAnswer).
    DraftChoose {
        account: AccountId,
        draft: DraftId,
        choice: crate::DraftChoice,
    },
    /// An agent's file for its draft (writing.md, section 7), a piece of
    /// at most 512 KiB at a time, in base64; 10 MB at most. Kept in the
    /// background process's memory for this connection until
    /// `create_draft` or `update_draft` names it; `staged` left out on
    /// the first piece. `mcp` connections only:
    /// [`StagedAnswer`](crate::StagedAnswer).
    DraftAttachBytes {
        account: AccountId,
        name: String,
        #[serde(rename = "type", default, skip_serializing_if = "Option::is_none")]
        mime_type: Option<String>,
        #[serde(default, skip_serializing_if = "Option::is_none")]
        staged: Option<u64>,
        piece: String,
        #[serde(default)]
        last: bool,
    },
    /// An agent's new draft (writing.md, section 7): a reply in
    /// `conversation`, its recipients resolved as the user's would be
    /// (`cc` added to them), or a new message to `to`. One `create_draft`
    /// record, which Annuler removes. `mcp` connections only:
    /// [`AgentDraftAnswer`](crate::AgentDraftAnswer).
    CreateDraft {
        account: AccountId,
        #[serde(default, skip_serializing_if = "Option::is_none")]
        conversation: Option<ConversationId>,
        #[serde(default)]
        reply_all: bool,
        #[serde(default)]
        to: Vec<String>,
        #[serde(default)]
        cc: Vec<String>,
        #[serde(default, skip_serializing_if = "Option::is_none")]
        subject: Option<String>,
        #[serde(default)]
        text: String,
        #[serde(default)]
        attachments: Vec<crate::AgentAttachment>,
    },
    /// What an agent gives of its own draft replaced, while the user has
    /// not taken it over; `attachments` replaces the list. One
    /// `update_draft` record. `mcp` connections only:
    /// [`AgentDraftAnswer`](crate::AgentDraftAnswer).
    UpdateDraft {
        account: AccountId,
        draft: DraftId,
        #[serde(default, skip_serializing_if = "Option::is_none")]
        to: Option<Vec<String>>,
        #[serde(default, skip_serializing_if = "Option::is_none")]
        cc: Option<Vec<String>>,
        #[serde(default, skip_serializing_if = "Option::is_none")]
        subject: Option<String>,
        #[serde(default, skip_serializing_if = "Option::is_none")]
        text: Option<String>,
        #[serde(default, skip_serializing_if = "Option::is_none")]
        attachments: Option<Vec<crate::AgentAttachment>>,
    },
    /// Envoyer: the draft as saved, built and held in the outbox. The
    /// window's alone, and nothing else sends:
    /// [`SendAnswer`](crate::SendAnswer).
    Send { account: AccountId, draft: DraftId },
    /// The outbox's bar: Annuler, Renvoyer, Garder en brouillon, Rouvrir
    /// en brouillon. [`OutboxAnswer`](crate::OutboxAnswer).
    Outbox {
        account: AccountId,
        entry: OutboxId,
        #[serde(rename = "do")]
        action: crate::OutboxAction,
    },
}
