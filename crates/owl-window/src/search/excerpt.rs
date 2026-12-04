//! The reader's excerpt of an attachment's text, when a search found its
//! words there only (window-reading.md, sections 6 and 7): the text around
//! the first word of the query it holds, each such word marked. The text
//! comes from the background process (`attachment_text`): the store keeps
//! only its index.

use owl_query::{Query, Term, Text};
use owl_store::fold;

/// Characters kept on each side of the first word found, about.
pub const AROUND: usize = 80;

/// A piece of an excerpt, marked when it is one of the query's words.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Piece {
    pub text: String,
    pub marked: bool,
}

/// `query`'s words as the reader looks for them in a mail's quoted
/// history (smoothness.md, section 6.3); `None` when it has none.
pub fn find(query: &Query) -> Option<owl_reader::Find> {
    let Wanted { whole, prefixes } = Wanted::of(query);
    (!whole.is_empty() || !prefixes.is_empty()).then_some(owl_reader::Find { whole, prefixes })
}

/// `text` around the first of `query`'s words it holds, cut at words, with
/// "…" where it was cut; `None` when it holds none.
pub fn excerpt(text: &str, query: &Query) -> Option<Vec<Piece>> {
    let wanted = Wanted::of(query);
    let words = words_of(text);
    let marked: Vec<bool> = words
        .iter()
        .map(|(start, end)| wanted.matches(&text[*start..*end]))
        .collect();
    let first = marked.iter().position(|m| *m)?;
    let (start, end) = words[first];
    // Whole words, about AROUND characters on each side.
    let from = words[..first]
        .iter()
        .rev()
        .take_while(|(s, _)| text[*s..start].chars().count() <= AROUND)
        .last()
        .map_or(start, |(s, _)| *s);
    let to = words[first + 1..]
        .iter()
        .take_while(|(_, e)| text[end..*e].chars().count() <= AROUND)
        .last()
        .map_or(end, |(_, e)| *e);
    let mut pieces = Vec::new();
    let mut plain = String::new();
    // Cut only where words were left out, not white space.
    if !text[..from].trim().is_empty() {
        plain.push('…');
    }
    let mut at = from;
    for ((s, e), m) in words.iter().zip(&marked) {
        if *s < from || *e > to {
            continue;
        }
        if *m {
            plain.push_str(&text[at..*s]);
            if !plain.is_empty() {
                pieces.push(Piece {
                    text: one_line(&plain),
                    marked: false,
                });
                plain.clear();
            }
            pieces.push(Piece {
                text: text[*s..*e].to_owned(),
                marked: true,
            });
            at = *e;
        }
    }
    plain.push_str(&text[at..to]);
    if !text[to..].trim().is_empty() {
        plain.push('…');
    }
    if !plain.is_empty() {
        pieces.push(Piece {
            text: one_line(&plain),
            marked: false,
        });
    }
    Some(pieces)
}

/// Runs of white space as one space: an excerpt is a line.
fn one_line(text: &str) -> String {
    let mut out = String::with_capacity(text.len());
    let mut space = false;
    for c in text.chars() {
        if c.is_whitespace() {
            space = true;
            continue;
        }
        if space {
            out.push(' ');
            space = false;
        }
        out.push(c);
    }
    if space {
        out.push(' ');
    }
    out
}

/// The byte ranges of `text`'s words: letters and digits.
fn words_of(text: &str) -> Vec<(usize, usize)> {
    let mut words = Vec::new();
    let mut start = None;
    for (i, c) in text.char_indices() {
        match (c.is_alphanumeric(), start) {
            (true, None) => start = Some(i),
            (false, Some(s)) => {
                words.push((s, i));
                start = None;
            }
            _ => {}
        }
    }
    if let Some(s) = start {
        words.push((s, text.len()));
    }
    words
}

/// The query's words that must match, folded as the index folds them.
struct Wanted {
    whole: Vec<String>,
    prefixes: Vec<String>,
}

impl Wanted {
    fn of(query: &Query) -> Wanted {
        let mut wanted = Wanted {
            whole: Vec::new(),
            prefixes: Vec::new(),
        };
        for part in query.parts.iter().filter(|p| !p.negated) {
            match &part.term {
                Term::Text(Text::Word(w) | Text::Phrase(w)) => {
                    wanted
                        .whole
                        .extend(fold(w).split_whitespace().map(str::to_owned));
                }
                Term::Text(Text::Prefix(p)) => {
                    let folded = fold(p);
                    let mut tokens: Vec<String> =
                        folded.split_whitespace().map(str::to_owned).collect();
                    if let Some(last) = tokens.pop() {
                        wanted.prefixes.push(last);
                    }
                    wanted.whole.extend(tokens);
                }
                _ => {}
            }
        }
        wanted
    }

    fn matches(&self, word: &str) -> bool {
        let folded = fold(word);
        self.whole.contains(&folded) || self.prefixes.iter().any(|p| folded.starts_with(p.as_str()))
    }
}

#[cfg(test)]
mod tests {
    use owl_query::{Clock, Day};

    use super::*;

    fn query(text: &str) -> Query {
        owl_query::parse(text, Clock::new(Day::new(2026, 11, 26).unwrap())).unwrap()
    }

    fn shown(pieces: &[Piece]) -> String {
        pieces
            .iter()
            .map(|p| {
                if p.marked {
                    format!("[{}]", p.text)
                } else {
                    p.text.clone()
                }
            })
            .collect()
    }

    #[test]
    fn the_words_found_are_marked_folded_and_the_text_cut_around_them() {
        let text = "Rapport de visite\nDiagnostic de performance énergétique\nClasse énergie D";
        let pieces = excerpt(
            &format!("\n\n{text}\n"),
            &query("energetique has:attachment"),
        )
        .unwrap();
        assert_eq!(
            shown(&pieces),
            "Rapport de visite Diagnostic de performance [énergétique] Classe énergie D"
        );
        let pieces = excerpt(text, &query("énerg* -visite")).unwrap();
        assert_eq!(
            shown(&pieces),
            "Rapport de visite Diagnostic de performance [énergétique] Classe [énergie] D"
        );
        assert_eq!(excerpt(text, &query("thermique")), None);

        let long = format!(
            "{} devis signé {}",
            "avant ".repeat(40),
            "après ".repeat(40)
        );
        let shown = shown(&excerpt(&long, &query("devis")).unwrap());
        assert!(shown.starts_with('…') && shown.ends_with('…'), "{shown}");
        assert!(shown.contains("[devis] signé"));
        assert!(shown.chars().count() < 2 * AROUND + 30, "{shown}");
    }
}
