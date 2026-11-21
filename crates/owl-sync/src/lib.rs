//! One account's sync (copy.md sections 5 to 7). For now its first pieces:
//! opening a signed-in session ([`Opener`]), with one new token after a
//! refusal and never a loop, and what stops an account, in plain words
//! ([`Stopped`]); and the survey before the first copy ([`survey`]).

mod open;
pub mod survey;

pub use open::{Opened, Opener, Stopped};
pub use survey::{Survey, survey};
