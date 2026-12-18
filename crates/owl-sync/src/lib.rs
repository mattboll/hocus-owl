//! One account's sync (copy.md sections 5 to 7): opening a signed-in
//! session ([`Opener`]), with one new token after a refusal and never a
//! loop, and what stops an account, in plain words ([`Stopped`]); the
//! survey before the first copy ([`survey`]); the first copy itself
//! ([`Copy`]), under the budget of its store's ledger; keeping up
//! ([`CatchUp`]); one account's whole sync, kept running ([`Runner`]); and
//! conversations ([`threads`]); the messages the user wants whole now
//! ([`Wanted`]); and the set-apart check and the facts
//! where mail is stored ([`apart`], `owl-facts`), with their rescans
//! ([`rescan`]); the gestures' sender ([`Sender`]) and the outbox's, told
//! of new entries by [`Post`].

pub mod apart;
mod catch_up;
pub mod clock;
mod copy;
mod ledger;
mod message;
mod open;
mod post;
pub mod rescan;
mod runner;
mod send;
mod storage;
pub mod survey;
pub mod threads;
mod wanted;

pub use catch_up::{CatchUp, Caught, Which};
pub use clock::{Clock, SystemClock};
pub use copy::{Copy, CopyError, Outcome, Settings, YieldWhen, set_paused};
pub use message::{HEADER_FIELDS, facts_account, whole};
pub use open::{Opened, Opener, Stopped};
pub use post::Post;
pub use runner::{Backoff, Control, RunSettings, Runner, Schedule, State, local_day};
pub use send::{Outbox, Sender, Sent, Watched, check_draft_base};
pub use storage::{Gone, Storage, StoreThread};
pub use survey::{Survey, survey};
pub use wanted::{FetchedNow, Wanted};
