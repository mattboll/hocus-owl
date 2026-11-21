//! The first problem of a query, in plain words (English until Sprint 5's
//! catalogue), with where it is.

use std::fmt;
use std::ops::Range;

use crate::{MAX_PARTS, Operator};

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

const DATES: &str = "2024-03-05, 05/03/2024, mars 2024 or 2024";

impl fmt::Display for Problem {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            Problem::Empty => f.write_str("Type a word or a filter."),
            Problem::TooLong => f.write_str("A search holds at most 1,000 characters."),
            Problem::TooManyParts => {
                write!(f, "A search holds at most {MAX_PARTS} words and filters.")
            }
            Problem::Or => f.write_str("OR is not supported yet: every word must match."),
            Problem::Parentheses => {
                f.write_str("Parentheses are not supported yet: every word must match.")
            }
            Problem::Braces => {
                f.write_str("Braces { } are not supported yet: every word must match.")
            }
            Problem::Value { operator, value } => {
                let name = operator.name();
                match operator {
                    Operator::From => write!(
                        f,
                        "from: needs a name or an address, such as from:helene or from:ateliers-vauquois.example."
                    ),
                    Operator::To => {
                        write!(f, "to: needs a name or an address, such as to:helene.")
                    }
                    Operator::Subject => write!(
                        f,
                        "subject: needs a word, or words in quotes, such as subject:\"compte rendu\"."
                    ),
                    Operator::Filename => {
                        write!(
                            f,
                            "filename: needs a name or an extension, such as filename:pdf."
                        )
                    }
                    Operator::Label => {
                        write!(f, "label: needs a label, such as label:projets/ete.")
                    }
                    Operator::Has => f.write_str("has: takes attachment."),
                    Operator::Is => f.write_str("is: takes unread, read or waiting."),
                    Operator::In => {
                        f.write_str("in: takes inbox, sent, drafts, trash, spam or anywhere.")
                    }
                    Operator::Before | Operator::After if value.is_empty() => {
                        write!(f, "{name}: needs a date such as {DATES}.")
                    }
                    Operator::Before | Operator::After => {
                        write!(
                            f,
                            "{name}: needs a date such as {DATES}; {value} is not a date."
                        )
                    }
                    Operator::OlderThan | Operator::NewerThan => write!(
                        f,
                        "{name}: needs an age such as 7d (days), 2w (weeks), 3m (months) or 1y (years)."
                    ),
                }
            }
            Problem::TwoDigitYear { operator, value } => write!(
                f,
                "{}: needs the year in four digits, such as 05/03/2024; {value} could be more than one date.",
                operator.name()
            ),
        }
    }
}
