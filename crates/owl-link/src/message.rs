//! The protocol's messages (foundations.md, section 5): one JSON object a
//! line. A client says hello; the background process welcomes it or
//! refuses it; then requests, each answered by its `id`, and events pushed
//! between the answers.
//!
//! Adding a request, a field or an event keeps [`PROTOCOL`]: unknown
//! fields are ignored, an unknown request is answered `unknown_request`,
//! an unknown event is skipped. Anything else bumps it.

use std::collections::BTreeMap;
use std::fmt;
use std::path::PathBuf;
use std::sync::LazyLock;

use owl_config::{Appearance, Colour, Presence, SignInMethod, SmtpTls};
use owl_types::{
    AccountId, Actor, AgentName, AgentsDo, AgentsRead, ConversationId, DraftId, DraftMode, Gesture,
    GestureKind, LocalId, Origin, OutboxId, Reason, RecordState,
};
use serde::de::DeserializeOwned;
use serde::{Deserialize, Serialize};
use serde_json::{Map, Value};

/// The protocol's number. Both sides refuse another.
pub const PROTOCOL: u32 = 1;
/// The longest line either side reads or writes, without its newline.
pub const MAX_LINE: usize = 1 << 20;
/// The programs ship together: this one's version, set at build time
/// (daily-use.md, section 2.5). `OWL_VERSION` when the build has it (the
/// package's `<Cargo's>+<UTC build time>.g<commit>`), else Cargo's.
pub const VERSION: &str = match option_env!("OWL_VERSION") {
    Some(version) => version,
    None => env!("CARGO_PKG_VERSION"),
};

/// The variable a test makes a program say another version by (an old
/// one, daily-use.md section 3.11). The background process drops it
/// when it replaces itself, so the program run then says its own.
pub const TEST_VERSION: &str = "OWL_TEST_VERSION";

/// The version this program says: [`VERSION`], or the test's.
pub fn version() -> &'static str {
    static SAID: LazyLock<String> = LazyLock::new(|| {
        std::env::var(TEST_VERSION)
            .ok()
            .filter(|v| !v.is_empty())
            .unwrap_or_else(|| VERSION.to_owned())
    });
    &SAID
}

/// The stable codes of every problem, the link's own and the background
/// process's: `owl_types::code`, one list.
pub use owl_types::code;

/// A refusal or an error: a stable `code` for programs, plain `words` for
/// people (spike 11: an agent reads them and tells its user what to do).
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct Problem {
    pub code: String,
    pub words: String,
}

impl Problem {
    pub fn new(code: &str, words: impl Into<String>) -> Problem {
        Problem {
            code: code.to_owned(),
            words: words.into(),
        }
    }

    pub fn protocol() -> Problem {
        Problem::new(
            code::PROTOCOL,
            "The background process is another version of Hocus Owl; restart it.",
        )
    }

    /// Another protocol, said to an agent: its MCP server is the old
    /// program until its agent ends it (daily-use.md, section 3.7).
    pub fn protocol_for_agent() -> Problem {
        Problem::new(
            code::PROTOCOL,
            "Another version of Hocus Owl runs: restart your agent's session.",
        )
    }
}

impl std::fmt::Display for Problem {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.write_str(&self.words)
    }
}

/// A client's first line.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct Hello {
    pub protocol: u32,
    /// Who speaks: on the line, `client`, and `agent` for an MCP server.
    #[serde(flatten)]
    pub speaker: Speaker,
}

/// Who says hello: one of the user's programs, or an MCP server for the
/// agent it speaks for. An MCP server always names one; the user's
/// programs never do.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(tag = "client", rename_all = "snake_case")]
pub enum Speaker {
    Window,
    Cli,
    Mcp { agent: AgentName },
}

impl Hello {
    /// `speaker`'s hello, in this protocol.
    pub fn new(speaker: Speaker) -> Hello {
        Hello {
            protocol: PROTOCOL,
            speaker,
        }
    }

    /// The program that speaks.
    pub fn origin(&self) -> Origin {
        match self.speaker {
            Speaker::Window => Origin::Window,
            Speaker::Cli => Origin::Cli,
            Speaker::Mcp { .. } => Origin::Mcp,
        }
    }

    /// The agent an MCP server speaks for.
    pub fn agent(&self) -> Option<&AgentName> {
        match &self.speaker {
            Speaker::Mcp { agent } => Some(agent),
            Speaker::Window | Speaker::Cli => None,
        }
    }
}

/// The background process's answer to a hello.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct Welcome {
    pub protocol: u32,
    pub version: String,
    /// Where each account's store is: how readers find them.
    pub accounts: Vec<StoreAt>,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct StoreAt {
    pub id: AccountId,
    pub store: PathBuf,
}

