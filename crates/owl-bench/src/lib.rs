//! hocus-owl's test bench (foundations.md, section 8), for every crate's
//! tests: a sandbox per test, helper programs stopped by their PID, a
//! private D-Bus and keyring, a private Dovecot with "the phone", the fault
//! proxy, a fake GNOME Online Accounts, and the Gmail gate. Tests only: it
//! panics, with words that say what is wrong, where a program would handle
//! the error.
//!
//! Start helpers from the test's own thread: their parent-death signal
//! follows the thread that started them, so one started from a thread that
//! ends early would die with it.

mod dbus;
mod dovecot;
mod gate;
mod goa;
mod ours;
mod process;
mod proxy;
mod sandbox;

pub use dbus::{ForeignBus, PrivateBus, PrivateKeyring, connect};
pub use dovecot::{
    Dovecot, DovecotSetup, PASSWORD, Phone, SPECIAL_USE, USER, alive, fixture, fixture_messages,
};
pub use gate::{NoTestAccount, gmail_test_account, test_account_from};
pub use goa::{FakeGoa, GOA_NAME, GOA_PATH, GoaAccount, Tokens};
pub use ours::ours;
pub use process::{Helper, MissingProgram, find_program, program};
pub use proxy::{Direction, Event, Proxy};
pub use sandbox::Sandbox;
