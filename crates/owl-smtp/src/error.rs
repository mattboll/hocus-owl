//! What can go wrong on an SMTP session, by what the sender does about it
//! (writing.md section 6): a negative answer keeps the server's words apart,
//! for people only; whether the final dot went decides between sending
//! again (`deferred`) and never (`unknown`, SYNC-20).

use std::fmt;
use std::io;

use owl_types::SendTrouble;

#[derive(Debug, Clone, PartialEq, Eq)]
pub enum Kind {
    /// No route, refused, reset before anything: the network's.
    Offline(io::ErrorKind),
    /// Nothing moved within the step's time.
    DeadLink,
    /// The server closed the connection.
    Closed,
    Tls,
    /// The server's certificate did not verify: a state of the account in
    /// words, never bypassed.
    Certificate,
    /// On 587, the server offers no `STARTTLS`, or refused it: nothing is
    /// sent without TLS.
    NoStartTls,
    /// The server offers no `AUTH` by this mechanism (`PLAIN`): nothing is
    /// tried, so no refusal is taken for a wrong password.
    NoMechanism(&'static str),
    /// `AUTH` refused: the account's sign-in state (S4).
    SignIn {
        code: u16,
    },
    /// A 4xx: try again later.
    Transient {
        code: u16,
    },
    /// A 5xx: the server will not take it.
    Permanent {
        code: u16,
    },
    /// The wire guard refused a line: never written, a bug of ours (the
    /// account in `error`).
    Refused {
        verb: String,
    },
    /// An answer that is not SMTP.
    Unreadable,
    /// The caller asked what the session never does: a bug.
    Misuse(&'static str),
}

impl fmt::Display for Kind {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            Kind::Offline(kind) => write!(f, "offline ({kind})"),
            Kind::DeadLink => f.write_str("no answer in time"),
            Kind::Closed => f.write_str("the server closed the connection"),
            Kind::Tls => f.write_str("TLS failed"),
            Kind::Certificate => f.write_str("the server's certificate did not verify"),
            Kind::NoStartTls => f.write_str("the server offers no STARTTLS"),
            Kind::NoMechanism(mechanism) => write!(f, "the server offers no AUTH {mechanism}"),
            Kind::SignIn { code } => write!(f, "sign-in refused ({code})"),
            Kind::Transient { code } => write!(f, "refused for now ({code})"),
            Kind::Permanent { code } => write!(f, "refused ({code})"),
            Kind::Refused { verb } => write!(f, "the wire guard refused {verb}"),
            Kind::Unreadable => f.write_str("an answer that is not SMTP"),
            Kind::Misuse(what) => write!(f, "a misuse: {what}"),
        }
    }
}

/// An error, its step, and the server's words apart: they may name an
/// address, so `Display` never shows them and logs never hold them.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Error {
    kind: Kind,
    during: &'static str,
    words: Option<String>,
    after_dot: bool,
}

pub type Result<T> = std::result::Result<T, Error>;

impl Error {
    pub(crate) fn new(kind: Kind, during: &'static str) -> Error {
        Error {
            kind,
            during,
            words: None,
            after_dot: false,
        }
    }

    pub(crate) fn with_words(mut self, words: Option<String>) -> Error {
        self.words = words.filter(|w| !w.is_empty());
        self
    }

    pub(crate) fn after(mut self, dot: bool) -> Error {
        self.after_dot = dot;
        self
    }

    pub fn kind(&self) -> &Kind {
        &self.kind
    }

    /// The step it followed: `connect`, `AUTH`, `MAIL`, `RCPT`, `DATA`,
    /// `message`, `QUIT`.
    pub fn during(&self) -> &'static str {
        self.during
    }

    /// The server's own words, for the outbox's bar: never for logs.
    pub fn words(&self) -> Option<&str> {
        self.words.as_deref()
    }

    /// The message's final dot was written before it: the server may have
    /// it, and it is never sent again by itself (SYNC-20).
    pub fn after_dot(&self) -> bool {
        self.after_dot
    }

    /// A bug of ours, the wire guard's refusal first: the account goes to
    /// `error`, as an IMAP guard's refusal does.
    pub fn is_bug(&self) -> bool {
        matches!(self.kind, Kind::Refused { .. } | Kind::Misuse(_))
    }

    /// What the server lacks for sending, when it answered without it
    /// (opening.md section 3.2): never sent without TLS, never a password
    /// where `PLAIN` is not offered, never a certificate bypassed. `None`
    /// for the network, a refusal, a bug.
    pub fn trouble(&self) -> Option<SendTrouble> {
        match self.kind {
            Kind::NoStartTls | Kind::Tls => Some(SendTrouble::NoTls),
            Kind::NoMechanism(_) => Some(SendTrouble::NoPlain),
            Kind::Certificate => Some(SendTrouble::Certificate),
            _ => None,
        }
    }
}

impl fmt::Display for Error {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        write!(f, "{}: {}", self.during, self.kind)?;
        if self.after_dot {
            f.write_str(", after the final dot")?;
        }
        Ok(())
    }
}

impl std::error::Error for Error {}
