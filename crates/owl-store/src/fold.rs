//! One folding for what is indexed and what is searched (CONT-52, spike 9),
//! so NFC and NFD, accents and ligatures, and both apostrophes meet.
//! Ported from `spikes/store/src/text.rs`; lower-casing now comes before
//! the marks are dropped, so a letter whose lower case carries a mark
//! (`İ`) folds too.

use unicode_normalization::char::{decompose_canonical, is_combining_mark};

/// Bumped whenever [`fold`] changes: a store indexed with another folding
/// rebuilds its index.
pub const FOLD_VERSION: i64 = 1;

/// Lower case, accents dropped whatever the input's normal form, `œ` →
/// `oe`, `æ` → `ae`, `ß` → `ss`, apostrophes and punctuation as spaces.
pub fn fold(s: &str) -> String {
    let mut out = String::with_capacity(s.len());
    let mut push = |c: char| match c {
        'œ' => out.push_str("oe"),
        'æ' => out.push_str("ae"),
        'ß' => out.push_str("ss"),
        c if c.is_alphanumeric() => out.push(c),
        _ => out.push(' '),
    };
    for c in s.chars() {
        // Most mail is ASCII: no decomposition, no mark, one lower case.
        // Decomposed letter by letter, the rest folds as the whole
        // string's NFD would: canonical reordering only moves marks, and
        // marks are dropped.
        if c.is_ascii() {
            push(c.to_ascii_lowercase());
            continue;
        }
        decompose_canonical(c, |d| {
            for l in d.to_lowercase() {
                if !is_combining_mark(l) {
                    push(l);
                }
            }
        });
    }
    out
}

/// What [`fold`] makes of a text, from that text as set-apart's rules
/// fold it (`owl_apart::fold`: the same letters, lower case, marks
/// dropped, ligatures spelled out, its punctuation and line breaks kept):
/// the same words, with no second Unicode pass. The writer folds a
/// message's text once (smoothness.md, section 2.3).
pub fn index_form(folded: &str) -> String {
    folded
        .chars()
        .map(|c| if c.is_alphanumeric() { c } else { ' ' })
        .collect()
}

/// Elided articles and conjunctions, dropped from a query when an
/// apostrophe follows them (`l'été` → `ete`). Lucene's French list.
const ELIDED: &[&str] = &[
    "l", "m", "t", "qu", "n", "s", "j", "d", "c", "jusqu", "quoiqu", "lorsqu", "puisqu",
];

const APOSTROPHES: &[char] = &['\'', '’', 'ʼ'];

/// A word or a phrase of a query, folded, its elided articles dropped: the
/// tokens FTS5 will look for, in order.
pub(crate) fn query_tokens(words: &str) -> Vec<String> {
    let mut tokens = Vec::new();
    for word in words.split_whitespace() {
        let parts: Vec<&str> = word.split(APOSTROPHES).collect();
        for (i, part) in parts.iter().enumerate() {
            let folded = fold(part);
            let last = i + 1 == parts.len();
            if !last && ELIDED.contains(&folded.trim()) {
                continue;
            }
            tokens.extend(folded.split_whitespace().map(str::to_owned));
        }
    }
    tokens
}
