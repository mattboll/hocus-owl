//! The stable codes of every problem a request can meet, one list for
//! the link, the background process and the journal: programs match them
//! (the window picks its words by them), people read the words beside
//! them. A refused sign-in's code is its reason (`Reason::as_str`). The
//! link re-exports it as `owl_link::code`.

// The link's own.
/// The other side speaks another protocol number.
pub const PROTOCOL: &str = "protocol";
/// The peer is another user's process.
pub const NOT_YOURS: &str = "not_yours";
pub const LINE_TOO_LONG: &str = "line_too_long";
/// A first line that is not a hello.
pub const HELLO_FIRST: &str = "hello_first";
/// An MCP server's hello that names no agent.
pub const AGENT_UNNAMED: &str = "agent_unnamed";
/// A line that is not a JSON object with a request's `id`.
pub const BAD_LINE: &str = "bad_line";
pub const UNKNOWN_REQUEST: &str = "unknown_request";
/// A known request whose fields do not read.
pub const BAD_REQUEST: &str = "bad_request";
/// An answer that would not fit in a line.
pub const ANSWER_TOO_LONG: &str = "answer_too_long";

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
/// Outlook and Microsoft 365: their sign-in is Microsoft's own, not built
/// (opening.md section 3.3, SYNC-71).
pub const MICROSOFT: &str = "microsoft";
/// A submission server tried before it is kept that does not answer. One
/// that answers without what sending needs is refused by its
/// [`crate::SendTrouble`]'s name (`smtp_no_tls`, `smtp_no_plain`,
/// `smtp_certificate`).
pub const SMTP_SILENT: &str = "smtp_silent";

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

// The window's requests (window-reading.md, section 14).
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
/// Labels off Gmail.
pub const GMAIL_ONLY: &str = "gmail_only";
/// A plain account whose submission server (`smtp`) is not set: nothing
/// can leave it (opening.md section 3.2).
pub const NO_SMTP: &str = "no_smtp";
/// A `mailto:` link that does not decode (daily-use.md, section 6.1).
pub const BAD_MAILTO: &str = "bad_mailto";

// The journal's refusals (triage.md, section 10), beside those above
// they share (`agents_off`, `not_allowed`, `too_many`, `too_fast`,
// `set_apart`, `no_such_conversation`, `gmail_only`).
pub const NEVER_FOR_AGENTS: &str = "never_for_agents";
pub const CLOSED_TO_AGENTS: &str = "closed_to_agents";
pub const NOT_A_GESTURE: &str = "not_a_gesture";
pub const NOT_ITS_DRAFT: &str = "not_its_draft";
pub const TAKEN_OVER: &str = "taken_over";
pub const NO_MESSAGES: &str = "no_messages";
pub const NO_SUCH_MESSAGE: &str = "no_such_message";
pub const NEEDS_LABEL: &str = "needs_label";
pub const NOT_A_LABEL: &str = "not_a_label";
pub const NEEDS_UNTIL: &str = "needs_until";
pub const PAST_UNTIL: &str = "past_until";
pub const NOTHING_TO_UNDO: &str = "nothing_to_undo";
pub const NO_SUCH_RECORD: &str = "no_such_record";
pub const NOT_REFUSED: &str = "not_refused";
pub const NO_TRASH: &str = "no_trash";
pub const NO_JUNK: &str = "no_junk";
