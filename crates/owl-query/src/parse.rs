//! The hand-written parser, in two passes: the input cut into tokens
//! (words, phrases, operators with their value, brackets, `OR`, `AND`),
//! then the tree, as gmail-misses.md section 2.2 writes it:
//!
//! ```text
//! query  := and ( AND? and )*
//! and    := unit ( OR unit )*      -- OR binds tighter, as Gmail does
//! unit   := '-'? ( part | '(' query ')' | '{' unit+ '}' )
//! part   := word | "phrase" | prefix* | op:value | op:'(' query ')' | op:'{' unit+ '}'
//! ```

use std::ops::Range;

use crate::date::{self, DateError};
use crate::{
    Bracket, Clock, Error, Field, Joiner, MAX_CHARS, MAX_DEPTH, MAX_PARTS, Node, Operator, Part,
    Place, Problem, Query, State, Term, Text,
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
    let tokens = lex(input)?;
    let mut parser = Parser {
        input,
        tokens,
        at: 0,
        clock,
        leaves: 0,
    };
    let members = parser.members(None, 0, None)?;
    match grouped(Group::All, members) {
        Some(root) => Ok(Query { root }),
        None => Err(Error {
            span: 0..input.len(),
            problem: Problem::Empty,
        }),
    }
}

/// The query without the leaf at `span`, and without what it leaves
/// dangling: an `OR` or `AND` with nothing on one side, a group left
/// empty. What runs once a chip's ✕ is pressed.
pub fn without(input: &str, span: &Range<usize>) -> String {
    let Ok(tokens) = lex(input) else {
        return plain_without(input, span);
    };
    // Each token, or `None` once dropped.
    let mut slots: Vec<Option<&Token>> = tokens
        .iter()
        .map(|t| (!(t.span.start >= span.start && t.span.end <= span.end)).then_some(t))
        .collect();
    if let Some(first) = slots.iter().position(Option::is_none) {
        let last = slots.iter().rposition(Option::is_none).unwrap_or(first);
        drop_choice(&mut slots, first, last);
    }
    loop {
        let live: Vec<(usize, &Token)> = slots
            .iter()
            .enumerate()
            .filter_map(|(i, s)| s.map(|t| (i, t)))
            .collect();
        let dropped = live.iter().enumerate().find_map(|(n, &(i, token))| {
            let before = n
                .checked_sub(1)
                .and_then(|m| live.get(m))
                .map(|(_, t)| &t.kind);
            let after = live.get(n + 1);
            match &token.kind {
                Kind::Or | Kind::And => {
                    let open_before = matches!(before, None | Some(Kind::Open { .. }))
                        || matches!(before, Some(Kind::Or | Kind::And));
                    let closed_after =
                        matches!(after.map(|(_, t)| &t.kind), None | Some(Kind::Close(_)))
                            || matches!(after.map(|(_, t)| &t.kind), Some(Kind::Or | Kind::And));
                    (open_before || closed_after).then_some((i, i))
                }
                Kind::Open { bracket, .. } => match after {
                    Some(&(
                        j,
                        Token {
                            kind: Kind::Close(closing),
                            ..
                        },
                    )) if closing == bracket => Some((i, j)),
                    _ => None,
                },
                _ => None,
            }
        });
        match dropped {
            Some((first, last)) if first == last => {
                if let Some(slot) = slots.get_mut(first) {
                    *slot = None;
                }
            }
            // An emptied group goes as its leaf would, its OR with it.
            Some((first, last)) => drop_choice(&mut slots, first, last),
            None => break,
        }
    }
    let mut out = String::new();
    let mut before: Option<&Token> = None;
    for token in slots.into_iter().flatten() {
        if let Some(before) = before {
            let apart = before.span.end < token.span.start;
            if apart
                && !matches!(before.kind, Kind::Open { .. })
                && !matches!(token.kind, Kind::Close(_))
            {
                out.push(' ');
            }
        }
        out.push_str(&input[token.span.clone()]);
        before = Some(token);
    }
    out
}

/// The tokens `first..=last` dropped, and the `OR` that joined them to the
/// next choice, else to the one before: `a b OR c` without `b` is `a c`.
fn drop_choice(slots: &mut [Option<&Token>], first: usize, last: usize) {
    for slot in slots.iter_mut().take(last + 1).skip(first) {
        *slot = None;
    }
    let or = |i: usize| -> Option<usize> {
        let token = slots.get(i).copied().flatten()?;
        matches!(token.kind, Kind::Or).then_some(i)
    };
    let next = (last + 1..slots.len()).find(|&i| slots.get(i).is_some_and(Option::is_some));
    let before = (0..first)
        .rev()
        .find(|&i| slots.get(i).is_some_and(Option::is_some));
    if let Some(i) = next.and_then(or).or_else(|| before.and_then(or))
        && let Some(slot) = slots.get_mut(i)
    {
        *slot = None;
    }
}

