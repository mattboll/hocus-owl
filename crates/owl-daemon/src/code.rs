//! The codes of the background process's problems, one list for every
//! request: programs match them, people read the words beside them. The
//! journal's refusals bring their own (`not_allowed`, `nothing_to_undo`…);
//! the link's are `owl_link::code`.

// Accounts and their stores.
pub const NO_SUCH_ACCOUNT: &str = "no_such_account";
/// The account's store would not open: the account alone is out.
pub const ACCOUNT_ERROR: &str = "account_error";
pub const STORE_ERROR: &str = "store_error";
pub const STOPPING: &str = "stopping";
pub const AGENT_UNNAMED: &str = "agent_unnamed";
/// What only the user may do, asked by an agent.
pub const NOT_ALLOWED: &str = "not_allowed";

// Adding an account.
pub const BAD_ACCOUNT: &str = "bad_account";
pub const GOA_ACCOUNT_MISSING: &str = "goa_account_missing";
pub const NOT_SIGNED_IN: &str = "not_signed_in";
pub const SURVEY_FAILED: &str = "survey_failed";
pub const KEYRING: &str = "keyring";
pub const CONFIG: &str = "config";

// Reading (search-mcp.md, section 5).
pub const AGENTS_OFF: &str = "agents_off";
pub const CLOSED: &str = "closed";
pub const SET_APART: &str = "set_apart";
pub const TOO_MANY: &str = "too_many";
pub const TOO_FAST: &str = "too_fast";
pub const QUERY: &str = "query";
pub const OLD_CURSOR: &str = "old_cursor";
pub const NOT_FOUND: &str = "not_found";
pub const NO_TEXT: &str = "no_text";

// Set apart by hand.
pub const NO_SUCH_CONVERSATION: &str = "no_such_conversation";
pub const BAD_CURSOR: &str = "bad_cursor";
