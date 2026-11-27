//! The IMAP client (copy.md sections 3 and 4): TLS, the wire guard,
//! sessions, Gmail's items, error classes. The copy changes nothing on any
//! server: a closed [`ReadSession`] first, then the [`guard`] on every byte
//! written, in every build. Gestures go through the [`GestureSession`]
//! alone (triage.md section 12): its own closed list of commands, and its
//! connection's guard reading their arguments.
//!
//! On async-imap, whose parser (imap-proto) reads Gmail's `X-GM-*` items.
//! The library logs through the `log` crate, the LOGIN line included at
//! trace level: nothing here bridges `log` to the program's logs, and
//! nothing may.

mod connect;
mod error;
mod fetch;
mod gesture;
pub mod guard;
mod session;
mod stream;

/// Modified UTF-7, shared with the store's readers: [`owl_types::utf7`].
pub use owl_types::utf7;

pub use connect::{Credentials, Server, Timeouts, connect, connect_gestures, probe};
pub use error::{Action, Class, Error, Kind, Result};
pub use fetch::{Fetched, InternalDate, Item};
pub use gesture::{
    Appended, Archive, CopyUid, Created, Deleted, Delta, Flag, GestureSession, Label, Moved, Owned,
    SentFolder, Stored, uid_set,
};
pub use guard::{Wire, WireCounts};
pub use session::{
    Examined, Fetching, Idled, Mailbox, MailboxStatus, Notices, Quota, ReadSession, Role, Selected,
};
pub use stream::Heard;