/// The query without `span`, its spaces closed up: for a query that no
/// longer cuts into tokens.
fn plain_without(text: &str, span: &Range<usize>) -> String {
    let start = span.start.min(text.len());
    let end = span.end.clamp(start, text.len());
    let (Some(before), Some(after)) = (text.get(..start), text.get(end..)) else {
        return text.to_owned();
    };
    format!("{before} {after}")
        .split_whitespace()
        .collect::<Vec<_>>()
        .join(" ")
}

// --- The tokens ---

#[derive(Debug, Clone)]
enum Kind {
    /// `(`, `{`, with the `-` and the operator before.
    Open {
        bracket: Bracket,
        negated: bool,
        operator: Option<Operator>,
    },
    Close(Bracket),
    Or,
    And,
    /// A word, a phrase, or an operator and its value.
    Atom {
        negated: bool,
        operator: Option<Operator>,
        quoted: bool,
        /// Without its quotes.
        value: Range<usize>,
    },
}

#[derive(Debug, Clone)]
struct Token {
    kind: Kind,
    /// Bytes of the input, from the `-` to the closing quote or bracket.
    span: Range<usize>,
}

fn bracket_of(c: Option<char>) -> Option<Bracket> {
    match c {
        Some('(') => Some(Bracket::Parenthesis),
        Some('{') => Some(Bracket::Brace),
        _ => None,
    }
}

/// The input cut into tokens. Inside quotes, brackets and `OR` are text;
/// a bracket inside a word is refused.
fn lex(input: &str) -> Result<Vec<Token>, Error> {
    let mut tokens = Vec::new();
    let mut pos = 0;
    loop {
        let rest = &input[pos..];
        pos += rest.len() - rest.trim_start().len();
        let Some(c) = input[pos..].chars().next() else {
            break;
        };
        let start = pos;
        let closing = match c {
            ')' => Some(Bracket::Parenthesis),
            '}' => Some(Bracket::Brace),
            _ => None,
        };
        if let Some(bracket) = closing {
            pos += 1;
            tokens.push(Token {
                kind: Kind::Close(bracket),
                span: start..pos,
            });
            continue;
        }
        let mut ahead = input[pos..].chars().skip(1);
        let negated = c == '-'
            && ahead
                .next()
                .is_some_and(|n| !n.is_whitespace() && !")}".contains(n));
        if negated {
            pos += 1;
        }
        let operator = operator_at(&input[pos..]).map(|(operator, len)| {
            pos += len;
            operator
        });
        if let Some(bracket) = bracket_of(input[pos..].chars().next()) {
            pos += 1;
            tokens.push(Token {
                kind: Kind::Open {
                    bracket,
                    negated,
                    operator,
                },
                span: start..pos,
            });
            continue;
        }
        let quoted = input[pos..].starts_with('"');
        let value = if quoted {
            let inner = pos + 1;
            match input[inner..].find('"') {
                Some(len) => {
                    pos = inner + len + 1;
                    inner..inner + len
                }
                None => {
                    pos = input.len();
                    inner..input.len()
                }
            }
        } else {
            let (value, end) = word(input, start, pos)?;
            pos = end;
            value
        };
        let kind = match (&input[value.clone()], negated, operator, quoted) {
            ("OR", false, None, false) => Kind::Or,
            ("AND", false, None, false) => Kind::And,
            _ => Kind::Atom {
                negated,
                operator,
                quoted,
                value,
            },
        };
        tokens.push(Token {
            kind,
            span: start..pos,
        });
    }
    Ok(tokens)
}

/// A bare word from `from` up to the next white space, the closing
/// brackets after it left for the next tokens: its range, and where it
/// ends. The token began at `start` (its `-`, its operator).
fn word(input: &str, start: usize, from: usize) -> Result<(Range<usize>, usize), Error> {
    let rest = &input[from..];
    let spaced = from + rest.find(char::is_whitespace).unwrap_or(rest.len());
    let value = input[from..spaced].trim_end_matches([')', '}']);
    let end = from + value.len();
    if value.contains(['(', ')', '{', '}']) {
        return Err(Error {
            span: start..spaced,
            problem: Problem::InWord,
        });
    }
    Ok((from..end, end))
}

/// A known operator and its colon, with their length; anything else
/// (`Re:`, `https://…`) is left to be read as a word.
fn operator_at(rest: &str) -> Option<(Operator, usize)> {
    let name_len = rest
        .find(|c: char| !(c.is_ascii_alphabetic() || c == '_'))
        .unwrap_or(rest.len());
    if !rest[name_len..].starts_with(':') {
        return None;
    }
    Operator::from_name(&rest[..name_len]).map(|op| (op, name_len + 1))
}

