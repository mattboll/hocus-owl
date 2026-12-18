//! The keys the window's controls show and say (daily-use.md, section 9):
//! one place, so a control's key hint, its tip and its screen readers'
//! description name the same key the window answers (window-reading.md,
//! section 12; triage.md, section 6; writing.md, section 8). A key is
//! said in words ("Maj+U", "Ctrl+Entrée"), never drawn on its control
//! (opening.md, section 6.4.1); the keyboard sheet alone draws keys.

use owl_words::{Lang, a11y, composer};

use crate::list::Place;

pub const NEW: &str = "c";
pub const REPLY: &str = "r";
pub const REPLY_ALL: &str = "a";
pub const FORWARD: &str = "f";
pub const ARCHIVE: &str = "e";
pub const LATER: &str = "b";
pub const TRASH: &str = "#";
pub const SPAM: &str = "!";
pub const CHECK: &str = "x";
pub const BACK: &str = "u";
/// `g`, then a place's key ([`PLACES`]).
pub const GO: &str = "g";
/// With Ctrl: the open account's settings.
pub const SETTINGS: &str = ",";

/// The places `g` goes to, each with its key, in the sidebar's order:
/// Gmail's own letters where Gmail has the place; Corbeille and Spam, the
/// key of their gesture. Boîte d'envoi and "Pas pour les agents" have
/// none.
pub const PLACES: [(&str, Place); 7] = [
    ("i", Place::Inbox),
    ("b", Place::Later),
    ("d", Place::Drafts),
    ("t", Place::Sent),
    ("a", Place::AllMail),
    (TRASH, Place::Trash),
    (SPAM, Place::Spam),
];

/// Échap, in the user's words.
pub fn escape(lang: Lang) -> &'static str {
    a11y::ESCAPE.get(lang)
}

/// Maj+I, "Lu".
pub fn read(lang: Lang) -> &'static str {
    a11y::SHIFT_I.get(lang)
}

/// Maj+U, "Non lu".
pub fn unread(lang: Lang) -> &'static str {
    a11y::SHIFT_U.get(lang)
}

/// Ctrl+Entrée, Envoyer's.
pub fn send(lang: Lang) -> &'static str {
    composer::SEND_KEY.get(lang)
}
