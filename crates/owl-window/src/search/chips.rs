//! A query's parts in the mockup's words (window-reading.md, section 7):
//! "de thermia", "avec pièce jointe", "avant 2024", "sauf de ritter",
//! "« revue de sprint »", "fact…"; a date as it was typed, an age in its
//! unit; "ou" between the parts ORed, and a group's chips between thin
//! brackets (gmail-misses.md section 2.3).

use std::ops::Range;

use owl_query::{AgeUnit, Node, Operator, Part, Place, Query, State, Term, Text, TypedDate};
use owl_words::Lang;
use owl_words::date;
use owl_words::search::chip as words;

/// A part as its chip shows it: the operator's words (with "sauf" before
/// when it excludes), then its value; the span its ✕ removes.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Chip {
    pub label: Option<String>,
    pub value: String,
    pub negated: bool,
    pub span: Range<usize>,
}

/// `part`'s chip in `lang`.
pub fn chip(lang: Lang, part: &Part) -> Chip {
    let (operator, value) = said(lang, part);
    let mut label: Vec<&str> = Vec::new();
    if part.negated {
        label.push(words::EXCEPT.get(lang));
    }
    label.extend(operator);
    Chip {
        label: (!label.is_empty()).then(|| label.join(" ")),
        value,
        negated: part.negated,
        span: part.span.clone(),
    }
}

/// The operator's word, if it says one, and the value's words.
fn said(lang: Lang, part: &Part) -> (Option<&'static str>, String) {
    let typed = part.value.as_str();
    let field = |word: owl_words::Text| (Some(word.get(lang)), typed.to_owned());
    let alone = |word: owl_words::Text| (None, word.get(lang).to_owned());
    match (part.operator, &part.term) {
        (None, Term::Text(Text::Prefix(stem))) => (None, words::prefix(lang, stem)),
        (None, Term::Text(Text::Phrase(phrase))) => (None, words::phrase(lang, phrase)),
        (None, _) => (None, typed.to_owned()),
        (Some(Operator::From), _) => field(words::FROM),
        (Some(Operator::To), _) => field(words::TO),
        (Some(Operator::Subject), _) => field(words::SUBJECT),
        (Some(Operator::Filename), _) => field(words::FILENAME),
        (Some(Operator::Label), _) => field(words::LABEL),
        (Some(Operator::Has), _) => alone(words::ATTACHMENT),
        (Some(Operator::Is), Term::Is(State::Read)) => alone(words::READ),
        (Some(Operator::Is), _) => alone(words::UNREAD),
        (Some(Operator::In), Term::In(place)) => alone(match place {
            Place::Inbox => words::INBOX,
            Place::Sent => words::SENT,
            Place::Drafts => words::DRAFTS,
            Place::Trash => words::TRASH,
            Place::Spam => words::SPAM,
            Place::Anywhere => words::ANYWHERE,
        }),
        (Some(Operator::In), _) => (None, typed.to_owned()),
        (Some(Operator::Before), _) => (Some(words::BEFORE.get(lang)), day(lang, typed)),
        (Some(Operator::After), _) => (Some(words::AFTER.get(lang)), day(lang, typed)),
        (Some(Operator::OlderThan), _) => (Some(words::OLDER_THAN.get(lang)), age(lang, typed)),
        (Some(Operator::NewerThan), _) => (Some(words::NEWER_THAN.get(lang)), age(lang, typed)),
    }
}

/// A date as it was typed: "2024", "mars 2024", "le 5 mars 2024", "hier".
fn day(lang: Lang, typed: &str) -> String {
    let month = |m: u8| {
        date::MONTHS
            .get(lang)
            .get(usize::from(m).saturating_sub(1))
            .copied()
            .unwrap_or_default()
    };
    match owl_query::typed_date(typed) {
        Some(TypedDate::Today) => words::TODAY.get(lang).to_owned(),
        Some(TypedDate::Yesterday) => words::YESTERDAY.get(lang).to_owned(),
        Some(TypedDate::Year(year)) => year.to_string(),
        Some(TypedDate::Month(year, m)) => words::month(
            lang,
            words::Month {
                month: month(m),
                year,
            },
        ),
        Some(TypedDate::Day(d)) => words::day(
            lang,
            words::Day {
                day: d.day(),
                month: month(d.month()),
                year: d.year(),
            },
        ),
        // A part that parsed holds a date: this is never shown.
        None => typed.to_owned(),
    }
}

/// An age in its unit: "7 jours", "2 semaines".
fn age(lang: Lang, typed: &str) -> String {
    match owl_query::typed_age(typed) {
        Some((n, unit)) => {
            let n = u64::from(n);
            match unit {
                AgeUnit::Days => words::days(lang, n),
                AgeUnit::Weeks => words::weeks(lang, n),
                AgeUnit::Months => words::months(lang, n),
                AgeUnit::Years => words::years(lang, n),
            }
        }
        None => typed.to_owned(),
    }
}

/// What the chips' row shows, in order.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum Piece {
    Chip(Chip),
    /// "ou", between two choices.
    Or,
    /// "sauf", before a negated group.
    Except,
    /// A group's brackets.
    Open,
    Close,
}

/// The row of `query`'s chips in `lang`: a chip a leaf; a group inside a
/// group of the other kind between brackets (`a (b ou c)`, `(a b) ou c`),
/// a negated one after "sauf".
pub fn pieces(lang: Lang, query: &Query) -> Vec<Piece> {
    fn walk(lang: Lang, node: &Node, inside: Option<&Node>, out: &mut Vec<Piece>) {
        let bracketed = matches!(
            (node, inside),
            (Node::All(_), Some(Node::Any(_) | Node::Not(_)))
                | (Node::Any(_), Some(Node::All(_) | Node::Not(_)))
        );
        if bracketed {
            out.push(Piece::Open);
        }
        match node {
            Node::Part(part) => out.push(Piece::Chip(chip(lang, part))),
            Node::All(nodes) => nodes.iter().for_each(|n| walk(lang, n, Some(node), out)),
            Node::Any(nodes) => {
                for (i, n) in nodes.iter().enumerate() {
                    if i > 0 {
                        out.push(Piece::Or);
                    }
                    walk(lang, n, Some(node), out);
                }
            }
            Node::Not(inner) => {
                out.push(Piece::Except);
                walk(lang, inner, Some(node), out);
            }
        }
        if bracketed {
            out.push(Piece::Close);
        }
    }
    let mut out = Vec::new();
    walk(lang, &query.root, None, &mut out);
    out
}
