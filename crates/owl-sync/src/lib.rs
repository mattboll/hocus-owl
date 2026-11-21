//! One account's sync (copy.md sections 5 to 7). For now its first piece:
//! opening a signed-in session ([`Opener`]), with one new token after a
//! refusal and never a loop, and what stops an account, in plain words
//! ([`Stopped`]).

mod open;

pub use open::{Opened, Opener, Stopped};
