//! The hand-written parser: one pass over the input, parts separated by
//! white space, quotes holding spaces.

use std::ops::Range;

use crate::date::{self, DateError};
use crate::{
    Clock, Error, Field, MAX_CHARS, MAX_PARTS, Operator, Part, Place, Problem, Query, State, Term,
    Text,
};

/// Parses a query typed by the user or an agent. Dates resolve against
/// `clock`'s local day.
pub fn parse(input: &str, clock: Clock) -> Result<Query, Error> {
    if let Some((cut, _)) = input.char_indices().nth(MAX_CHARS) {
        return Err(Error {
            span: cut..input.len(),
            problem: Problem::TooLong,
        });
    }
    let mut cursor = Cursor { input, pos: 0 };
    let mut parts = Vec::new();
    loop {
        cursor.skip_white_space();
        if cursor.pos == input.len() {
            break;
        }
        let Some(part) = cursor.part(clock)? else {
            continue;
        };
        if parts.len() == MAX_PARTS {
            return Err(Error {
                span: part.span,
                problem: Problem::TooManyParts,
            });
        }
        parts.push(part);
    }
    if parts.is_empty() {
        return Err(Error {
            span: 0..input.len(),
            problem: Problem::Empty,
        });
    }
    Ok(Query { parts })
}

struct Cursor<'a> {
    input: &'a str,
    pos: usize,
}

