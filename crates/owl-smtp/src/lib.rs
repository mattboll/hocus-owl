//! The SMTP connection (writing.md, sections 6 and 12; opening.md section
//! 3.2): TLS from the first byte (465) or after `STARTTLS` (587), never
//! without; `AUTH XOAUTH2` or `AUTH PLAIN`, only as offered; lettre 0.11's
//! `AsyncSmtpConnection` over our own stream (`connect_with_transport`),
//! its steps driven one by one (`MAIL`, each `RCPT`, `DATA`, the message),
//! so the sender knows which step a failure follows, and whether the
//! message's final dot went (SYNC-20). lettre's own `send`, TLS and message
//! builder are not used.
//!
//! Every byte written goes through the [`guard`], in every build, against
//! the outbox record the session was opened for: the last wall behind the
//! types, since a send needs a record, which needs the window's gesture.
//! It counts SMTP's verbs in the account's [`owl_types::Wire`] (`SMTP
//! MAIL`…), which `hocus-owl status --wire` shows.
//!
//! No store: the sender gives the record's envelope, size and blob hash.

mod error;
pub mod guard;
mod session;
mod stream;

pub use error::{Error, Kind, Result};
pub use guard::Submission;
pub use session::{
    Credentials, Offered, Reply, Security, Server, SmtpSession, Timeouts, connect, probe,
};
