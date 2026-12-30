//! Find in the open mail (gmail-misses.md, section 3.2): a substring,
//! case and accents folded as the index folds them (`owl_types::fold`:
//! `ecole` finds "École"), both apostrophes one, a run of spaces one
//! space. The reader finds in each box of lines (across inline elements,
//! never across blocks); the window, in a folded mail's text, whether
//! it is worth opening.

use std::ops::Range;

/// What is looked for, folded: `None` when it is only spaces.
pub fn needle(typed: &str) -> Option<String> {
    let (folded, _) = folded(typed);
    let trimmed = folded.trim_matches(' ');
    (!trimmed.is_empty()).then(|| trimmed.to_owned())
}

/// `text` folded, and the byte in `text` each folded byte comes from. A
/// run of white space is one space; a line break stays one, so that a
/// text's paragraphs are not joined.
fn folded(text: &str) -> (String, Vec<usize>) {
    let mut out = String::with_capacity(text.len());
    let mut from = Vec::with_capacity(text.len());
    for (at, c) in text.char_indices() {
        if c.is_whitespace() {
            let c = if matches!(c, '\n' | '\r' | '\u{2028}' | '\u{2029}') {
                '\n'
            } else {
                ' '
            };
            match out.chars().last() {
                Some('\n') => continue,
                Some(' ') if c == ' ' => continue,
                Some(' ') => {
                    out.pop();
                    from.pop();
                }
                _ => {}
            }
            out.push(c);
            from.push(at);
            continue;
        }
        owl_types::fold::letters(c.encode_utf8(&mut [0; 4]), |l| {
            let l = if l == '\u{2019}' { '\'' } else { l };
            let len = out.len();
            out.push(l);
            from.extend(std::iter::repeat_n(at, out.len() - len));
        });
    }
    (out, from)
}

/// Where `needle` (from [`needle`]) is in `text`, as byte ranges of
/// `text`, in order, never overlapping.
pub fn hits(text: &str, needle: &str) -> Vec<Range<usize>> {
    if needle.is_empty() {
        return Vec::new();
    }
    let (folded, from) = folded(text);
    let mut out = Vec::new();
    let mut start = 0;
    while let Some(at) = folded[start..].find(needle).map(|at| at + start) {
        let end = at + needle.len();
        let first = from[at];
        // The last folded byte's character, whole.
        let last = from[end - 1];
        let last_end = last + text[last..].chars().next().map_or(0, char::len_utf8);
        out.push(first..last_end);
        start = end;
    }
    out
}

/// Whether `needle` is in `text` at all.
pub fn holds(text: &str, needle: &str) -> bool {
    !needle.is_empty() && folded(text).0.contains(needle)
}

#[cfg(test)]
mod tests {
    use super::*;

    fn found<'a>(text: &'a str, typed: &str) -> Vec<&'a str> {
        let needle = needle(typed).expect("words");
        hits(text, &needle).into_iter().map(|r| &text[r]).collect()
    }

    #[test]
    fn case_accents_spaces_and_apostrophes_meet() {
        assert_eq!(found("L'École, l'ecole", "ecole"), ["École", "ecole"]);
        assert_eq!(
            found("Le délai   de LIVRAISON", "delai de liv"),
            ["délai   de LIV"]
        );
        assert_eq!(found("l’atelier", "l'atelier"), ["l’atelier"]);
        assert_eq!(found("Œuvre", "oe"), ["Œ"]);
        assert_eq!(found("aaaa", "aa"), ["aa", "aa"]);
        assert_eq!(needle("   "), None);
        assert_eq!(needle(" Délai "), Some("delai".into()));
    }

    #[test]
    fn a_line_break_is_not_a_space() {
        assert!(found("la fin\nde ligne", "fin de").is_empty());
        assert!(!holds("la fin\nde ligne", "fin de"));
        assert!(holds("la fin\nde ligne", "de lig"));
    }
}