// --- The tree ---

#[derive(Clone, Copy)]
enum Group {
    All,
    Any,
}

/// `nodes` as one: none is `None`, one is itself, a member of the same
/// kind is opened into this one.
fn grouped(group: Group, nodes: Vec<Node>) -> Option<Node> {
    let mut flat = Vec::new();
    for node in nodes {
        match (group, node) {
            (Group::All, Node::All(inner)) | (Group::Any, Node::Any(inner)) => flat.extend(inner),
            (_, node) => flat.push(node),
        }
    }
    match flat.len() {
        0 => None,
        1 => flat.pop(),
        _ => Some(match group {
            Group::All => Node::All(flat),
            Group::Any => Node::Any(flat),
        }),
    }
}

struct Parser<'a> {
    input: &'a str,
    tokens: Vec<Token>,
    at: usize,
    clock: Clock,
    leaves: usize,
}

impl Parser<'_> {
    fn peek(&self) -> Option<&Token> {
        self.tokens.get(self.at)
    }

    fn unit_next(&self) -> bool {
        matches!(
            self.peek().map(|t| &t.kind),
            Some(Kind::Atom { .. } | Kind::Open { .. })
        )
    }

    /// The members up to the end, or up to the bracket that closes the
    /// group opened at `open`, consumed; `operator` applies to every leaf
    /// (`from:(a b)`).
    fn members(
        &mut self,
        open: Option<(Bracket, usize)>,
        depth: usize,
        operator: Option<Operator>,
    ) -> Result<Vec<Node>, Error> {
        let braces = matches!(open, Some((Bracket::Brace, _)));
        let mut members = Vec::new();
        let mut first = true;
        loop {
            let Some(token) = self.peek().cloned() else {
                return match open {
                    Some((bracket, start)) => Err(Error {
                        span: start..self.input.len(),
                        problem: Problem::Unclosed(bracket),
                    }),
                    None => Ok(members),
                };
            };
            let error = |problem| Error {
                span: token.span.clone(),
                problem,
            };
            match token.kind {
                Kind::Close(bracket) => {
                    self.at += 1;
                    return match open {
                        Some((open, _)) if open == bracket => Ok(members),
                        _ => Err(error(Problem::Unopened(bracket))),
                    };
                }
                Kind::Or => return Err(error(Problem::Alone(Joiner::Or))),
                Kind::And if braces => return Err(error(Problem::AndInBraces)),
                Kind::And => {
                    self.at += 1;
                    if first || !self.unit_next() {
                        return Err(error(Problem::Alone(Joiner::And)));
                    }
                }
                Kind::Atom { .. } | Kind::Open { .. } => {
                    first = false;
                    members.extend(self.chain(depth, operator)?);
                }
            }
        }
    }

    /// Units joined by `OR`.
    fn chain(&mut self, depth: usize, operator: Option<Operator>) -> Result<Option<Node>, Error> {
        let mut choices = Vec::new();
        choices.extend(self.unit(depth, operator)?);
        while let Some(token) = self.peek().filter(|t| matches!(t.kind, Kind::Or)) {
            let span = token.span.clone();
            self.at += 1;
            if !self.unit_next() {
                return Err(Error {
                    span,
                    problem: Problem::Alone(Joiner::Or),
                });
            }
            choices.extend(self.unit(depth, operator)?);
        }
        Ok(grouped(Group::Any, choices))
    }

    /// A leaf or a group; `None` for what holds nothing to search (`-`,
    /// `&`).
    fn unit(&mut self, depth: usize, outer: Option<Operator>) -> Result<Option<Node>, Error> {
        let Some(token) = self.peek().cloned() else {
            return Ok(None);
        };
        self.at += 1;
        let own = match &token.kind {
            Kind::Atom { operator, .. } | Kind::Open { operator, .. } => *operator,
            _ => return Ok(None),
        };
        if outer.is_some() && own.is_some() {
            return Err(Error {
                span: token.span,
                problem: Problem::OperatorInGroup,
            });
        }
        let operator = own.or(outer);
        match token.kind {
            Kind::Atom {
                negated,
                quoted,
                value,
                ..
            } => {
                let Some(part) = self.leaf(&token.span, negated, operator, quoted, value)? else {
                    return Ok(None);
                };
                if self.leaves == MAX_PARTS {
                    return Err(Error {
                        span: part.span,
                        problem: Problem::TooManyParts,
                    });
                }
                self.leaves += 1;
                Ok(Some(Node::Part(part)))
            }
            Kind::Open {
                bracket, negated, ..
            } => {
                if depth == MAX_DEPTH {
                    return Err(Error {
                        span: token.span,
                        problem: Problem::TooDeep,
                    });
                }
                let start = token.span.start;
                let members = self.members(Some((bracket, start)), depth + 1, operator)?;
                let end = self
                    .at
                    .checked_sub(1)
                    .and_then(|i| self.tokens.get(i))
                    .map_or(self.input.len(), |t| t.span.end);
                let group = match bracket {
                    Bracket::Parenthesis => Group::All,
                    Bracket::Brace => Group::Any,
                };
                let node = grouped(group, members).ok_or(Error {
                    span: start..end,
                    problem: Problem::EmptyGroup,
                })?;
                Ok(Some(match negated {
                    true => Node::Not(Box::new(node)),
                    false => node,
                }))
            }
            _ => Ok(None),
        }
    }

    /// A word, a phrase, or an operator's part.
    fn leaf(
        &mut self,
        span: &Range<usize>,
        negated: bool,
        operator: Option<Operator>,
        quoted: bool,
        value: Range<usize>,
    ) -> Result<Option<Part>, Error> {
        let typed = &self.input[value];
        let Some(operator) = operator else {
            let text = match quoted {
                true => has_letters(typed).then(|| Text::Phrase(typed.to_owned())),
                false => text(typed),
            };
            return Ok(text.map(|text| Part {
                span: span.clone(),
                negated,
                operator: None,
                value: typed.to_owned(),
                term: Term::Text(text),
            }));
        };
        let start = span.start;
        let mut end = span.end;
        let mut value = typed.to_owned();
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
                let text = field_text(&value).ok_or_else(|| refused(&value, end))?;
                Term::Field(field, text)
            }
            Operator::Label if has_letters(&value) => Term::Label(value.clone()),
            Operator::Has if keyword == "attachment" => Term::HasAttachment,
            Operator::Is => Term::Is(match keyword.as_str() {
                "unread" => State::Unread,
                "read" => State::Read,
                _ => return Err(refused(&value, end)),
            }),
            Operator::In => Term::In(match keyword.as_str() {
                "inbox" => Place::Inbox,
                "sent" => Place::Sent,
                "drafts" => Place::Drafts,
                "trash" => Place::Trash,
                "spam" => Place::Spam,
                "anywhere" => Place::Anywhere,
                _ => return Err(refused(&value, end)),
            }),
            Operator::Before | Operator::After => {
                let day = self.date(operator, &mut value, &mut end, quoted, start)?;
                match operator {
                    Operator::Before => Term::Before(day),
                    _ => Term::After(day),
                }
            }
            Operator::OlderThan | Operator::NewerThan => {
                let day =
                    date::parse_age(&value, self.clock).ok_or_else(|| refused(&value, end))?;
                match operator {
                    Operator::OlderThan => Term::Before(day),
                    _ => Term::After(day),
                }
            }
            Operator::Label | Operator::Has => return Err(refused(&value, end)),
        };
        Ok(Some(Part {
            span: start..end,
            negated,
            operator: Some(operator),
            value,
            term,
        }))
    }

    /// A date, and the words after it when the date goes on without quotes
    /// (`before:mars 2024`, `after:5 mars 2024`): up to two bare words,
    /// consumed when they make the date.
    fn date(
        &mut self,
        operator: Operator,
        value: &mut String,
        end: &mut usize,
        quoted: bool,
        start: usize,
    ) -> Result<date::Day, Error> {
        let mut problem = match date::parse_date(value, self.clock) {
            Ok(day) => return Ok(day),
            Err(problem) => problem,
        };
        if !quoted {
            let mut longer = value.clone();
            let mut last = *end;
            for n in 1..=2 {
                let Some(Token {
                    kind:
                        Kind::Atom {
                            negated: false,
                            operator: None,
                            quoted: false,
                            value: word,
                        },
                    span,
                }) = self.tokens.get(self.at + n - 1)
                else {
                    break;
                };
                if span.start == last {
                    break;
                }
                last = span.end;
                longer.push(' ');
                longer.push_str(&self.input[word.clone()]);
                match date::parse_date(&longer, self.clock) {
                    Ok(day) => {
                        self.at += n;
                        *end = last;
                        *value = longer;
                        return Ok(day);
                    }
                    // `mars 24`: say what is wrong with the whole of it.
                    Err(DateError::TwoDigitYear) => {
                        problem = DateError::TwoDigitYear;
                        *end = last;
                        *value = longer.clone();
                        break;
                    }
                    Err(DateError::NotADate) => {}
                }
            }
        }
        let value = value.clone();
        Err(Error {
            span: start..*end,
            problem: match problem {
                DateError::NotADate => Problem::Value { operator, value },
                DateError::TwoDigitYear => Problem::TwoDigitYear { operator, value },
            },
        })
    }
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
