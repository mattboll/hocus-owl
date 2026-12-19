//! The crate's integration tests: one program, each test file a module.

#![allow(
    clippy::unwrap_used,
    clippy::expect_used,
    clippy::panic,
    clippy::indexing_slicing,
    reason = "a test fails by panicking"
)]

mod apart;
mod bench;
mod copy;
mod copy_kills;
mod drafts;
mod facts;
mod gmail;
mod important;
mod keeping;
mod later;
mod outbox;
mod runner;
mod sending;
mod sign_in;
mod spam;
mod threads;
mod trash;
