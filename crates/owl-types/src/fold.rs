//! Letters folded so that case, accents and both normal forms meet
//! (CONT-52, spike 9): one implementation for the store's index,
//! set-apart's rules (each keeps its own spacing around it) and the
//! reader's search hits, which must find what the index found.

use unicode_normalization::char::{decompose_canonical, is_combining_mark};

/// Each letter of `s` lower-cased, its marks dropped whatever the input's
/// normal form, `œ` `æ` `ß` spelt out (`oe`, `ae`, `ss`), given to `push`
/// in order; what is not a letter goes through as it is. Lower-casing
/// comes before the marks are dropped, so a letter whose lower case
/// carries a mark (`İ`) folds too.
pub fn letters(s: &str, mut push: impl FnMut(char)) {
    let mut spelt = |c: char| match c {
        'œ' => {
            push('o');
            push('e');
        }
        'æ' => {
            push('a');
            push('e');
        }
        'ß' => {
            push('s');
            push('s');
        }
        c => push(c),
    };
    for c in s.chars() {
        // Most mail is ASCII: no decomposition, no mark, one lower case.
        // Decomposed letter by letter, the rest folds as the whole
        // string's NFD would: canonical reordering only moves marks, and
        // marks are dropped.
        if c.is_ascii() {
            spelt(c.to_ascii_lowercase());
            continue;
        }
        decompose_canonical(c, |d| {
            for l in d.to_lowercase() {
                if !is_combining_mark(l) {
                    spelt(l);
                }
            }
        });
    }
}

/// The index's folding: [`letters`], and what is neither a letter nor a
/// digit as a space. A change here bumps `owl_store::FOLD_VERSION`: a
/// store indexed with another folding rebuilds its index.
pub fn words(s: &str) -> String {
    let mut out = String::with_capacity(s.len());
    letters(s, |c| out.push(if c.is_alphanumeric() { c } else { ' ' }));
    out
}

#[cfg(test)]
mod tests {
    use super::words;

    #[test]
    fn case_accents_ligatures_and_punctuation_meet() {
        assert_eq!(words("Œuvre, Straße"), "oeuvre  strasse");
        assert_eq!(words("Re\u{301}union À L’ÉTÉ"), "reunion a l ete");
        assert_eq!(words("İstanbul ÆON"), "istanbul aeon");
    }
}
