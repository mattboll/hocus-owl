//! The answers of the window's requests (window-reading.md, sections 8, 9
//! and 14): adding an account, its settings, its removal, the states'
//! report. The background process writes every setting; these say what it
//! now holds, never the window's guess.

use owl_config::{Colour, Presence, Provider, SendAddress, SignInMethod, SmtpTls};
use owl_types::AccountId;
use serde::{Deserialize, Serialize};

use crate::message::{CopyFacts, Problem};

fn is_false(b: &bool) -> bool {
    !*b
}

fn is_by_port(tls: &SmtpTls) -> bool {
    *tls == SmtpTls::ByPort
}

/// An account's settings, for the user's programs (never an agent's):
/// what the settings sheet shows.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct AccountSettings {
    pub address: String,
    /// The name mail sent shows beside the address; empty for none.
    #[serde(default, skip_serializing_if = "String::is_empty")]
    pub display_name: String,
    /// Plain text under each new mail and reply, after `-- `; empty for
    /// none.
    #[serde(default, skip_serializing_if = "String::is_empty")]
    pub signature: String,
    /// Its other addresses (richer-writing.md section 3.5).
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub addresses: Vec<SendAddress>,
    pub colour: Colour,
    pub presence: Presence,
    pub provider: Provider,
    pub sign_in: SignInMethod,
    /// `host:port`, for an IMAP server's account.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub server: Option<String>,
    /// Its submission server, `host:port`, for a plain account; empty, it
    /// sends nothing.
    #[serde(default, skip_serializing_if = "String::is_empty")]
    pub smtp: String,
    /// How `smtp`'s TLS begins, as kept.
    #[serde(default, skip_serializing_if = "is_by_port")]
    pub smtp_tls: SmtpTls,
    /// The name it signs in with, when not its address.
    #[serde(default, skip_serializing_if = "String::is_empty")]
    pub user: String,
    /// Removed, its copy kept: read-only, never connected.
    #[serde(default, skip_serializing_if = "is_false")]
    pub kept: bool,
    pub set_apart_secrets: bool,
    pub set_apart_confidential: bool,
    pub set_apart_senders: Vec<String>,
    /// Senders whose remote images are always shown.
    pub images_from: Vec<String>,
    /// Where "Lire et ranger" puts mail on a plain server, once found or
    /// chosen ("Ranger met dans : Archives").
    #[serde(default, skip_serializing_if = "String::is_empty")]
    pub archive_folder: String,
}

/// `desktop_accounts`: GNOME's Google accounts with mail.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct DesktopAccountsAnswer {
    /// GNOME's accounts answered: without, the sheet has no such block.
    pub available: bool,
    pub accounts: Vec<DesktopAccount>,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct DesktopAccount {
    /// GNOME's own id of the account, for `try_sign_in`.
    pub goa_account: String,
    /// As GNOME's accounts keep it.
    pub address: String,
    pub kind: GoogleKind,
    /// The hocus-owl account with this address, when there is one: shown
    /// greyed.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub added: Option<AccountId>,
}

/// "Gmail" or "Google Workspace", by the address's domain.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum GoogleKind {
    Gmail,
    Workspace,
}

/// `find_server`'s answer: the IMAP candidate, how it was found, and
/// whether it answered (TLS, then `CAPABILITY`); the submission server
/// beside it.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct FoundServer {
    /// `host:port`.
    pub server: String,
    pub found_by: FoundBy,
    pub answered: bool,
    /// The submission server (opening.md section 3.3).
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub smtp: Option<FoundSmtp>,
}

/// The submission server found from an address: the first candidate that
/// answered (TLS, then `EHLO`), else the first one tried.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct FoundSmtp {
    /// `host:port`.
    pub server: String,
    /// How its TLS begins.
    pub tls: SmtpTls,
    pub found_by: FoundBy,
    pub answered: bool,
}

/// How a server was found from an address (window-reading.md section 8,
/// opening.md section 3.3), in the order they are tried.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum FoundBy {
    /// `gmail.com`, `googlemail.com`.
    Gmail,
    /// DNS SRV (RFC 6186, RFC 8314): `_imaps._tcp`; `_submissions._tcp`,
    /// then `_submission._tcp`.
    Srv,
    /// The domain's mail goes to Google: Google Workspace.
    Mx,
    /// `imap.<domain>:993`; the IMAP host's `smtp.` on 465, then 587.
    Guess,
}

/// `try_sign_in`'s answer: signed in; the survey comes as an event.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct TrySignInAnswer {
    pub attempt: u64,
    /// The server is Gmail ("Gmail : rien ne change").
    pub gmail: bool,
}

/// An attempt's survey: its facts, or why it failed (the attempt is then
/// forgotten).
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct SurveyEvent {
    pub attempt: u64,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub facts: Option<CopyFacts>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub problem: Option<Problem>,
}

/// What happens now, in plain words (English: the CLI's).
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct DoneAnswer {
    pub words: String,
}

/// `fetch_now`'s answer.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct FetchNowAnswer {
    /// Whole now: a `changed` event has told the readers.
    pub whole: bool,
    pub words: String,
}

/// `show_window`'s answer.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum ShowAnswer {
    /// The window connected was told.
    Told,
    /// The window was started.
    Started,
    /// A window started before has not connected yet.
    Starting,
    /// There is no window to start.
    Nothing,
}

/// `report`'s answer: plain text, for the user to paste in a bug.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct ReportAnswer {
    pub report: String,
}

/// `damaged`'s answer.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct DamagedAnswer {
    /// The file is missing or altered: the message is marked damaged.
    pub damaged: bool,
}
