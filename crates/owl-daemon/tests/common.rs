//! What the background process's tests share, from owl-harness: a sandbox
//! with a configuration, stores of invented mail, the daemon started from
//! `cargo programs`' build, and clients on its socket.

pub use owl_harness::{
    Bench, Daemon, Seeder, Setting, WAIT, account, crlf, hello, hocus_owl, hocus_owl_with, id,
};
