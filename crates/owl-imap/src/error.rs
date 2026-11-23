//! Errors, and what they mean for whoever retries (SYNC-52): one enum of
//! classes, from the response code, the status and Gmail's texts.
//!
//! An error never carries what a server said in full, nor a mailbox's
//! name: a text can hold a label or an address, and logs hold neither.

use std::fmt;
use std::io;
use std::time::Duration;

/// What went wrong, during which command.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Error {
    kind: Kind,
    during: &'static str,
}

/// What happened.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum Kind {
    /// The server could not be reached, or the connection broke.
    Offline(io::ErrorKind),
    /// Nothing came back within the time a live server answers in.
    DeadLink,
    /// The server ended the connection.
    Closed,
    /// The server's certificate could not be verified: nothing was sent.
    Certificate,
    /// TLS failed otherwise.
    Tls,
    /// Plaintext asked for a server that is not on this machine.
    NotLoopback,
    /// The credentials were refused, or have expired.
    AuthenticationFailed,
    /// Gmail wants an app password, not the account's password.
    AppPasswordRequired,
    /// IMAP is turned off in the account's settings.
    ImapDisabled,
    /// Too many connections to the account, the phone's included.
    TooManyConnections,
    /// Gmail's bandwidth or command limit, `[OVERQUOTA]`, `[LIMIT]`.
    Limited,
    /// The server is unavailable for now (`[UNAVAILABLE]`, `[INUSE]`,
    /// `[SERVERBUG]`).
    Unavailable,
    /// What the command names does not exist (`[NONEXISTENT]`,
    /// `[TRYCREATE]`).
    Nonexistent,
    /// Another `NO`, without a code we know.
    No { code: Option<String> },
    /// The server called the command malformed: our bug.
    Bad,
    /// The wire guard would not write a command: our bug.
    Refused { verb: String },
    /// An answer the parser cannot read.
    Unreadable,
    /// A use of the session that cannot be right: our bug.
    Misuse(&'static str),
}

/// What the caller does about it (SYNC-52).
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum Class {
    /// Try again, not before `after`, with the account's own backoff.
    Retry { after: Duration },
    /// The credentials need renewing: one new token at most, then the user.
    Reauth,
    /// Only the user can mend it.
    UserAction(Action),
    /// The account is throttled: stop everything, IDLE included, for at
    /// least this long (one hour, doubling, copy.md section 6).
    Limited { at_least: Duration },
    /// What the command was for no longer applies.
    Moot,
    /// A bug of ours: the account stops, in error.
    Bug,
}

/// What the user must do.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Action {
    /// Turn IMAP on in the account's settings (Gmail: Forwarding and
    /// POP/IMAP).
    TurnImapOn,
}

/// A certificate refused is not tried again soon (copy.md section 5).
const CERTIFICATE_RETRY: Duration = Duration::from_secs(30 * 60);
/// "Too many connections": the work connection alone, polling every two
/// minutes (copy.md section 7).
const CROWDED_RETRY: Duration = Duration::from_secs(2 * 60);
/// Gmail's limits: an hour first (copy.md section 6).
const LIMITED_FOR: Duration = Duration::from_secs(60 * 60);

impl Error {
    pub(crate) fn new(kind: Kind, during: &'static str) -> Error {
        Error { kind, during }
    }

    /// A use of a session that cannot be right, found by its caller.
    pub fn misuse(what: &'static str, during: &'static str) -> Error {
        Error::new(Kind::Misuse(what), during)
    }

    pub fn kind(&self) -> &Kind {
        &self.kind
    }

    /// The command it happened in (`EXAMINE`, `UID FETCH`, `connect`…).
    pub fn during(&self) -> &'static str {
        self.during
    }

    pub fn class(&self) -> Class {
        match &self.kind {
            Kind::Offline(_) | Kind::DeadLink | Kind::Closed | Kind::Tls | Kind::Unavailable => {
                Class::Retry {
                    after: Duration::ZERO,
                }
            }
            // A `NO` we cannot read: the account's backoff spaces the tries.
            Kind::No { .. } => Class::Retry {
                after: Duration::ZERO,
            },
            Kind::Certificate => Class::Retry {
                after: CERTIFICATE_RETRY,
            },
            Kind::TooManyConnections => Class::Retry {
                after: CROWDED_RETRY,
            },
            Kind::AuthenticationFailed | Kind::AppPasswordRequired => Class::Reauth,
            Kind::ImapDisabled => Class::UserAction(Action::TurnImapOn),
            Kind::Limited => Class::Limited {
                at_least: LIMITED_FOR,
            },
            Kind::Nonexistent => Class::Moot,
            Kind::NotLoopback
            | Kind::Bad
            | Kind::Refused { .. }
            | Kind::Unreadable
            | Kind::Misuse(_) => Class::Bug,
        }
    }

    /// A server's `NO` or `BYE`, read from its code and its text. `login`
    /// says whether it answered a sign-in, where a `NO` without a code
    /// means the credentials.
    pub(crate) fn from_server(text: &str, login: bool, during: &'static str) -> Error {
        Error::new(said(text, login), during)
    }
}