/// What a client asks.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(tag = "req", rename_all = "snake_case")]
pub enum Request {
    /// Each account's state: [`StatusAnswer`].
    Status,
    /// A change, recorded in the journal: [`GestureAnswer`]. It names
    /// conversations (or messages); the background process records the
    /// messages each kind touches, and names the labels of `later` and of
    /// the mark itself. `trash`, `untrash`, `spam` and `not_spam` are the
    /// user's alone.
    Gesture {
        account: AccountId,
        gesture: Gesture,
    },
    /// The window opened a conversation: marked read, a gesture Annuler
    /// skips; its "kept at the top" and "revenu" end (triage.md, section
    /// 2). The user's programs only: [`GestureAnswer`].
    Opened {
        account: AccountId,
        conversation: ConversationId,
        /// Opened from Spam: its mail in Spam is what is marked read, and
        /// only that (spam.md, section 3).
        #[serde(default, skip_serializing_if = "std::ops::Not::not")]
        spam: bool,
    },
    /// Annuler, the account's last gesture: [`UndoAnswer`], which says
    /// what was undone.
    Undo { account: AccountId },
    /// "Réessayer": a record the server refused waits to be sent again.
    /// The user's programs only: [`DoneAnswer`](crate::DoneAnswer).
    Retry { account: AccountId, record: i64 },
    /// "Laisser": a record the server refused is left; the server's state
    /// shows again. The user's programs only:
    /// [`DoneAnswer`](crate::DoneAnswer).
    Drop { account: AccountId, record: i64 },
    /// `changed` events for the account, from the first after `after`:
    /// [`SubscribeAnswer`].
    Subscribe {
        account: AccountId,
        #[serde(default)]
        after: i64,
    },
    /// Every file of the account's store hashed, the damaged marked
    /// (`hocus-owl check`): [`CheckAnswer`]. Reads the whole store.
    Check { account: AccountId },
    /// A new account, written to the configuration (and its app password
    /// to the keyring) by the background process alone, the store opened
    /// with the survey's facts. Nothing is copied before `start_copy`:
    /// [`AddAccountAnswer`]. Adding an address already there keeps its
    /// id.
    AddAccount(AddAccount),
    /// The user's go after the survey's facts: [`StartCopyAnswer`].
    StartCopy { account: AccountId },
    /// The copy panel's pause or resume, kept across restarts:
    /// [`CopyAnswer`]. New mail and changes keep coming (copy.md, choice
    /// 4).
    Copy {
        account: AccountId,
        action: CopyAction,
    },
    /// A conversation set apart for agents by hand, or no longer
    /// (search-mcp.md, section 7): kept by its stable identity, so new
    /// messages are apart with it. Local only, the user's alone:
    /// [`SetApartAnswer`].
    SetApart {
        account: AccountId,
        /// `t1832`, or `m4512` for a message not in a conversation yet.
        conversation: String,
        on: bool,
    },
    /// What is set apart for agents in an account under its settings,
    /// counted by reason, then a page of conversations, newest first: for
    /// the user's review before opening the account. An agent never reads
    /// it: [`SetApartListAnswer`](crate::SetApartListAnswer).
    SetApartList {
        account: AccountId,
        #[serde(default, skip_serializing_if = "Option::is_none")]
        cursor: Option<String>,
    },
    /// Every account, what agents may read and do in each, how complete
    /// its copy is: [`AccountsAnswer`](crate::AccountsAnswer). The
    /// reading requests are answered for the connection's audience: an
    /// `mcp` hello's agent under the account's rights, the user's
    /// programs unfiltered (search-mcp.md, section 6).
    Accounts,
    /// A query's conversations, newest first, with exact counts:
    /// [`SearchAnswer`](crate::SearchAnswer). `account` is an id, or `all`.
    Search {
        account: String,
        query: String,
        /// 1 to 200; 50 when left out.
        #[serde(default, skip_serializing_if = "Option::is_none")]
        limit: Option<u32>,
        #[serde(default, skip_serializing_if = "Option::is_none")]
        cursor: Option<String>,
    },
    /// A conversation's messages, oldest first, a page at a time:
    /// [`ConversationAnswer`](crate::ConversationAnswer).
    Conversation {
        account: String,
        conversation: String,
        #[serde(default, skip_serializing_if = "Option::is_none")]
        cursor: Option<String>,
    },
    /// The attachments of a query's messages, or of a conversation:
    /// [`AttachmentsAnswer`](crate::AttachmentsAnswer).
    Attachments {
        account: String,
        #[serde(default, skip_serializing_if = "Option::is_none")]
        query: Option<String>,
        #[serde(default, skip_serializing_if = "Option::is_none")]
        conversation: Option<String>,
        /// 1 to 200; 50 when left out.
        #[serde(default, skip_serializing_if = "Option::is_none")]
        limit: Option<u32>,
        #[serde(default, skip_serializing_if = "Option::is_none")]
        cursor: Option<String>,
    },
    /// An attachment's text, extracted again on this computer, 100,000
    /// characters from `offset`:
    /// [`AttachmentTextAnswer`](crate::AttachmentTextAnswer).
    AttachmentText {
        account: String,
        attachment: i64,
        #[serde(default)]
        offset: u64,
    },
    /// What arrived, changed or left the server since `cursor`, in one
    /// account or every readable one; without a cursor, the cursor now:
    /// [`ChangesAnswer`](crate::ChangesAnswer).
    Changes {
        #[serde(default, skip_serializing_if = "Option::is_none")]
        account: Option<String>,
        #[serde(default, skip_serializing_if = "Option::is_none")]
        cursor: Option<String>,
    },
    /// What agents may read of an account, written to the configuration by
    /// the background process (the window's account settings):
    /// [`AgentsRightsAnswer`](crate::AgentsRightsAnswer). The
    /// user's programs only.
    SetAgentsRights { account: String, read: AgentsRead },
    /// GNOME's Google accounts with mail, and which are added already:
    /// [`DesktopAccountsAnswer`](crate::DesktopAccountsAnswer); then
    /// `desktop_accounts` events as they change. The user's programs only.
    DesktopAccounts,
    /// The IMAP and SMTP servers of an address, found from it and tried
    /// (opening.md section 3.3): [`FoundServer`](crate::FoundServer).
    /// Outlook and Microsoft 365 are refused, `microsoft`.
    FindServer { address: String },
    /// Signs in, writing nothing, and keeps the attempt in memory for
    /// `add_account`: [`TrySignInAnswer`](crate::TrySignInAnswer), then
    /// one `survey` event. An attempt is forgotten, its password wiped,
    /// after 30 minutes or with its connection. A refusal's `code` is its
    /// [`Reason`] when it has one.
    TrySignIn {
        address: String,
        sign_in: SignInMethod,
        /// GNOME's id of the account chosen, for `sign_in = "goa"`.
        #[serde(default, skip_serializing_if = "Option::is_none")]
        goa_account: Option<String>,
        /// `host:port`; Gmail's when left out.
        #[serde(default, skip_serializing_if = "Option::is_none")]
        server: Option<String>,
        /// For `sign_in = "app-password"` only.
        #[serde(default, skip_serializing_if = "Option::is_none")]
        app_password: Option<AppPassword>,
        /// The submission server, `host:port`, tried before the attempt
        /// is held (a plain server's; Gmail's is its own). Left out, it
        /// is found from the address as `find_server` finds it.
        #[serde(default, skip_serializing_if = "Option::is_none")]
        smtp: Option<String>,
        /// How `smtp`'s TLS begins, as `find_server` found it: tried
        /// first.
        #[serde(default, skip_serializing_if = "Option::is_none")]
        smtp_tls: Option<SmtpTls>,
        /// The name it signs in with at both servers; its address when
        /// left out.
        #[serde(default, skip_serializing_if = "Option::is_none")]
        user: Option<String>,
    },
    /// The attempt dropped now, its password wiped: the user closed the
    /// sheet, or went back, before `add_account`. An attempt no longer held
    /// is forgotten all the same: [`DoneAnswer`](crate::DoneAnswer).
    ForgetAttempt { attempt: u64 },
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
    /// Remote images always shown, or no longer, for the sender of
    /// `message` (its `From`): taken only when the account's server says
    /// its DMARC passes and the mail is not suspect (CONT-07).
    /// [`AccountRights`](crate::AccountRights).
    AllowImages {
        account: AccountId,
        message: LocalId,
        on: bool,
    },
    /// Signs the account in again, with a new app password when it has
    /// one; a kept copy is connected again: [`DoneAnswer`](crate::DoneAnswer).
    Reconnect {
        account: AccountId,
        #[serde(default, skip_serializing_if = "Option::is_none")]
        app_password: Option<AppPassword>,
    },
    /// The account removed from hocus-owl: its password leaves the
    /// keyring, the server and GNOME's accounts are not touched; its copy
    /// kept, read-only and never connected, or erased:
    /// [`DoneAnswer`](crate::DoneAnswer).
    RemoveAccount { account: AccountId, keep: bool },
    /// A kept copy erased from this computer, its folder and its keyring
    /// item: [`DoneAnswer`](crate::DoneAnswer).
    EraseCopy { account: AccountId },
    /// An account caught up now, as when it is opened on demand:
    /// [`DoneAnswer`](crate::DoneAnswer).
    CatchUp { account: AccountId },
    /// A header-only message fetched whole now, within the budget:
    /// [`FetchNowAnswer`](crate::FetchNowAnswer).
    FetchNow {
        account: AccountId,
        message: LocalId,
    },
    /// The window shown, on `account` when named: the one connected is
    /// told `show`, else one is started: [`ShowAnswer`](crate::ShowAnswer).
    /// With `mailto`, a link the desktop handed `hocus-owl` (daily-use.md,
    /// section 6.3): the window opens a new message on it.
    ShowWindow {
        #[serde(default, skip_serializing_if = "Option::is_none")]
        account: Option<AccountId>,
        #[serde(default, skip_serializing_if = "Option::is_none")]
        mailto: Option<String>,
    },
    /// The window's focus and its account, sent when either changes
    /// (daily-use.md, section 1.8): focused on an account, he looks at its
    /// mail, so its notifications close and none goes out for it. The
    /// window's alone: [`DoneAnswer`](crate::DoneAnswer).
    WindowState {
        focused: bool,
        #[serde(default, skip_serializing_if = "Option::is_none")]
        account: Option<AccountId>,
    },
    /// The background process's report for a bug: states, versions,
    /// counters, never mail nor an address:
    /// [`ReportAnswer`](crate::ReportAnswer).
    Report,
    /// A message whose file the window found damaged: checked again here,
    /// and marked when it is: [`DamagedAnswer`](crate::DamagedAnswer).
    Damaged {
        account: AccountId,
        message: LocalId,
    },
    /// The window's reader runs without user and network namespaces of
    /// its own: the system refused them with `errno`. Kept until the
    /// background process stops, for `hocus-owl status`:
    /// [`DoneAnswer`](crate::DoneAnswer).
    ReaderRefused { errno: i32 },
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

/// `add_account`'s two forms.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(untagged)]
pub enum AddAccount {
    /// After `try_sign_in`, from its attempt: the window's.
    Attempt {
        attempt: u64,
        name: String,
        #[serde(default, skip_serializing_if = "Option::is_none")]
        colour: Option<Colour>,
        #[serde(default = "notify")]
        presence: Presence,
    },
    /// Signed in and surveyed at once: Sprint 3's form, which the link
    /// keeps (protocol 1 only adds).
    Direct {
        name: String,
        address: String,
        sign_in: SignInMethod,
        #[serde(default = "notify")]
        presence: Presence,
        /// For `sign_in = "app-password"` only.
        #[serde(default, skip_serializing_if = "Option::is_none")]
        app_password: Option<AppPassword>,
    },
}

/// What `copy` asks.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum CopyAction {
    Pause,
    Resume,
}

