//! Settings written to the configuration, or kept for an account:
//! agents' rights, set apart, appearance, images, signatures.

use owl_config::{Appearance, Colour, Presence, SmtpTls};
use owl_types::{AccountId, AgentsDo, AgentsRead, LocalId};
use serde::{Deserialize, Serialize};

/// A setting's request.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(tag = "req", rename_all = "snake_case")]
pub enum SettingsRequest {
    /// What is set apart for agents in an account under its settings,
    /// counted by reason, then a page of conversations, newest first: for
    /// the user's review before opening the account. An agent never reads
    /// it: [`SetApartListAnswer`](crate::SetApartListAnswer).
    SetApartList {
        account: AccountId,
        #[serde(default, skip_serializing_if = "Option::is_none")]
        cursor: Option<String>,
    },
    /// What agents may read of an account, written to the configuration by
    /// the background process (the window's account settings):
    /// [`AgentsRightsAnswer`](crate::AgentsRightsAnswer). The
    /// user's programs only.
    SetAgentsRights { account: String, read: AgentsRead },
    /// An account's settings, those named: written to the configuration
    /// and applied at once. The answer is the account as the background
    /// process now has it: [`AccountRights`](crate::AccountRights).
    SetAccount {
        account: AccountId,
        #[serde(default, skip_serializing_if = "Option::is_none")]
        name: Option<String>,
        #[serde(default, skip_serializing_if = "Option::is_none")]
        colour: Option<Colour>,
        #[serde(default, skip_serializing_if = "Option::is_none")]
        presence: Option<Presence>,
        #[serde(default, skip_serializing_if = "Option::is_none")]
        set_apart_secrets: Option<bool>,
        #[serde(default, skip_serializing_if = "Option::is_none")]
        set_apart_confidential: Option<bool>,
        /// What agents may do: `read` or `tidy` ("Aussi ranger, marquer
        /// lu, mettre à plus tard"); `drafts` comes with writing.
        #[serde(default, skip_serializing_if = "Option::is_none")]
        agents_do: Option<AgentsDo>,
        /// Where "Lire et ranger" puts mail on a plain server; empty for
        /// the one found (triage.md, section 2).
        #[serde(default, skip_serializing_if = "Option::is_none")]
        archive_folder: Option<String>,
        /// The name mail sent shows beside the address; empty for none.
        #[serde(default, skip_serializing_if = "Option::is_none")]
        display_name: Option<String>,
        /// Plain text under each new mail and reply, after `-- `; empty
        /// for none (writing.md, section 2).
        #[serde(default, skip_serializing_if = "Option::is_none")]
        signature: Option<String>,
        /// "Modifier les serveurs" (opening.md section 3.3), a plain
        /// account's only: its IMAP server, `host:port`. Any of `imap`,
        /// `smtp`, `user` given, the servers are tried with the account's
        /// password, signed in and read only, before anything is kept.
        #[serde(default, skip_serializing_if = "Option::is_none")]
        imap: Option<String>,
        /// Its submission server, `host:port`; empty, found from the
        /// address.
        #[serde(default, skip_serializing_if = "Option::is_none")]
        smtp: Option<String>,
        /// How `smtp`'s TLS begins, when known: tried first.
        #[serde(default, skip_serializing_if = "Option::is_none")]
        smtp_tls: Option<SmtpTls>,
        /// The name it signs in with; empty, its address.
        #[serde(default, skip_serializing_if = "Option::is_none")]
        user: Option<String>,
        /// The account's other addresses, the whole list (richer-writing.md
        /// section 3.5): those found in Envoyés he ticked, and those he
        /// typed. Kept before the rest: a refusal keeps nothing.
        #[serde(default, skip_serializing_if = "Option::is_none")]
        addresses: Option<Vec<owl_config::SendAddress>>,
    },
    /// The senders whose mail is set apart for agents, the whole list:
    /// addresses, or `@domain`. [`AccountRights`](crate::AccountRights).
    SetApartSenders {
        account: AccountId,
        senders: Vec<String>,
    },
    /// "Les agents (MCP)", in every account:
    /// [`DoneAnswer`](crate::DoneAnswer).
    SetAgents { on: bool },
    /// "Apparence", for every window: followed by an `accounts` event.
    /// [`DoneAnswer`](crate::DoneAnswer).
    SetAppearance { appearance: Appearance },
    /// "Ajouter au dictionnaire" (gmail-misses.md section 5): a word the
    /// composer's spell-check takes as right, in every account; followed
    /// by an `accounts` event. [`DoneAnswer`](crate::DoneAnswer).
    AddSpellingWord { word: String },
    /// Remote images always shown, or no longer, for the sender of
    /// `message` (its `From`): taken only when the account's server says
    /// its DMARC passes and the mail is not suspect (CONT-07).
    /// [`AccountRights`](crate::AccountRights).
    AllowImages {
        account: AccountId,
        message: LocalId,
        on: bool,
    },
    /// "Reprendre ta signature de Gmail" (richer-writing.md section 2.2):
    /// the newest block Gmail's page or app put in a mail sent from
    /// `address`, outside any quote, after `skip` different ones. Reads
    /// the copy only. The window's alone:
    /// [`GmailSignatureAnswer`](crate::GmailSignatureAnswer).
    FindGmailSignature {
        account: AccountId,
        address: String,
        #[serde(default)]
        skip: usize,
    },
    /// A piece of a signature's HTML or of an image the window fetched,
    /// at most 512 KiB at a time, in base64, as `draft_attach_bytes`
    /// gives an agent's file: what does not fit in one line.
    /// `set_signature` names it. The window's alone:
    /// [`StagedAnswer`](crate::StagedAnswer).
    SignatureBytes {
        account: AccountId,
        #[serde(default, skip_serializing_if = "Option::is_none")]
        staged: Option<u64>,
        piece: String,
        #[serde(default)]
        last: bool,
    },
    /// Keeps `address`'s signature (richer-writing.md sections 2.1 to
    /// 2.4): `html` (or `html_staged`, given in pieces) cleaned again,
    /// its images from `images`, the limits checked again; the
    /// plain-text version written to the configuration. Neither:
    /// back to a text signature, the HTML and images forgotten. The
    /// window's alone: [`SignatureKeptAnswer`](crate::SignatureKeptAnswer).
    SetSignature {
        account: AccountId,
        address: String,
        #[serde(default, skip_serializing_if = "Option::is_none")]
        html: Option<String>,
        #[serde(default, skip_serializing_if = "Option::is_none")]
        html_staged: Option<u64>,
        #[serde(default, skip_serializing_if = "Vec::is_empty")]
        images: Vec<crate::SignatureImageLine>,
    },
}