/// What a server's `NO` or `BYE` text means. Gmail's texts first: they come
/// with `[ALERT]` or no code at all.
fn said(text: &str, login: bool) -> Kind {
    let lower = text.to_ascii_lowercase();
    let gmail: [(&str, Kind); 7] = [
        ("bandwidth limits", Kind::Limited),
        (
            "too many simultaneous connections",
            Kind::TooManyConnections,
        ),
        ("not enabled for imap", Kind::ImapDisabled),
        ("imap access is disabled", Kind::ImapDisabled),
        (
            "application-specific password required",
            Kind::AppPasswordRequired,
        ),
        ("web login required", Kind::AuthenticationFailed),
        ("log in via your web browser", Kind::AuthenticationFailed),
    ];
    for (words, kind) in gmail {
        if lower.contains(words) {
            return kind;
        }
    }
    let code = code(text);
    match code.as_deref() {
        Some("AUTHENTICATIONFAILED" | "AUTHORIZATIONFAILED" | "EXPIRED") => {
            Kind::AuthenticationFailed
        }
        Some("UNAVAILABLE" | "INUSE" | "SERVERBUG") => Kind::Unavailable,
        Some("OVERQUOTA" | "LIMIT") => Kind::Limited,
        Some("NONEXISTENT" | "TRYCREATE") => Kind::Nonexistent,
        Some("CLIENTBUG" | "PRIVACYREQUIRED") => Kind::Bad,
        _ if login => Kind::AuthenticationFailed,
        _ => Kind::No { code },
    }
}

/// The response code at the start of a text (`[UNAVAILABLE] …`), its atom
/// only: never its arguments.
fn code(text: &str) -> Option<String> {
    let inner = text.trim_start().strip_prefix('[')?;
    let end = inner.find([']', ' '])?;
    let atom = &inner[..end];
    (!atom.is_empty() && atom.bytes().all(|b| b.is_ascii_alphanumeric() || b == b'-'))
        .then(|| atom.to_ascii_uppercase())
}

impl fmt::Display for Error {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        let what = match &self.kind {
            Kind::Offline(kind) => return write!(f, "{}: offline ({kind})", self.during),
            Kind::DeadLink => "no answer in time",
            Kind::Closed => "the server closed the connection",
            Kind::Certificate => "the server's certificate could not be verified",
            Kind::Tls => "TLS failed",
            Kind::NotLoopback => "plaintext refused: the server is not on this machine",
            Kind::AuthenticationFailed => "the credentials were refused",
            Kind::AppPasswordRequired => "an app password is required",
            Kind::ImapDisabled => "IMAP is turned off for the account",
            Kind::TooManyConnections => "too many connections to the account",
            Kind::Limited => "the account is throttled",
            Kind::Unavailable => "the server is unavailable for now",
            Kind::Nonexistent => "no such mailbox",
            Kind::No { code: Some(code) } => return write!(f, "{}: refused [{code}]", self.during),
            Kind::No { code: None } => "refused",
            Kind::Bad => "the server called the command malformed",
            Kind::Refused { verb } => {
                return write!(
                    f,
                    "{}: refused to send a changing command ({verb}): a bug",
                    self.during
                );
            }
            Kind::Unreadable => "an answer that cannot be read",
            Kind::Misuse(what) => return write!(f, "{}: {what}: a bug", self.during),
        };
        write!(f, "{}: {what}", self.during)
    }
}

impl std::error::Error for Error {}

pub type Result<T> = std::result::Result<T, Error>;

#[cfg(test)]
mod tests {
    use super::*;

    fn class(text: &str, login: bool) -> Class {
        Error::from_server(text, login, "test").class()
    }

    #[test]
    fn gmail_s_texts_are_classified() {
        let hour = Duration::from_secs(3600);
        assert_eq!(
            class(
                "Account exceeded command or bandwidth limits. (Failure)",
                false
            ),
            Class::Limited { at_least: hour }
        );
        assert_eq!(
            class("Too many simultaneous connections. (Failure)", true),
            Class::Retry {
                after: CROWDED_RETRY
            }
        );
        assert_eq!(
            class(
                "Your account is not enabled for IMAP use. Please visit your Gmail settings page and enable your account for IMAP access. (Failure)",
                true
            ),
            Class::UserAction(Action::TurnImapOn)
        );
        assert_eq!(
            class(
                "Application-specific password required: https://support.google.com/accounts/answer/185833 (Failure)",
                true
            ),
            Class::Reauth
        );
        assert_eq!(
            class("[AUTHENTICATIONFAILED] Invalid credentials (Failure)", true),
            Class::Reauth
        );
        assert_eq!(
            class(
                "[WEBALERT https://accounts.google.com/x] Web login required.",
                true
            ),
            Class::Reauth
        );
    }

    #[test]
    fn rfc_5530_codes_are_classified() {
        let now = Class::Retry {
            after: Duration::ZERO,
        };
        assert_eq!(
            class(
                "[UNAVAILABLE] Temporary System Problem. Try again later",
                false
            ),
            now
        );
        assert_eq!(class("[INUSE] busy", false), now);
        assert_eq!(
            class("[OVERQUOTA] x", false),
            Class::Limited {
                at_least: LIMITED_FOR
            }
        );
        assert_eq!(
            class("[NONEXISTENT] Unknown Mailbox: x (Failure)", false),
            Class::Moot
        );
        assert_eq!(class("[CLIENTBUG] no", false), Class::Bug);
        assert_eq!(class("[EXPIRED] gone", false), Class::Reauth);
        // A `NO` without a code: the credentials at sign-in, else a retry.
        assert_eq!(class("Login failed.", true), Class::Reauth);
        assert_eq!(class("Something odd", false), now);
    }

    #[test]
    fn errors_never_show_the_server_s_text() {
        let error = Error::from_server(
            "[NONEXISTENT] Unknown Mailbox: Projets (Failure)",
            false,
            "EXAMINE",
        );
        assert!(!error.to_string().contains("Projets"), "{error}");
        let error = Error::from_server("[WHATEVER ada@example.com] no", false, "EXAMINE");
        assert_eq!(
            error.kind(),
            &Kind::No {
                code: Some("WHATEVER".to_owned())
            }
        );
        assert!(!error.to_string().contains("example"), "{error}");
    }
}