fn notify() -> Presence {
    Presence::Notify
}

impl Request {
    /// Whether `name` is a request this program knows: every variant's
    /// name, as serde reads it.
    fn known(name: &str) -> bool {
        static NAMES: LazyLock<&[&str]> =
            LazyLock::new(|| crate::names::variants::<Request>("req"));
        NAMES.contains(&name)
    }
}

/// An app password on its way to the keyring: never printed (its `Debug`
/// says nothing of it), wiped from memory when dropped.
#[derive(Clone, PartialEq, Eq)]
pub struct AppPassword(zeroize::Zeroizing<String>);

impl Serialize for AppPassword {
    fn serialize<S: serde::Serializer>(&self, serializer: S) -> Result<S::Ok, S::Error> {
        serializer.serialize_str(&self.0)
    }
}

impl<'de> Deserialize<'de> for AppPassword {
    fn deserialize<D: serde::Deserializer<'de>>(deserializer: D) -> Result<Self, D::Error> {
        String::deserialize(deserializer).map(AppPassword::new)
    }
}

impl AppPassword {
    pub fn new(password: impl Into<String>) -> AppPassword {
        AppPassword(zeroize::Zeroizing::new(password.into()))
    }

    /// The password itself, for the one place that keeps it.
    pub fn expose(&self) -> &str {
        &self.0
    }
}

