//! The crate's integration tests: one program, each test file a module.

#![allow(
    clippy::unwrap_used,
    clippy::expect_used,
    clippy::panic,
    clippy::indexing_slicing,
    reason = "a test fails by panicking"
)]

mod body;
mod common;
mod date;
mod forward;
mod headers;
mod mailto;
mod quote;
mod read_back;
mod reply;
mod rich;
mod signature;
