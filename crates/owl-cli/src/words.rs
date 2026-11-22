//! Numbers, sizes and durations as people read them, for every command:
//! the catalogue's (`owl-words`), in English, the CLI's language.

use owl_words::{Lang, number};

/// The CLI's language (window-reading.md, section 3).
pub const LANG: Lang = Lang::English;

/// An estimate as people read it: "about 9 days".
pub fn duration(seconds: u64) -> String {
    number::duration(LANG, seconds)
}

/// 48213 as "48,213".
pub fn grouped(n: u64) -> String {
    number::grouped(LANG, n)
}

/// Bytes as people read them, in powers of 1000 as GNOME's tools do.
pub fn size(bytes: u64) -> String {
    number::size(LANG, bytes)
}