impl Cursor<'_> {
    fn rest(&self) -> &str {
        &self.input[self.pos..]
    }

    fn peek(&self) -> Option<char> {
        self.rest().chars().next()
    }

    fn skip_white_space(&mut self) {
        let rest = self.rest();
        self.pos += rest.len() - rest.trim_start().len();
    }

    /// Up to the next white space.
    fn bare(&mut self) -> Range<usize> {
        let start = self.pos;
        self.pos += self
            .rest()
            .find(char::is_whitespace)
            .unwrap_or(self.rest().len());
        start..self.pos
    }

    /// From a `"` to the next one, or to the end when it is not closed:
    /// what lies between.
    fn quoted(&mut self) -> Range<usize> {
        let start = self.pos + 1;
        match self.input[start..].find('"') {
            Some(len) => {
                self.pos = start + len + 1;
                start..start + len
            }
            None => {
                self.pos = self.input.len();
                start..self.input.len()
            }
        }
    }

    /// One part, or `None` for what holds nothing to search (`-`, `&`).
    fn part(&mut self, clock: Clock) -> Result<Option<Part>, Error> {
        let start = self.pos;
        let mut ahead = self.rest().chars();
        let negated = ahead.next() == Some('-') && ahead.next().is_some_and(|c| !c.is_whitespace());
        if negated {
            self.pos += 1;
        }
        if self.peek() == Some('"') {
            let inner = self.quoted();
            let value = &self.input[inner];
            return Ok(has_letters(value).then(|| Part {
                span: start..self.pos,
                negated,
                operator: None,
                value: value.to_owned(),
                term: Term::Text(Text::Phrase(value.to_owned())),
            }));
        }
        if let Some(operator) = self.operator() {
            return self
                .operator_part(start, negated, operator, clock)
                .map(Some);
        }
        let range = self.bare();
        let value = &self.input[range];
        let span = start..self.pos;
        refuse_syntax(value, &span)?;
        Ok(text(value).map(|text| Part {
            span,
            negated,
            operator: None,
            value: value.to_owned(),
            term: Term::Text(text),
        }))
    }

    /// A known operator and its colon, consumed; anything else (`Re:`,
    /// `https://…`) is left to be read as a word.
    fn operator(&mut self) -> Option<Operator> {
        let rest = self.rest();
        let name_len = rest
            .find(|c: char| !(c.is_ascii_alphabetic() || c == '_'))
            .unwrap_or(rest.len());
        if !rest[name_len..].starts_with(':') {
            return None;
        }
        let operator = Operator::from_name(&rest[..name_len])?;
        self.pos += name_len + 1;
        Some(operator)
    }

    fn operator_part(
        &mut self,
        start: usize,
        negated: bool,
        operator: Operator,
        clock: Clock,
    ) -> Result<Part, Error> {
        let quoted = self.peek() == Some('"');
        let range = if quoted { self.quoted() } else { self.bare() };
        let mut value = self.input[range].to_owned();
        if !quoted {
            refuse_syntax(&value, &(start..self.pos))?;
        }
        let refused = |value: &str, end: usize| Error {
            span: start..end,
            problem: Problem::Value {
                operator,
                value: value.to_owned(),
            },
        };
        let field_text = |value: &str| match quoted {
            true => has_letters(value).then(|| Text::Phrase(value.to_owned())),
            false => text(value),
        };
        let keyword = value.to_ascii_lowercase();
        let term = match operator {
            Operator::From | Operator::To | Operator::Subject | Operator::Filename => {
                let field = match operator {
                    Operator::From => Field::From,
                    Operator::To => Field::To,
                    Operator::Subject => Field::Subject,
                    _ => Field::Filename,
                };
                let text = field_text(&value).ok_or_else(|| refused(&value, self.pos))?;
                Term::Field(field, text)
            }
            Operator::Label if has_letters(&value) => Term::Label(value.clone()),
            Operator::Has if keyword == "attachment" => Term::HasAttachment,
            Operator::Is => Term::Is(match keyword.as_str() {
                "unread" => State::Unread,
                "read" => State::Read,
                "waiting" => State::Waiting,
                _ => return Err(refused(&value, self.pos)),
            }),
            Operator::In => Term::In(match keyword.as_str() {
                "inbox" => Place::Inbox,
                "sent" => Place::Sent,
                "drafts" => Place::Drafts,
                "trash" => Place::Trash,
                "spam" => Place::Spam,
                "anywhere" => Place::Anywhere,
                _ => return Err(refused(&value, self.pos)),
            }),
            Operator::Before | Operator::After => {
                let day = self.date(operator, &mut value, quoted, clock, start)?;
                match operator {
                    Operator::Before => Term::Before(day),
                    _ => Term::After(day),
                }
            }
            Operator::OlderThan | Operator::NewerThan => {
                let day =
                    date::parse_age(&value, clock).ok_or_else(|| refused(&value, self.pos))?;
                match operator {
                    Operator::OlderThan => Term::Before(day),
                    _ => Term::After(day),
                }
            }
            Operator::Label | Operator::Has => return Err(refused(&value, self.pos)),
        };
        Ok(Part {
            span: start..self.pos,
            negated,
            operator: Some(operator),
            value,
            term,
        })
    }

    /// A date, and the words after it when the date goes on without quotes
    /// (`before:mars 2024`, `after:5 mars 2024`).
    fn date(
        &mut self,
        operator: Operator,
        value: &mut String,
        quoted: bool,
        clock: Clock,
        start: usize,
    ) -> Result<date::Day, Error> {
        let mut problem = match date::parse_date(value, clock) {
            Ok(day) => return Ok(day),
            Err(problem) => problem,
        };
        let mut end = self.pos;
        if !quoted {
            let mut longer = value.clone();
            let mut pos = self.pos;
            for _ in 0..2 {
                let skipped = self.input[pos..].len() - self.input[pos..].trim_start().len();
                if skipped == 0 {
                    break;
                }
                let word_start = pos + skipped;
                let word_len = self.input[word_start..]
                    .find(char::is_whitespace)
                    .unwrap_or(self.input.len() - word_start);
                if word_len == 0 {
                    break;
                }
                pos = word_start + word_len;
                longer.push(' ');
                longer.push_str(&self.input[word_start..pos]);
                match date::parse_date(&longer, clock) {
                    Ok(day) => {
                        self.pos = pos;
                        *value = longer;
                        return Ok(day);
                    }
                    // `mars 24`: say what is wrong with the whole of it.
                    Err(DateError::TwoDigitYear) => {
                        problem = DateError::TwoDigitYear;
                        end = pos;
                        *value = longer.clone();
                        break;
                    }
                    Err(DateError::NotADate) => {}
                }
            }
        }
        self.pos = end;
        let value = value.clone();
        Err(Error {
            span: start..end,
            problem: match problem {
                DateError::NotADate => Problem::Value { operator, value },
                DateError::TwoDigitYear => Problem::TwoDigitYear { operator, value },
            },
        })
    }
}

/// `OR`, parentheses and braces, refused rather than searched as words.
fn refuse_syntax(value: &str, span: &Range<usize>) -> Result<(), Error> {
    let problem = if value == "OR" {
        Problem::Or
    } else if value.contains(['(', ')']) {
        Problem::Parentheses
    } else if value.contains(['{', '}']) {
        Problem::Braces
    } else {
        return Ok(());
    };
    Err(Error {
        span: span.clone(),
        problem,
    })
}

/// A word, or a prefix when it ends in `*`; `None` when it holds nothing
/// to search.
fn text(value: &str) -> Option<Text> {
    let stem = value.trim_end_matches('*');
    if !has_letters(stem) {
        None
    } else if stem.len() < value.len() {
        Some(Text::Prefix(stem.to_owned()))
    } else {
        Some(Text::Word(value.to_owned()))
    }
}

/// Letters or digits: what the store's folding keeps.
fn has_letters(value: &str) -> bool {
    value.chars().any(char::is_alphanumeric)
}
