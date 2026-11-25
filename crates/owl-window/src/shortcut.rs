//! The keys the window's controls show and say (daily-use.md, section 9):
//! one place, so a control's key hint, its tip and its screen readers'
//! description name the same key the window answers (window-reading.md,
//! section 12; triage.md, section 6; writing.md, section 8).

use owl_words::{Lang, a11y, composer};

pub const NEW: &str = "c";
pub const REPLY: &str = "r";
pub const REPLY_ALL: &str = "a";
pub const FORWARD: &str = "f";
pub const ARCHIVE: &str = "e";
pub const LATER: &str = "b";
pub const READ: &str = "⇧i";
pub const UNREAD: &str = "⇧u";
pub const TRASH: &str = "#";
pub const CHECK: &str = "x";
pub const PLAIN: &str = "t";
pub const BACK: &str = "u";

/// Échap, in the user's words.
pub fn escape(lang: Lang) -> &'static str {
    a11y::ESCAPE.get(lang)
}

/// Ctrl ↵, Envoyer's.
pub fn send(lang: Lang) -> &'static str {
    composer::SEND_KEY.get(lang)
}
