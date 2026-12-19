//! The crate's integration tests: one program, each test file a module.

#![allow(
    clippy::unwrap_used,
    clippy::expect_used,
    clippy::panic,
    clippy::indexing_slicing,
    reason = "a test fails by panicking"
)]

mod charsets;
mod common;
mod headers;
mod hidden;
mod jsmime;
mod provenance;
mod structure;
