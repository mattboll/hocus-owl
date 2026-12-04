//! The crate's integration tests: one program, each test file a module.
//! They run `hocus-owl mcp` and `hocus-owl-daemon` as built by `cargo
//! programs`, in the bench's sandbox.

mod common;
mod drafts;
mod end_to_end;
mod gmail;
mod mcp;
mod tidy;
