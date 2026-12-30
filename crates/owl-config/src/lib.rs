//! Where hocus-owl keeps things, and its configuration file
//! (foundations.md, sections 2 and 7). Only the background process writes
//! the file; every program reads the paths.

mod config;
mod file;
mod merge;
mod paths;
pub mod program;

pub use config::{
    Account, AddressState, Agents, Appearance, Colour, Config, InvalidColour, Presence, Provider,
    SendAddress, SendingAs, SignInMethod, SmtpTls, Spelling, WindowSettings,
};
pub use file::{ConfigError, ConfigFile};
pub use paths::{Paths, PathsError};
