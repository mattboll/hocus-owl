use std::fmt;

use serde::{Deserialize, Serialize};

/// Plain words for people about an account, shown by the window and by
/// `hocus-owl status`. They name the account, its address included, so
/// they are never logged: their `Debug` says nothing of them, and only
/// [`Words::as_str`] and `Display` give them.
///
/// Words that say one of copy.md section 5's cases carry it, its
/// [`Reason`]: the window says the case in the session's language and
/// offers what mends it, the background process's English words aside.
#[derive(Clone, PartialEq, Eq)]
pub struct Words {
    text: String,
    reason: Option<Reason>,
}

impl Words {
    pub fn new(words: impl Into<String>) -> Words {
        Words {
            text: words.into(),
            reason: None,
        }
    }

    /// Words saying the case `reason`.
    pub fn of(reason: Reason, words: impl Into<String>) -> Words {
        Words {
            text: words.into(),
            reason: Some(reason),
        }
    }

    pub fn as_str(&self) -> &str {
        &self.text
    }

    /// The case they say, when they say one of copy.md section 5's.
    pub fn reason(&self) -> Option<Reason> {
        self.reason
    }
}

impl fmt::Display for Words {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.write_str(&self.text)
    }
}

impl fmt::Debug for Words {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self.reason {
            Some(reason) => write!(f, "Words({}: …)", reason.as_str()),
            None => f.write_str("Words(…)"),
        }
    }
}

/// Why an account cannot go on as it would (window-reading.md, section 14;
/// copy.md section 5): the sync's `reason`, the key of its words in the
/// catalogue, and the stable code of a refused sign-in.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum Reason {
    /// `AttentionNeeded` in GNOME's accounts, or Google refused the token
    /// twice.
    GoaAttention,
    /// No account of GNOME's for the address.
    GoaMissing,
    /// Mail turned off for the account in GNOME's accounts.
    GoaMailOff,
    /// The server refused the app password.
    PasswordRefused,
    /// Gmail wants an app password, not the account's password.
    AppPasswordRequired,
    /// IMAP turned off in Gmail's settings.
    ImapOff,
    /// Too many connections of the account, the phone's included.
    Connections,
    /// The server's certificate could not be verified.
    Certificate,
    /// The copy fetched its budget of the rolling 24 hours.
    Budget,
    /// The server paused the account's downloads.
    ServerLimit,
    /// A bug of hocus-owl: the wire guard refused a command, or worse.
    Bug,
}

impl Reason {
    pub const ALL: [Reason; 11] = [
        Reason::GoaAttention,
        Reason::GoaMissing,
        Reason::GoaMailOff,
        Reason::PasswordRefused,
        Reason::AppPasswordRequired,
        Reason::ImapOff,
        Reason::Connections,
        Reason::Certificate,
        Reason::Budget,
        Reason::ServerLimit,
        Reason::Bug,
    ];

    /// As the link writes it: `goa_attention`, `password_refused`…
    pub const fn as_str(self) -> &'static str {
        match self {
            Reason::GoaAttention => "goa_attention",
            Reason::GoaMissing => "goa_missing",
            Reason::GoaMailOff => "goa_mail_off",
            Reason::PasswordRefused => "password_refused",
            Reason::AppPasswordRequired => "app_password_required",
            Reason::ImapOff => "imap_off",
            Reason::Connections => "connections",
            Reason::Certificate => "certificate",
            Reason::Budget => "budget",
            Reason::ServerLimit => "server_limit",
            Reason::Bug => "bug",
        }
    }

    /// The reason a problem's code names: a refused sign-in's code is its
    /// reason.
    pub fn from_code(code: &str) -> Option<Reason> {
        Reason::ALL.into_iter().find(|r| r.as_str() == code)
    }
}