impl fmt::Debug for AppPassword {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.write_str("AppPassword(…)")
    }
}

/// What a `changed` event says moved: `rows` (a message added, removed,
/// or moved between lists), `flags` (read, important, labels, set
/// apart), `content` (bodies, attachments' texts, index entries only).
/// Written as the list of those that did; a kind this program does not
/// know counts as all of them.
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq)]
pub struct Kinds {
    pub rows: bool,
    pub flags: bool,
    pub content: bool,
}

impl Kinds {
    pub fn all() -> Kinds {
        Kinds {
            rows: true,
            flags: true,
            content: true,
        }
    }

    /// Only bodies, attachments' texts or index entries: no count, no
    /// row, nothing a reader holds whole.
    pub fn content_only(self) -> bool {
        self.content && !self.rows && !self.flags
    }
}

impl Serialize for Kinds {
    fn serialize<S: serde::Serializer>(&self, serializer: S) -> Result<S::Ok, S::Error> {
        let kinds: Vec<&str> = [
            (self.rows, "rows"),
            (self.flags, "flags"),
            (self.content, "content"),
        ]
        .into_iter()
        .filter_map(|(on, name)| on.then_some(name))
        .collect();
        kinds.serialize(serializer)
    }
}

impl<'de> Deserialize<'de> for Kinds {
    fn deserialize<D: serde::Deserializer<'de>>(deserializer: D) -> Result<Self, D::Error> {
        let named = Vec::<String>::deserialize(deserializer)?;
        let mut kinds = Kinds::default();
        for kind in named {
            match kind.as_str() {
                "rows" => kinds.rows = true,
                "flags" => kinds.flags = true,
                "content" => kinds.content = true,
                _ => return Ok(Kinds::all()),
            }
        }
        Ok(kinds)
    }
}

