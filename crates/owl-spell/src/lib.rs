//! The composer's spell-check (gmail-misses.md section 5): the system's
//! hunspell dictionaries for French and English, read as installed, a word
//! right if either accepts it; which words of a line are checked; the
//! suggestions for one, the paragraph's language first. No network, no
//! state but the dictionaries and the user's own words.

use std::collections::HashSet;
use std::ops::Range;
use std::path::{Path, PathBuf};
use std::sync::Arc;

use spellbook::Dictionary;

/// A language the composer checks.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub enum Lang {
    Fr,
    En,
}

impl Lang {
    pub const ALL: [Lang; 2] = [Lang::Fr, Lang::En];

    /// The dictionaries' file names, best first (gmail-misses.md 5.3).
    fn names(self) -> &'static [&'static str] {
        match self {
            Lang::Fr => &["fr_FR", "fr"],
            Lang::En => &["en_US"],
        }
    }
}

/// Where the system's hunspell dictionaries are: `/usr/share/hunspell`,
/// then `hunspell/` under each of `XDG_DATA_DIRS`.
pub fn system_dirs() -> Vec<PathBuf> {
    let mut dirs = vec![PathBuf::from("/usr/share/hunspell")];
    if let Some(data) = std::env::var_os("XDG_DATA_DIRS") {
        for d in std::env::split_paths(&data) {
            let d = d.join("hunspell");
            if d.is_absolute() && !dirs.contains(&d) {
                dirs.push(d);
            }
        }
    }
    dirs
}

/// The dictionaries loaded, and the user's own words; a clone shares the
/// dictionaries.
#[derive(Clone)]
pub struct Speller {
    dicts: Arc<Vec<(Lang, Dictionary)>>,
    /// "Ajouter au dictionnaire": right whatever the dictionaries say,
    /// kept as written, apostrophes made straight.
    own: Arc<HashSet<String>>,
}

impl std::fmt::Debug for Speller {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_struct("Speller")
            .field("langs", &self.langs())
            .field("own", &self.own.len())
            .finish()
    }
}

/// French elisions: `l'école` is `l'` and `école`.
const ELIDED: [&str; 13] = [
    "l", "d", "j", "m", "n", "s", "t", "c", "qu", "jusqu", "lorsqu", "puisqu", "quoiqu",
];

fn straight(word: &str) -> std::borrow::Cow<'_, str> {
    if word.contains('’') {
        word.replace('’', "'").into()
    } else {
        word.into()
    }
}

impl Speller {
    /// Each language's dictionary from the first of `dirs` that has it; a
    /// language with none, or whose files do not read, is not checked.
    pub fn load(dirs: &[PathBuf]) -> Speller {
        let dicts = Lang::ALL
            .into_iter()
            .filter_map(|lang| {
                dirs.iter()
                    .flat_map(|d| lang.names().iter().map(move |n| d.join(n)))
                    .find_map(|base| read(&base).map(|d| (lang, d)))
            })
            .collect();
        Speller {
            dicts: Arc::new(dicts),
            own: Arc::default(),
        }
    }

    /// The languages checked.
    pub fn langs(&self) -> Vec<Lang> {
        self.dicts.iter().map(|(l, _)| *l).collect()
    }

    /// The user's words, the whole list.
    pub fn set_own(&mut self, words: &[String]) {
        self.own = Arc::new(words.iter().map(|w| straight(w).into_owned()).collect());
    }

    /// Whether `word` is right in one of the languages.
    pub fn right(&self, word: &str) -> bool {
        self.dicts.is_empty() || self.right_in(word, None)
    }

    /// Whether `word` is right, in `lang` only when given.
    fn right_in(&self, word: &str, lang: Option<Lang>) -> bool {
        let word = straight(word);
        if self.own.contains(word.as_ref()) {
            return true;
        }
        let dicts = || {
            self.dicts
                .iter()
                .filter(move |(l, _)| lang.is_none_or(|x| x == *l))
        };
        if dicts().any(|(_, d)| d.check(&word)) {
            return true;
        }
        if let Some((head, rest)) = word.split_once('\'') {
            // `l'école`, `jusqu'ici`; `the user's`.
            if ELIDED.contains(&head.to_lowercase().as_str()) && self.right_in(rest, lang) {
                return true;
            }
            if let Some((head, "s")) = word.rsplit_once('\'')
                && self.right_in(head, lang)
            {
                return true;
            }
        }
        // `peut-être` as its parts, when the dictionary has it only so.
        if word.contains('-') {
            return word
                .split('-')
                .all(|p| p.chars().count() < 2 || self.right_in(p, lang));
        }
        false
    }

