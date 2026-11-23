//! The reader (docs/spec/window-reading.md, section 6; decision 0003):
//! every mail body is drawn by `hocus-owl-reader`, Blitz in a process of
//! its own, in user and network namespaces where the system allows them,
//! with no network code. As a library, its protocol and the client the
//! window runs it with; the engine (Blitz, the cleaning step) builds with
//! the `engine` feature, for the program; the sanitizer alone, which a
//! reply's quote goes through too (writing.md, section 5), with
//! `sanitize`.

pub mod client;
pub mod fonts;
pub mod protocol;

#[cfg(feature = "engine")]
pub mod engine;
#[cfg(feature = "sanitize")]
pub mod sanitize;

pub use client::{Events, PROGRAM, Reader, Requests};
pub use protocol::{
    Body, ErrorCode, Event, Isolation, LaidOut, Link, Load, PointerKind, Rect, Request, Theme, Tile,
};
