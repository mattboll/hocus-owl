//! The crate's integration tests: one program, each test file a module.

#![allow(
    clippy::unwrap_used,
    clippy::expect_used,
    clippy::panic,
    clippy::indexing_slicing,
    reason = "a test fails by panicking"
)]

mod apart;
mod blobs;
mod common;
mod copy;
mod corpus;
mod crash;
mod drafts;
mod erase;
mod facts;
mod gestures;
mod important;
mod invitations;
mod journal;
mod later;
mod lists;
mod new_since;
mod notify;
mod people;
mod prune;
mod query;
mod schema;
mod search;
