//! The set-apart check (docs/spec/search-mcp.md, section 7; scenario S33):
//! deterministic and local, no model, no network, no I/O. Its rules are
//! data (`rules.toml`, versioned); a message's verdict is the reasons it
//! trips, which the store keeps as bits and masks with the account's
//! settings when an agent asks. A sender the user names and a conversation
//! set apart by hand are the store's, not this crate's.

mod check;
mod fold;
mod rules;

pub use check::{Message, Parsing, Reason, Reasons, Verdict};
pub use fold::fold;
pub use rules::{Rules, RulesError};
