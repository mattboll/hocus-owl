//! The reader (docs/spec/window-reading.md, section 6; decision 0003):
//! every mail body is drawn by `hocus-owl-reader`, Blitz in a process of
//! its own, in user and network namespaces where the system allows them,
//! with no network code. As a library, its protocol and the client the
//! window runs it with; the engine (Blitz, the cleaning step) builds with
//! the `engine` feature, for the program.

pub mod client;
pub mod find;
pub mod fonts;
pub mod protocol;

#[cfg(feature = "engine")]
pub mod engine;

pub use client::{Events, FONT_ENV, PROGRAM, Reader, Requests, font_env};
pub use protocol::{
    Body, ErrorCode, Event, Find, FoldLine, History, Isolation, LaidOut, Link, Load, MAX_PDF,
    Paper, PointerKind, Print, PrintMail, Rect, Request, Theme, Tile,
};
