//! The read-only IMAP client (copy.md sections 3 and 4): TLS, the wire
//! guard, sessions, Gmail's items, error classes.

mod error;
pub mod guard;
pub mod utf7;

pub use error::{Action, Class, Error, Kind, Result};
pub use guard::{Wire, WireCounts};
