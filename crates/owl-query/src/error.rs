//! The first problem of a query, with where it is; its words are the
//! catalogue's (`owl-words`).

use std::fmt;
use std::ops::Range;

use owl_words::number::grouped;
use owl_words::{Lang, query};

use crate::{MAX_CHARS, MAX_PARTS, Operator};

/// Why a query was refused, and where.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Error {
    /// Bytes of the input: the part at fault.
    pub span: Range<usize>,
    pub problem: Problem,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub enum Problem {
    /// Nothing to search.
    Empty,
    /// Longer than [`MAX_CHARS`](crate::MAX_CHARS).
    TooLong,
    /// More than [`MAX_PARTS`] parts.
    TooManyParts,
    /// `OR`, which would otherwise be searched as a word.
    Or,
    /// `(` or `)` outside quotes.
    Parentheses,
    /// `{` or `}` outside quotes.
    Braces,
    /// An operator's value it cannot take (empty included).
    Value { operator: Operator, value: String },
    /// A date with a two-digit year, never guessed.
    TwoDigitYear { operator: Operator, value: String },
}

impl fmt::Display for Error {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        self.problem.fmt(f)
    }
}

impl std::error::Error for Error {}

impl Problem {
    /// What to do, in `lang`: the catalogue's `query` section, keyed by
    /// the problem.
    pub fn words(&self, lang: Lang) -> String {
        match self {
            Problem::Empty => query::EMPTY.get(lang).to_owned(),
            Problem::TooLong => query::too_long(lang, grouped(lang, MAX_CHARS as u64)),
            Problem::TooManyParts => query::too_many_parts(lang, MAX_PARTS),
            Problem::Or => query::OR.get(lang).to_owned(),
            Problem::Parentheses => query::PARENTHESES.get(lang).to_owned(),
            Problem::Braces => query::BRACES.get(lang).to_owned(),
            Problem::Value { operator, value } => {
                let name = operator.name();
                match operator {
                    Operator::From => query::FROM.get(lang).to_owned(),
                    Operator::To => query::TO.get(lang).to_owned(),
                    Operator::Subject => query::SUBJECT.get(lang).to_owned(),
                    Operator::Filename => query::FILENAME.get(lang).to_owned(),
                    Operator::Label => query::LABEL.get(lang).to_owned(),
                    Operator::Has => query::HAS.get(lang).to_owned(),
                    Operator::Is => query::IS.get(lang).to_owned(),
                    Operator::In => query::IN.get(lang).to_owned(),
                    Operator::Before | Operator::After if value.is_empty() => {
                        query::no_date(lang, name)
                    }
                    Operator::Before | Operator::After => {
                        query::not_a_date(lang, query::NotADate { name, value })
                    }
                    Operator::OlderThan | Operator::NewerThan => query::age(lang, name),
                }
            }
            Problem::TwoDigitYear { operator, value } => query::two_digit_year(
                lang,
                query::TwoDigitYear {
                    name: operator.name(),
                    value,
                },
            ),
        }
    }
}

/// In English: the MCP server's and the CLI's language.
impl fmt::Display for Problem {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.write_str(&self.words(Lang::English))
    }
}
