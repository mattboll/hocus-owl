//! The crate's integration tests: one program, each test file a module.
//! They run `hocus-owl-extract` as built by `cargo programs`.

#![allow(
    clippy::unwrap_used,
    clippy::expect_used,
    clippy::panic,
    clippy::indexing_slicing,
    reason = "a test fails by panicking"
)]

mod calendar;
mod confinement;
mod worker;
