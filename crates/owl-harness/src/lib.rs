//! What the tests of the background process and of the MCP server share
//! (tests only): a sandbox with a configuration, stores of invented mail
//! written before the daemon runs, the daemon started from `cargo
//! programs`' build and stopped by its PID, clients on its socket, and
//! `hocus-owl` run as a person would.
//!
//! It panics, with words that say what is wrong, where a program would
//! handle the error.

mod bench;
mod cli;
mod daemon;
mod seed;

use std::time::Duration;

use owl_link::{Hello, PROTOCOL};
use owl_types::{AccountId, AgentName, Origin};

pub use bench::{Bench, Setting, account};
pub use cli::{hocus_owl, hocus_owl_with};
pub use daemon::Daemon;
use seed::Mail;
pub use seed::{Seeder, crlf};

/// How long a daemon has to start, or to stop.
pub const WAIT: Duration = Duration::from_secs(10);

pub fn id(name: &str) -> AccountId {
    AccountId::try_from(name.to_owned()).unwrap()
}

/// A client's hello: the user's program `client`, or an MCP server
/// speaking for `agent`.
pub fn hello(client: Origin, agent: Option<&str>) -> Hello {
    Hello {
        protocol: PROTOCOL,
        client,
        agent: agent.map(|a| AgentName::new(a).unwrap()),
    }
}
