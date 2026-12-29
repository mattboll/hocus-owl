//! The protocol's messages (foundations.md, section 5): one JSON object a
//! line. A client says hello; the background process welcomes it or
//! refuses it; then requests, each answered by its `id`, and events pushed
//! between the answers.
//!
//! Adding a request, a field or an event keeps [`PROTOCOL`]: unknown
//! fields are ignored, an unknown request is answered `unknown_request`,
//! an unknown event is skipped. Anything else bumps it.

use std::collections::BTreeMap;
use std::path::PathBuf;
use std::sync::LazyLock;

use owl_types::{
    AccountId, Actor, AgentName, ConversationId, GestureKind, LocalId, Origin, OutboxId, Reason,
    RecordState,
};
use serde::de::DeserializeOwned;
use serde::{Deserialize, Serialize};
use serde_json::{Map, Value};

pub use crate::request::Request;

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
        crate::test_switch::var(TEST_VERSION)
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
