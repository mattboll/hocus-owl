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
/// What only the user may do, asked by an agent.
pub const NOT_ALLOWED: &str = "not_allowed";

// Adding an account.
pub const BAD_ACCOUNT: &str = "bad_account";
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

// The window's requests (window-reading.md, section 14). A refused
// sign-in's code is its reason when it has one (`password_refused`…).
/// A kept copy takes no change but its reconnection or its erasure.
pub const KEPT: &str = "kept";
/// Erasing a copy that is not kept: the account is removed first.
pub const NOT_KEPT: &str = "not_kept";
/// An attempt forgotten (30 minutes, its connection gone) or another's.
pub const NO_SUCH_ATTEMPT: &str = "no_such_attempt";
pub const BAD_SETTING: &str = "bad_setting";
/// Remote images always for a sender whose mail does not prove it is its.
pub const IMAGES_REFUSED: &str = "images_refused";
/// The account has no session now to fetch over: its state says why.
pub const NOT_CONNECTED: &str = "not_connected";
/// The copy's folder could not be erased.
pub const ERASE_FAILED: &str = "erase_failed";
/// A message no longer where the server had it.
pub const NOT_ON_SERVER: &str = "not_on_server";
pub const DISK_FULL: &str = "disk_full";

// Drafts and the outbox (writing.md, section 12).
pub const NO_SUCH_DRAFT: &str = "no_such_draft";
pub const NO_SUCH_ATTACHMENT: &str = "no_such_attachment";
/// The draft or the entry is not where the request needs it: sent,
/// discarded, in the outbox, past its hold.
pub const NOT_NOW: &str = "not_now";
/// A draft's text over 512 KiB, a file over what Gmail takes.
pub const TOO_LARGE: &str = "too_large";
/// A file to attach that cannot be read.
pub const BAD_FILE: &str = "bad_file";
/// The message answered is only headers here yet.
pub const NOT_COPIED: &str = "not_copied";
/// The draft cannot go as it is: no recipient, an address that does not
/// parse, too large.
pub const CANNOT_SEND: &str = "cannot_send";
pub const NO_SUCH_ENTRY: &str = "no_such_entry";
/// Sending from a server other than Gmail comes later (the MVP cut).
pub const GMAIL_ONLY: &str = "gmail_only";
/// A `mailto:` link that does not decode (daily-use.md, section 6.1).
pub const BAD_MAILTO: &str = "bad_mailto";
