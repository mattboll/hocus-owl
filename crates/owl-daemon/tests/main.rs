//! The crate's integration tests: one program, each test file a module.
//! They start `hocus-owl-daemon` and `hocus-owl` as built by `cargo
//! programs`, in the bench's sandbox.

#![allow(
    clippy::unwrap_used,
    clippy::expect_used,
    clippy::panic,
    clippy::indexing_slicing,
    reason = "a test fails by panicking"
)]

mod accounts;
mod add_account;
mod apart;
mod common;
mod cut_off;
mod drafts;
mod extract;
mod gestures;
mod left_open;
mod link;
mod lock;
mod mailto;
mod notifications;
mod notify;
mod outbox;
mod prune;
mod reading;
mod rich;
mod send_as;
mod session;
mod signatures;
mod signin;
mod status;
mod sync;
mod tasks;
mod tray;
mod unsubscribe;
mod upgrade;
mod user_requests;
mod window;