/// What the background process pushes, between answers.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(tag = "event", rename_all = "snake_case")]
pub enum Event {
    /// A commit readers would see: the change feed is at `seq`, and what
    /// moved since the last one (smoothness.md, section 1.3). Without
    /// `kinds`, from a background process before them: anything did.
    Changed {
        account: AccountId,
        seq: i64,
        #[serde(default = "Kinds::all")]
        kinds: Kinds,
    },
    /// The account's sync, when it changed: at most once a second, to
    /// the subscribers of the account.
    Sync {
        account: AccountId,
        sync: Box<SyncStatus>,
    },
    /// To a window: the user asked for it (the tray, a second
    /// `hocus-owl`, a notification's click), so it asks for focus, on
    /// `account` when one is named, `conversation` open when one is; with
    /// the compositor's token for the focus when the desktop gave one.
    /// A notification's click may name a sheet (a sign-in that expired:
    /// daily-use.md, section 4.6), or a place and an outbox entry (a send
    /// stuck: section 5.3). A `mailto:` link from the desktop opens a new
    /// message (section 6.3).
    Show {
        #[serde(default, skip_serializing_if = "Option::is_none")]
        account: Option<AccountId>,
        #[serde(default, skip_serializing_if = "Option::is_none")]
        conversation: Option<ConversationId>,
        /// The mail a notification told of: the page opens on it
        /// (smoothness.md, section 5.2).
        #[serde(default, skip_serializing_if = "Option::is_none")]
        message: Option<LocalId>,
        #[serde(default, skip_serializing_if = "Option::is_none")]
        activation_token: Option<String>,
        #[serde(default, skip_serializing_if = "Option::is_none")]
        sheet: Option<ShowSheet>,
        #[serde(default, skip_serializing_if = "Option::is_none")]
        place: Option<ShowPlace>,
        /// The entry whose bar comes first, in Boîte d'envoi.
        #[serde(default, skip_serializing_if = "Option::is_none")]
        outbox: Option<OutboxId>,
        #[serde(default, skip_serializing_if = "Option::is_none")]
        mailto: Option<String>,
    },
    /// To a window: the user clicked the tray's owl while the window had
    /// the keyboard (window-reading.md, section 11), so it closes as the
    /// user closing it would, its draft saved.
    Close,
    /// The accounts' settings changed (the window's, or a hand edit read
    /// at SIGHUP): to the user's programs that asked `accounts`.
    Accounts(crate::AccountsAnswer),
    /// GNOME's accounts changed: to those that asked `desktop_accounts`.
    DesktopAccounts(crate::DesktopAccountsAnswer),
    /// An attempt's survey, done: to the client that tried.
    Survey(Box<crate::SurveyEvent>),
    /// A gesture's record changed state: recorded and shown, sent,
    /// answered, undone. To the account's subscribers: the toasts, the
    /// rows' states, an agent's toast.
    Gesture(Box<GestureEvent>),
    /// A draft changed: the composer's foot, the rows' chips.
    Draft(Box<crate::DraftEvent>),
    /// An outbox entry moved: the bar, Boîte d'envoi.
    Outbox(Box<crate::OutboxEvent>),
    /// To every client: the background process's program was replaced
    /// by `version`'s, what was in flight is done, and it runs the new
    /// one in its place in a moment (daily-use.md, section 3.4). A window
    /// saves its draft and relaunches itself; an MCP server's wait ends.
    Upgrading { version: String },
}

/// A sheet `show` opens over the account it shows.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum ShowSheet {
    /// Signing the account in again (window-reading.md, section 8).
    Reconnect,
}

impl ShowSheet {
    /// Its name, as the window's `--sheet` takes it.
    pub fn name(self) -> &'static str {
        match self {
            ShowSheet::Reconnect => "reconnect",
        }
    }

    /// The sheet `--sheet NAME` names.
    pub fn named(name: &str) -> Option<ShowSheet> {
        [ShowSheet::Reconnect]
            .into_iter()
            .find(|sheet| sheet.name() == name)
    }
}

/// A place `show` opens, by the names the window's `--place` takes
/// (daily-use.md, section 3.6).
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "kebab-case")]
pub enum ShowPlace {
    Inbox,
    Sent,
    All,
    SetApart,
    Later,
    Drafts,
    Outbox,
    /// Spam (spam.md), where the account announces `\Junk`.
    Spam,
    /// Corbeille (triage.md, section 11), where the account has a
    /// `\Trash`.
    Trash,
}

impl ShowPlace {
    pub const ALL: [ShowPlace; 9] = [
        ShowPlace::Inbox,
        ShowPlace::Sent,
        ShowPlace::All,
        ShowPlace::SetApart,
        ShowPlace::Later,
        ShowPlace::Drafts,
        ShowPlace::Outbox,
        ShowPlace::Trash,
        ShowPlace::Spam,
    ];

    /// The place `--place NAME` names.
    pub fn named(name: &str) -> Option<ShowPlace> {
        ShowPlace::ALL
            .into_iter()
            .find(|place| place.name() == name)
    }

    /// Its name, as the window's `--place` takes it.
    pub fn name(self) -> &'static str {
        match self {
            ShowPlace::Inbox => "inbox",
            ShowPlace::Sent => "sent",
            ShowPlace::All => "all",
            ShowPlace::SetApart => "set-apart",
            ShowPlace::Later => "later",
            ShowPlace::Drafts => "drafts",
            ShowPlace::Outbox => "outbox",
            ShowPlace::Spam => "spam",
            ShowPlace::Trash => "trash",
        }
    }
}