    /// Which of `words` the paragraph is in: the language that accepts
    /// more of them; `None` when they tie.
    pub fn guess<'a>(&self, words: impl IntoIterator<Item = &'a str>) -> Option<Lang> {
        let (mut fr, mut en) = (0usize, 0usize);
        for w in words {
            fr += usize::from(self.right_in(w, Some(Lang::Fr)));
            en += usize::from(self.right_in(w, Some(Lang::En)));
        }
        match fr.cmp(&en) {
            std::cmp::Ordering::Greater => Some(Lang::Fr),
            std::cmp::Ordering::Less => Some(Lang::En),
            std::cmp::Ordering::Equal => None,
        }
    }

    /// Up to five suggestions for `word`, `first`'s dictionary's before
    /// the other's.
    pub fn suggest(&self, word: &str, first: Option<Lang>) -> Vec<String> {
        let mut dicts: Vec<&(Lang, Dictionary)> = self.dicts.iter().collect();
        dicts.sort_by_key(|(l, _)| Some(*l) != first);
        let mut lists: Vec<Vec<String>> = dicts
            .iter()
            .map(|(_, d)| {
                let mut out = Vec::new();
                d.suggest(word, &mut out);
                out
            })
            .collect();
        // The first language's best two, then each list's next in turn.
        let mut out: Vec<String> = Vec::new();
        let push = |s: String, out: &mut Vec<String>| {
            if out.len() < 5 && !out.contains(&s) && s != word {
                out.push(s);
            }
        };
        if let Some(l) = lists.first_mut() {
            for s in l.drain(..l.len().min(2)) {
                push(s, &mut out);
            }
        }
        let mut iters: Vec<_> = lists.into_iter().map(Vec::into_iter).collect();
        loop {
            let mut any = false;
            for it in &mut iters {
                if let Some(s) = it.next() {
                    any = true;
                    push(s, &mut out);
                }
            }
            if !any || out.len() >= 5 {
                break;
            }
        }
        out
    }

    /// The misspelt words of `line`, by their byte ranges.
    pub fn misspelt(&self, line: &str) -> Vec<Range<usize>> {
        words(line)
            .into_iter()
            .filter(|r| line.get(r.clone()).is_some_and(|w| !self.right(w)))
            .collect()
    }
}

fn read(base: &Path) -> Option<Dictionary> {
    let aff = std::fs::read_to_string(base.with_extension("aff")).ok()?;
    let dic = std::fs::read_to_string(base.with_extension("dic")).ok()?;
    Dictionary::new(&aff, &dic).ok()
}

fn joins(c: char) -> bool {
    matches!(c, '\'' | '’' | '-')
}

/// The words of `line` that are checked, by their byte ranges: not in a
/// quoted line (`>`), not a link, an address or anything with a digit,
/// not a single letter (gmail-misses.md 5.2).
pub fn words(line: &str) -> Vec<Range<usize>> {
    let mut out = Vec::new();
    if line.trim_start().starts_with('>') {
        return out;
    }
    for chunk in line.split_whitespace() {
        // Where the chunk starts in the line: split hands out subslices.
        let start = chunk.as_ptr() as usize - line.as_ptr() as usize;
        if skipped(chunk) {
            continue;
        }
        let chars: Vec<(usize, char)> = chunk.char_indices().collect();
        let mut i = 0;
        while i < chars.len() {
            let Some(&(from, c)) = chars.get(i) else {
                break;
            };
            if !c.is_alphabetic() {
                i += 1;
                continue;
            }
            let mut j = i + 1;
            while let Some(&(_, c)) = chars.get(j) {
                let next_letter = chars.get(j + 1).is_some_and(|(_, n)| n.is_alphabetic());
                if c.is_alphabetic() || (joins(c) && next_letter) {
                    j += 1;
                } else {
                    break;
                }
            }
            let to = chars.get(j).map_or(chunk.len(), |(p, _)| *p);
            // `l'accompte`: the word is `accompte`, `l'` is never wrong.
            let from = chunk
                .get(from..to)
                .and_then(|w| {
                    let cut = w.find(['\'', '’'])?;
                    let head = w.get(..cut)?.to_lowercase();
                    let mut rest = w.get(cut..)?.chars();
                    let mark = rest.next()?.len_utf8();
                    (ELIDED.contains(&head.as_str()) && rest.count() > 1)
                        .then_some(from + cut + mark)
                })
                .unwrap_or(from);
            if chunk.get(from..to).is_some_and(|w| w.chars().count() > 1) {
                out.push(start + from..start + to);
            }
            i = j;
        }
    }
    out
}

/// A chunk not checked at all: digits, an address, a link, a domain.
fn skipped(chunk: &str) -> bool {
    let lower = chunk.to_lowercase();
    chunk.chars().any(|c| c.is_ascii_digit() || c == '@')
        || lower.contains("://")
        || lower.starts_with("www.")
        || lower.starts_with("mailto:")
        || chunk.as_bytes().windows(3).any(
            |w| matches!(w, [a, b'.', c] if a.is_ascii_alphabetic() && c.is_ascii_alphabetic()),
        )
}
