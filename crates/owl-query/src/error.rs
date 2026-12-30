//! The first problem of a query, with where it is; its words are the
//! catalogue's (`owl-words`).

use std::fmt;
use std::ops::Range;

use owl_words::number::grouped;
use owl_words::{Lang, query};

use crate::{MAX_CHARS, MAX_DEPTH, MAX_PARTS, Operator};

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
    /// A `(` or `{` that is not closed.
    Unclosed(Bracket),
    /// A `)` or `}` that closes nothing open.
    Unopened(Bracket),
    /// `OR` or `AND` at an end, doubled, or next to a bracket.
    Alone(Joiner),
    /// `()`, `{}`, or a group of what holds nothing to search.
    EmptyGroup,
    /// Groups nested deeper than [`MAX_DEPTH`].
    TooDeep,
    /// A bracket inside a word (`foo(bar`): never guessed.
    InWord,
    /// An operator inside an operator's group (`from:(to:x)`).
    OperatorInGroup,
    /// `AND` between braces, where every member is one choice.
    AndInBraces,
    /// An operator's value it cannot take (empty included).
    Value { operator: Operator, value: String },
    /// A date with a two-digit year, never guessed.
    TwoDigitYear { operator: Operator, value: String },
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Bracket {
    Parenthesis,
    Brace,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Joiner {
    Or,
    And,
}

impl Joiner {
    /// As typed: in capitals, as Gmail reads it.
    pub fn word(self) -> &'static str {
        match self {
            Joiner::Or => "OR",
            Joiner::And => "AND",
        }
    }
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
            Problem::Unclosed(Bracket::Parenthesis) => {
                query::UNCLOSED_PARENTHESIS.get(lang).to_owned()
            }
            Problem::Unclosed(Bracket::Brace) => query::UNCLOSED_BRACE.get(lang).to_owned(),
            Problem::Unopened(Bracket::Parenthesis) => {
                query::UNOPENED_PARENTHESIS.get(lang).to_owned()
            }
            Problem::Unopened(Bracket::Brace) => query::UNOPENED_BRACE.get(lang).to_owned(),
            Problem::Alone(joiner) => query::alone(lang, joiner.word()),
            Problem::EmptyGroup => query::EMPTY_GROUP.get(lang).to_owned(),
            Problem::TooDeep => query::too_deep(lang, MAX_DEPTH),
            Problem::InWord => query::IN_WORD.get(lang).to_owned(),
            Problem::OperatorInGroup => query::OPERATOR_IN_GROUP.get(lang).to_owned(),
            Problem::AndInBraces => query::AND_IN_BRACES.get(lang).to_owned(),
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
