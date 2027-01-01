//! hocus-owl's test bench (foundations.md, section 8), for every crate's
//! tests: a sandbox per test, helper programs stopped by their PID, a
//! private D-Bus and keyring, a private Dovecot with "the phone", the fault
//! proxy and its Gmail layer, an SMTP responder, a fake GNOME Online
//! Accounts, a fake Settings portal, and the Gmail gate with the test
//! account's phone.
//! Tests only: it panics, with words that say what is wrong, where a
//! program would handle the error.
//!
//! Start helpers from the test's own thread: their parent-death signal
//! follows the thread that started them, so one started from a thread that
//! ends early would die with it.

pub mod attachments;
#[cfg(target_os = "linux")]
mod confinement;
#[cfg(target_os = "linux")]
mod dbus;
mod dovecot;
mod gate;
mod gmail_layer;
mod gmail_phone;
#[cfg(target_os = "linux")]
mod goa;
mod ours;
#[cfg(target_os = "linux")]
mod portal;
#[cfg(target_os = "linux")]
mod print;
mod process;
mod proxy;
mod sandbox;
mod seed;
mod smtp;
mod tokens;

pub use confinement::{
    Confine, Probe, check_serving_layer, namespaces_refused_here, probe_confinement,
    probe_confinement_with,
};
#[cfg(target_os = "linux")]
pub use dbus::{ForeignBus, PrivateBus, PrivateKeyring, connect};
pub use dovecot::{
    ALL_MAIL, Dovecot, DovecotSetup, PASSWORD, Phone, SPECIAL_USE, USER, alive, fixture,
    fixture_messages,
};
pub use gate::{
    NoTestAccount, TEST_LABEL, developer_session_bus, gmail_test_account, labelled_test_account,
    test_account_from,
};
pub use gmail_layer::{
    APPENDLIMIT, Gmail, GmailControl, LIMITED, Locale, Refusal, XOAUTH2_CHALLENGE, XOAUTH2_REFUSED,
    base64_decode, base64_encode, gmail_msgid, keyword_label, label_keyword,
};
pub use gmail_phone::{GmailPhone, RawGmail, small_mail};
#[cfg(target_os = "linux")]
pub use goa::{FakeGoa, GOA_NAME, GOA_PATH, GoaAccount};
pub use ours::ours;
#[cfg(target_os = "linux")]
/// The confinement layer the bench's checks speak of (owl-confine's).
pub use owl_confine::Layer;
#[cfg(target_os = "linux")]
pub use portal::{ColorScheme, FakePortal, PORTAL_NAME, PORTAL_PATH};
#[cfg(target_os = "linux")]
pub use print::{Dialog, FakePrint, PRINT_TOKEN, Printed};
pub use process::{Helper, MissingProgram, die_with_parent, find_program, program, reaped};
pub use proxy::{Command, Direction, Event, Proxy};
pub use sandbox::Sandbox;
pub use seed::Snapshot;
pub use smtp::{Act, Fate, GMAIL_SIZE, Received, Smtp, SmtpLine, SmtpSetup, SmtpTls, Step};
pub use tokens::Tokens;
