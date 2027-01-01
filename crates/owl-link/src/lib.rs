//! The local socket between hocus-owl's programs and its background
//! process (foundations.md, section 5): the protocol's messages, JSON
//! lines of at most 1 MiB, the handshake and its protocol number, a client
//! and a server half on tokio, the peer's user id checked. No business
//! logic: the background process's [`Handler`] answers; nothing here knows
//! SQLite.

#[cfg(target_os = "linux")]
pub mod children;
pub mod client;
pub mod drafts;
mod frame;
pub mod message;
mod names;
pub mod reading;
pub mod request;
pub mod server;
pub mod signatures;
pub mod test_switch;
pub mod window;

pub use client::{CallError, Client, LinkError};
pub use drafts::{
    AgentAttachment, AgentDraftAnswer, ConversationDraft, DiscardAnswer, DraftAnswer, DraftChoice,
    DraftEvent, DraftFieldsLine, DraftFile, DraftSavedAnswer, KeptHere, OutboxAction, OutboxAnswer,
    OutboxEvent, SendAnswer, StagedAnswer, UnsubscribeAnswer,
};
pub use frame::{Read, read_line, write_line};
pub use message::{
    AccountStatus, AddAccountAnswer, Answer, BudgetStatus, CheckAnswer, ClientLine, CopyAnswer,
    CopyFacts, CopyStatus, Event, GestureAnswer, GestureEvent, Hello, Kinds, MAX_LINE,
    NotificationsStatus, PROTOCOL, Phase, Problem, PrunedStatus, QuotaFacts, ServerLine,
    SetApartAnswer, ShowPlace, ShowSheet, Speaker, StartCopyAnswer, StatusAnswer, StoreAt,
    SubscribeAnswer, SyncState, SyncStatus, TEST_VERSION, UndoAnswer, Unread, VERSION, Welcome,
    WireStatus, answer_as, code, version,
};
/// A record's state, as the `gesture` event says it.
pub use owl_types::RecordState;
pub use reading::{
    AccountRights, AccountsAnswer, AgentsRightsAnswer, AttachmentBrief, AttachmentFound,
    AttachmentTextAnswer, AttachmentsAnswer, Authentication, ChangeAnswer, ChangesAnswer,
    ConversationAnswer, Count, Found, FoundConversation, HIDDEN_WARNING, Hidden, LeftOut,
    LinkAnswer, MessageAnswer, MessageStub, NOTE, Person, Provenance, SearchAnswer, SetApartCounts,
    SetApartListAnswer, SetApartListed, Stub, TextCut, WholeMessage,
};
pub use request::{
    AccountRequest, AddAccount, AppPassword, CopyAction, DraftRequest, GestureRequest,
    ReadingRequest, Request, SettingsRequest, WindowRequest,
};
pub use server::{Handler, Peer, Server};
pub use signatures::{
    FoundSignature, GmailSignatureAnswer, SignatureImageFrom, SignatureImageLine,
    SignatureKeptAnswer, SignatureRemote, SignatureRemoved,
};
pub use window::{
    AccountSettings, DamagedAnswer, DesktopAccount, DesktopAccountsAnswer, DoneAnswer,
    FetchNowAnswer, FoundBy, FoundServer, FoundSmtp, GoogleKind, ReportAnswer, ShowAnswer,
    SurveyEvent, TrySignInAnswer,
};
