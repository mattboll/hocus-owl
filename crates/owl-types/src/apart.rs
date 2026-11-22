//! The bits of what sets mail apart from agents (search-mcp.md, section
//! 7), as `messages.apart` and each conversation's state keep them: one
//! definition for owl-apart's verdicts, the store's masks and the copy's.

/// A password, a code or a key.
pub const SECRET: u8 = 1;
/// A confidentiality marker.
pub const CONFIDENTIAL: u8 = 2;
/// What could not be checked.
pub const UNSURE: u8 = 4;
/// In a conversation's state only: one of its messages was never checked,
/// or under other rules than the store's.
pub const UNCHECKED: u8 = 8;
/// In a conversation's state only: the user set it apart by hand.
pub const BY_HAND: u8 = 16;
