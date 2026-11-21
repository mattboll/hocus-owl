//! The text pipeline (CONT-52): what is indexed and what is searched go
//! through the same steps, so NFC and NFD, accents and ligatures, and both
//! apostrophes meet.

use unicode_normalization::UnicodeNormalization;
use unicode_normalization::char::is_combining_mark;

/// Lowercase, accents folded (whatever the input's normal form), œ → oe,
/// æ → ae, ß → ss, apostrophes and punctuation turned into spaces.
pub fn fold(s: &str) -> String {
    let mut out = String::with_capacity(s.len());
    for c in s.nfd() {
        if is_combining_mark(c) {
            continue;
        }
        match c {
            'œ' | 'Œ' => out.push_str("oe"),
            'æ' | 'Æ' => out.push_str("ae"),
            'ß' => out.push_str("ss"),
            c if c.is_alphanumeric() => out.extend(c.to_lowercase()),
            _ => out.push(' '),
        }
    }
    out
}

/// Elided articles left alone once the apostrophe is a space ("l'été" →
/// "l ete"): dropped from queries, harmless in the index.
const ELIDED: &[&str] = &[
    "l", "d", "j", "m", "n", "s", "t", "c", "qu", "jusqu", "lorsqu", "puisqu", "quoiqu",
];

/// The words of a query, folded, elided articles dropped.
pub fn query_terms(q: &str) -> Vec<String> {
    fold(q)
        .split_whitespace()
        .filter(|w| !ELIDED.contains(w))
        .map(str::to_owned)
        .collect()
}