/// A record's state and counts, at one of its changes (triage.md, section
/// 12).
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct GestureEvent {
    pub account: AccountId,
    pub record: i64,
    pub kind: GestureKind,
    /// `user`, or `agent:NAME` as the agent's MCP server named it.
    pub who: Actor,
    /// The conversations it named.
    pub conversations: u64,
    pub state: RecordState,
    /// Its messages done, moot (nothing to do there) and refused.
    pub done: u64,
    pub moot: u64,
    pub refused: u64,
    /// A refusal, in the server's words.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub words: Option<String>,
    /// The draft a draft's record names: an agent's, the window's toast
    /// opens it (writing.md, section 10).
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub draft: Option<i64>,
}

impl Event {
    /// Whether `name` is an event this program knows: every variant's
    /// name, as serde reads it.
    fn known(name: &str) -> bool {
        static NAMES: LazyLock<&[&str]> =
            LazyLock::new(|| crate::names::variants::<Event>("event"));
        NAMES.contains(&name)
    }
}

#[derive(Debug, Clone, Default, PartialEq, Eq, Serialize, Deserialize)]
pub struct StatusAnswer {
    pub accounts: Vec<AccountStatus>,
    /// A window's reader ran without namespaces of its own since the
    /// background process started: the system's refusal, its `errno`.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub reader_refused: Option<i32>,
    /// The desktop's notifications as the background process holds them
    /// (daily-use.md, section 1.9).
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub notifications: Option<NotificationsStatus>,
    /// The background process's version (daily-use.md, section 3.8).
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub version: Option<String>,
    /// Its program's path, as read at its start.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub program: Option<PathBuf>,
    /// `systemd` when it runs as the user's service; none otherwise.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub service: Option<String>,
    /// The new version, while it finishes what is in flight before
    /// running it.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub restarting: Option<String>,
}

/// The notifications hocus-owl holds open, and the desktop's server.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct NotificationsStatus {
    pub open: u64,
    /// Its name and version ("GNOME Shell 46.0"); `None`: no server.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub server: Option<String>,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct AccountStatus {
    pub id: AccountId,
    pub name: String,
    /// The account's state, as the background process names it.
    pub state: String,
    /// Plain words on that state, when there is more to say.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub words: Option<String>,
    pub messages: u64,
    /// Bytes on disk.
    pub size: u64,
    /// For people: `hocus-owl status` names the account by it. Logs never
    /// hold it.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub address: Option<String>,
    /// Its sync, when its store is open.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub sync: Option<SyncStatus>,
    /// What its connections sent, for `hocus-owl status --wire`.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub wire: Option<WireStatus>,
    /// Its store's last pruning in this run (daily-use.md, section 11.2).
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub pruned: Option<PrunedStatus>,
}

/// What a store's last pruning removed: "Pruned 2 h ago: 1,204 records,
/// 3 drafts, 41 MB".
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct PrunedStatus {
    /// When it ended, UTC (RFC 3339).
    pub at: String,
    /// How long ago, as the background process answered.
    pub seconds_ago: u64,
    pub records: u64,
    /// Change-feed entries.
    pub changes: u64,
    pub drafts: u64,
    /// Freed on disk.
    pub bytes: u64,
}

/// An account's sync (copy.md section 10): the copy panel's facts.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct SyncStatus {
    pub state: SyncState,
    /// Which of copy.md section 5's cases the state is, when it is one:
    /// the window says it in its own words, the catalogue's.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub reason: Option<Reason>,
    /// When the state began, UTC (RFC 3339): "Hors ligne depuis 8:31".
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub since: Option<String>,
    /// When the server last answered, UTC (RFC 3339).
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub checked_at: Option<String>,
    /// The state in plain words, in English: the CLI's.
    pub words: String,
    pub copy: CopyStatus,
    pub budget: BudgetStatus,
    /// `all_mail_hidden`, `folder_limit`, `quota`.
    #[serde(default)]
    pub warnings: Vec<String>,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum SyncState {
    /// Surveyed; nothing is copied before the user's go.
    WaitingToStart,
    Connecting,
    Copying,
    /// By the user: kept across restarts.
    Paused,
    /// The day's budget is spent, or the server throttles the account.
    Limited,
    UpToDate,
    Offline,
    NeedsSignIn,
    /// What signs in is not there (GNOME's accounts, the keyring).
    Unavailable,
    DiskFull,
    Error,
}

/// The copy's phase.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum Phase {
    NotStarted,
    Headers,
    /// The last 30 days, whole.
    Recent,
    /// The rest, newest first.
    Rest,
    Done,
}

/// How far the copy is: each pair is done, then of how many.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct CopyStatus {
    pub phase: Phase,
    /// Messages listed by their headers.
    pub headers: [u64; 2],
    /// Messages whole, of the last 30 days, then older.
    pub recent: [u64; 2],
    pub rest: [u64; 2],
    /// Bytes whole, by the server's sizes.
    pub bytes: [u64; 2],
    /// About how long the rest takes under the budget, while copying.
    #[serde(default)]
    pub days_left: Option<u64>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub seconds_left: Option<u64>,
}

