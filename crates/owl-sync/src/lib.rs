//! One account's sync (copy.md sections 5 to 7): opening a signed-in
//! session ([`Opener`]), with one new token after a refusal and never a
//! loop, and what stops an account, in plain words ([`Stopped`]); the
//! survey before the first copy ([`survey`]); the first copy itself
//! ([`Copy`]), under the budget of its store's ledger; and conversations
//! ([`threads`]).

pub mod clock;
mod copy;
mod message;
mod open;
mod storage;
pub mod survey;
pub mod threads;

pub use clock::{Clock, SystemClock};
pub use copy::{Copy, CopyError, Outcome, Settings, set_paused};
pub use message::HEADER_FIELDS;
pub use open::{Opened, Opener, Stopped};
pub use storage::{Gone, Storage, StoreThread};
pub use survey::{Survey, survey};
