//! The read-only IMAP client (copy.md sections 3 and 4): TLS, the wire
//! guard, sessions, Gmail's items, error classes. Sprint 3 changes nothing
//! on any server: a closed [`ReadSession`] first, then the [`guard`] on
//! every byte written, in every build.
//!
//! On async-imap, whose parser (imap-proto) reads Gmail's `X-GM-*` items.
//! The library logs through the `log` crate, the LOGIN line included at
//! trace level: nothing here bridges `log` to the program's logs, and
//! nothing may.

mod connect;
mod error;
mod fetch;
pub mod guard;
mod session;
mod stream;
pub mod utf7;

pub use connect::{Credentials, Server, Timeouts, connect, probe};
pub use error::{Action, Class, Error, Kind, Result};
pub use fetch::{Fetched, InternalDate, Item};
pub use guard::{Wire, WireCounts};
pub use session::{
    Examined, Fetching, Idled, Mailbox, MailboxStatus, Notices, Quota, ReadSession, Role,
};
pub use stream::Heard;
