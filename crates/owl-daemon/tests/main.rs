//! The crate's integration tests: one program, each test file a module.
//! They start `hocus-owl-daemon` and `hocus-owl` as built by `cargo
//! programs`, in the bench's sandbox.

mod accounts;
mod common;
mod link;
mod lock;
mod status;
