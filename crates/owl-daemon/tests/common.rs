//! What the background process's tests share, from owl-harness: a sandbox
//! with a configuration, stores of invented mail, the daemon started from
//! `cargo programs`' build, and clients on its socket.

pub use owl_harness::{
    Bench, Daemon, HOLD, LOOK, Seeder, Setting, UNDO, UPLOADS, WAIT, account, crlf, id,
};