/// The rolling 24 hours' budget (copy.md section 6).
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct BudgetStatus {
    /// Bytes fetched in the last 24 hours, and the budget.
    pub used: u64,
    pub of: u64,
    /// When `limited`: when the copy resumes, UTC (RFC 3339), for people.
    #[serde(default)]
    pub resumes_at: Option<String>,
}

/// The IMAP commands an account's connections wrote, by verb, and those
/// the wire guard refused (copy.md section 3): never an argument.
#[derive(Debug, Clone, Default, PartialEq, Eq, Serialize, Deserialize)]
pub struct WireStatus {
    pub sent: BTreeMap<String, u64>,
    pub refused: BTreeMap<String, u64>,
    /// Bytes read from the server.
    pub received: u64,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct GestureAnswer {
    /// The gesture's record.
    pub journal: i64,
    /// `waiting`, or `done` when it changed nothing.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub state: Option<RecordState>,
    /// The conversations it named, and the messages it changes.
    #[serde(default)]
    pub conversations: u64,
    #[serde(default)]
    pub messages: u64,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct UndoAnswer {
    /// The record undone; 0 for a send cancelled during its hold, which
    /// `entry` names.
    pub undone: i64,
    /// The outbox's entry Annuler cancelled: a send still held is the
    /// account's most recent thing to undo (writing.md, section 10).
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub entry: Option<i64>,
    /// "Undone: 4 conversations archived by secretaire".
    pub words: String,
    /// What was undone, and whose, for the window's own words.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub kind: Option<GestureKind>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub by: Option<Actor>,
    #[serde(default)]
    pub conversations: u64,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct SubscribeAnswer {
    /// The change feed's last `seq` now.
    pub seq: i64,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct CheckAnswer {
    pub messages: u64,
    /// Files whose bytes hash to their name.
    pub good_files: u64,
    /// Files whose bytes do not.
    pub altered_files: u64,
    /// The messages whose file is missing or altered, now marked damaged.
    pub damaged: Vec<LocalId>,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct AddAccountAnswer {
    pub account: AccountId,
    /// Where its copy will be.
    pub store: PathBuf,
    pub facts: CopyFacts,
    /// Its copy has started already: added again, nothing to ask.
    #[serde(default)]
    pub started: bool,
}

/// The survey's facts, before the copy (S1, "Avant de copier"): what,
/// where, how much space, how long. Bytes are the server's sizes.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct CopyFacts {
    /// The server is Gmail.
    pub gmail: bool,
    /// Messages copied whole, and their bytes.
    pub messages: u64,
    pub bytes: u64,
    /// Of those, the last 30 days'.
    pub recent_messages: u64,
    pub recent_bytes: u64,
    /// Junk's, copied by their headers only.
    pub junk_messages: u64,
    /// Bytes free on the store's disk, where it says.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub free_disk: Option<u64>,
    /// Bytes the copy takes each rolling 24 hours.
    pub budget: u64,
    /// About how long the last 30 days take, and everything, in seconds.
    pub recent_seconds: u64,
    pub all_seconds: u64,
    /// The account's storage on the server, where it says.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub quota: Option<QuotaFacts>,
    /// `all_mail_hidden`, `folder_limit` (copy.md section 10).
    #[serde(default)]
    pub warnings: Vec<String>,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
pub struct QuotaFacts {
    pub used: u64,
    pub limit: u64,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct StartCopyAnswer {
    /// What happens now, in plain words.
    pub words: String,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct CopyAnswer {
    /// What happens now, in plain words.
    pub words: String,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct SetApartAnswer {
    /// What happens now, in plain words.
    pub words: String,
}

/// An answer to the request of the same `id`.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Answer {
    pub id: u64,
    pub outcome: Result<Value, Problem>,
}

/// A line a client sends.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum ClientLine {
    Hello(Hello),
    Request { id: u64, request: Box<Request> },
}

/// A line the background process sends.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum ServerLine {
    Welcome(Welcome),
    /// The connection is refused, or closed, and why.
    Refused(Problem),
    Answer(Answer),
    Event(Event),
}

/// Why a line a client sent was not taken.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum Unread {
    /// Answered with this error; the connection goes on.
    Answer { id: u64, problem: Problem },
    /// Refused; the connection is closed.
    Fatal(Problem),
}

impl ClientLine {
    pub fn to_line(&self) -> String {
        let value = match self {
            ClientLine::Hello(hello) => single("hello", to_value(hello)),
            ClientLine::Request { id, request } => {
                let mut object = object_of(to_value(request));
                object.insert("id".to_owned(), Value::from(*id));
                Value::Object(object)
            }
        };
        value.to_string()
    }

    /// A client's first line: a hello of this protocol.
    pub fn parse_hello(line: &str) -> Result<Hello, Problem> {
        let hello_first = || {
            Problem::new(
                code::HELLO_FIRST,
                "The first line is a hello, which names the protocol and the program.",
            )
        };
        let object = parse_object(line).ok_or_else(hello_first)?;
        let hello = object.get("hello").ok_or_else(hello_first)?;
        if hello.get("protocol").and_then(Value::as_u64) != Some(u64::from(PROTOCOL)) {
            if hello.get("client").and_then(Value::as_str) == Some("mcp") {
                return Err(Problem::protocol_for_agent());
            }
            return Err(Problem::protocol());
        }
        serde_json::from_value(hello.clone()).map_err(|e| {
            if hello.get("client").and_then(Value::as_str) == Some("mcp")
                && hello.get("agent").is_none_or(Value::is_null)
            {
                return Problem::new(
                    code::AGENT_UNNAMED,
                    "An MCP server names the agent it speaks for (hocus-owl mcp --agent NAME).",
                );
            }
            Problem::new(code::HELLO_FIRST, format!("The hello does not read: {e}."))
        })
    }

    /// A line after the hello: a request, or why it is not one.
    pub fn parse_request(line: &str) -> Result<(u64, Request), Unread> {
        let bad_line = || {
            Unread::Fatal(Problem::new(
                code::BAD_LINE,
                "A line that is not a JSON object with a request's id: the connection is closed.",
            ))
        };
        let object = parse_object(line).ok_or_else(bad_line)?;
        let id = object
            .get("id")
            .and_then(Value::as_u64)
            .ok_or_else(bad_line)?;
        let name = object
            .get("req")
            .and_then(Value::as_str)
            .unwrap_or("")
            .to_owned();
        if !Request::known(&name) {
            return Err(Unread::Answer {
                id,
                problem: Problem::new(
                    code::UNKNOWN_REQUEST,
                    format!(
                        "The background process does not know the request \"{name}\": it may be \
                         an older version of Hocus Owl."
                    ),
                ),
            });
        }
        serde_json::from_value(Value::Object(object))
            .map(|request| (id, request))
            .map_err(|e| Unread::Answer {
                id,
                problem: Problem::new(
                    code::BAD_REQUEST,
                    format!("The request \"{name}\" does not read: {e}."),
                ),
            })
    }
}

impl ServerLine {
    pub fn to_line(&self) -> String {
        let value = match self {
            ServerLine::Welcome(welcome) => single("welcome", to_value(welcome)),
            ServerLine::Refused(problem) => single("refused", to_value(problem)),
            ServerLine::Answer(Answer { id, outcome }) => {
                let mut object = Map::new();
                object.insert("id".to_owned(), Value::from(*id));
                match outcome {
                    Ok(value) => object.insert("ok".to_owned(), value.clone()),
                    Err(problem) => object.insert("error".to_owned(), to_value(problem)),
                };
                Value::Object(object)
            }
            ServerLine::Event(event) => to_value(event),
        };
        value.to_string()
    }

    /// `Ok(None)` for an event this program does not know: skipped.
    pub fn parse(line: &str) -> Result<Option<ServerLine>, String> {
        let object = parse_object(line).ok_or("not a JSON object")?;
        let read = |key: &str| object.get(key).cloned().ok_or(key.to_owned());
        // An event first: its fields may bear any name, `refused` among
        // them (a `gesture` event's count).
        if let Some(name) = object.get("event") {
            if !name.as_str().is_some_and(Event::known) {
                return Ok(None);
            }
            return from(Value::Object(object.clone())).map(|e| Some(ServerLine::Event(e)));
        }
        if let Some(welcome) = object.get("welcome") {
            return from(welcome.clone()).map(|w| Some(ServerLine::Welcome(w)));
        }
        if let Some(problem) = object.get("refused") {
            return from(problem.clone()).map(|p| Some(ServerLine::Refused(p)));
        }
        let id = read("id")?
            .as_u64()
            .ok_or("an answer's id is not a number")?;
        let outcome = match (object.get("ok"), object.get("error")) {
            (Some(value), _) => Ok(value.clone()),
            (None, Some(problem)) => Err(from(problem.clone())?),
            (None, None) => return Err("an answer with neither ok nor error".to_owned()),
        };
        Ok(Some(ServerLine::Answer(Answer { id, outcome })))
    }
}

/// An answer's `ok` read as the type its request gives.
pub fn answer_as<T: DeserializeOwned>(value: Value) -> Result<T, String> {
    from(value)
}

fn from<T: DeserializeOwned>(value: Value) -> Result<T, String> {
    serde_json::from_value(value).map_err(|e| e.to_string())
}

fn to_value(value: &impl Serialize) -> Value {
    // Our types are structs and enums of strings and numbers: always
    // representable.
    serde_json::to_value(value).unwrap_or(Value::Null)
}

fn single(key: &str, value: Value) -> Value {
    let mut object = Map::new();
    object.insert(key.to_owned(), value);
    Value::Object(object)
}

fn object_of(value: Value) -> Map<String, Value> {
    match value {
        Value::Object(object) => object,
        _ => Map::new(),
    }
}

fn parse_object(line: &str) -> Option<Map<String, Value>> {
    match serde_json::from_str(line) {
        Ok(Value::Object(object)) => Some(object),
        _ => None,
    }
}
