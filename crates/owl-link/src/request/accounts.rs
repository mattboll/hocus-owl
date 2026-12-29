//! Adding, signing in, copying, catching up and removing an account.

use std::fmt;

use owl_config::{Colour, Presence, SignInMethod, SmtpTls};
use owl_types::{AccountId, LocalId};
use serde::{Deserialize, Serialize};

/// An account's request.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(tag = "req", rename_all = "snake_case")]
pub enum AccountRequest {
    /// Every file of the account's store hashed, the damaged marked (`hocus-owl
    /// check`): [`CheckAnswer`](crate::CheckAnswer). Reads the whole store.
    Check { account: AccountId },
    /// A new account, written to the configuration (and its app password to the
    /// keyring) by the background process alone, the store opened with the
    /// survey's facts. Nothing is copied before `start_copy`:
    /// [`AddAccountAnswer`](crate::AddAccountAnswer). Adding an address already
    /// there keeps its id.
    AddAccount(AddAccount),
    /// The user's go after the survey's facts:
    /// [`StartCopyAnswer`](crate::StartCopyAnswer).
    StartCopy { account: AccountId },
    /// The copy panel's pause or resume, kept across restarts:
    /// [`CopyAnswer`](crate::CopyAnswer). New mail and changes keep coming
    /// (copy.md, choice 4).
    Copy {
        account: AccountId,
        action: CopyAction,
    },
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
    /// [`Reason`](owl_types::Reason) when it has one.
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
