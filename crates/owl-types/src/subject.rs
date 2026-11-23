//! A subject's leading reply and forward prefixes and list tags (CONT-50,
//! CONT-32): what the copy's threading drops to find a base subject, and
//! what a reply's subject drops before its one `Re: `. The prefixes are
//! data, one list for both.

use std::sync::OnceLock;

use unicode_normalization::{UnicodeNormalization, char::is_combining_mark};

const PREFIXES: &str = include_str!("subject/prefixes.txt");

fn prefixes() -> &'static [String] {
    static LIST: OnceLock<Vec<String>> = OnceLock::new();
    LIST.get_or_init(|| {
        PREFIXES
            .lines()
            .map(str::trim)
            .filter(|l| !l.is_empty() && !l.starts_with('#'))
            .map(fold)
            .collect()
    })
}

/// Lower case, accents dropped: `RÉ` and `re` are one prefix.
fn fold(word: &str) -> String {
    word.nfd()
        .filter(|c| !is_combining_mark(*c))
        .flat_map(char::to_lowercase)
        .collect()
}

/// A leading prefix of the list (`RE`, `TR`, `Réf`, `AW`…), then an
/// optional space and `[n]`, then its colon (`:` or `：`): what follows
/// the colon, or `None` when `s` does not start with one.
pub fn strip_prefix(s: &str) -> Option<&str> {
    let word_end = s
        .char_indices()
        .find(|(_, c)| !c.is_alphabetic())
        .map_or(s.len(), |(i, _)| i);
    if word_end == 0 || !prefixes().contains(&fold(&s[..word_end])) {
        return None;
    }
    let mut after = s[word_end..].trim_start();
    if let Some(inner) = after.strip_prefix('[')
        && let Some(end) = inner.find(']')
        && end > 0
        && inner[..end].chars().all(|c| c.is_ascii_digit())
    {
        after = inner[end + 1..].trim_start();
    }
    after.strip_prefix(':').or_else(|| after.strip_prefix('：'))
}

/// A leading `[list]` tag: the tag with its brackets and what follows it,
/// or `None` when `s` does not start with one or nothing would be left.
pub fn strip_tag(s: &str) -> Option<(&str, &str)> {
    let inner = s.strip_prefix('[')?;
    let end = inner.find(']')?;
    if inner[..end].contains('[') {
        return None;
    }
    let after = &inner[end + 1..];
    (!after.trim().is_empty()).then_some((&s[..end + 2], after))
}

/// A reply's or a forward's subject (CONT-32): the original's leading run
/// of prefixes dropped, its list tags kept in their order, then exactly
/// `lead` (`Re: `, `Fwd: `) before them. `RE : TR : Compte rendu` gives
/// `Re: Compte rendu`; `[dev] Re: Bug`, `Re: [dev] Bug`.
pub fn answer(lead: &str, subject: &str) -> String {
    let mut tags = Vec::new();
    let mut rest = subject.trim();
    loop {
        if let Some((tag, after)) = strip_tag(rest) {
            tags.push(tag);
            rest = after.trim_start();
        } else if let Some(after) = strip_prefix(rest) {
            rest = after.trim_start();
        } else {
            break;
        }
    }
    tags.push(rest);
    let base = tags.join(" ");
    format!("{lead}{}", base.trim_end())
}
