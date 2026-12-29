//! The query language of hocus-owl's search (docs/spec/search-mcp.md,
//! section 2), shared by the window, the MCP server and `hocus-owl dev
//! search`: words, phrases, prefixes, `-` to exclude, Gmail-like
//! operators, and `OR`, `AND`, `( )` and `{ }` to group them, read as
//! Gmail reads them (`OR` binds tighter than the space, gmail-misses.md
//! section 2). The parser returns a typed tree, each leaf with its span
//! for the window's chips, or the first problem in plain words. It knows
//! no store: folding the values and making the SQL are `owl-store`'s.

mod date;
mod error;
mod parse;

pub use date::{AgeUnit, Clock, Day, TypedDate, typed_age, typed_date};
pub use error::{Bracket, Error, Joiner, Problem};
pub use parse::{parse, without};

use std::ops::Range;

/// A query's longest length, in characters.
pub const MAX_CHARS: usize = 1000;
/// A query's most parts: words, phrases and operators, counted as the
/// tree's leaves.
pub const MAX_PARTS: usize = 32;
/// Groups nested at most this deep.
pub const MAX_DEPTH: usize = 8;

/// A parsed query: each of its conjunctions matches one message.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Query {
    pub root: Node,
}

/// The query's tree. A group of one is its member; a negated leaf is a
/// [`Part`] with `negated`, `Not` is a negated group.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum Node {
    /// Every one must match: the space, `AND`, `( )`.
    All(Vec<Node>),
    /// One at least: `OR`, `{ }`.
    Any(Vec<Node>),
    /// `-( )`, `-{ }`.
    Not(Box<Node>),
    Part(Part),
}

impl Query {
    /// The query of `parts`, all of which must match.
    pub fn all(parts: Vec<Part>) -> Query {
        let mut nodes: Vec<Node> = parts.into_iter().map(Node::Part).collect();
        let root = match nodes.len() {
            1 => nodes.remove(0),
            _ => Node::All(nodes),
        };
        Query { root }
    }

    /// Every leaf, in the order typed: the chips, and what the store reads
    /// once a search.
    pub fn parts(&self) -> Vec<&Part> {
        let mut out = Vec::new();
        self.root.leaves(false, &mut |part, _| out.push(part));
        out
    }

    /// The leaves under no `-`, their own nor a group's (an even number of
    /// them): what a match holds, for the excerpts and `Find`; what asks
    /// for the Trash or the drafts.
    pub fn wanted(&self) -> Vec<&Part> {
        let mut out = Vec::new();
        self.root.leaves(false, &mut |part, negated| {
            if !negated {
                out.push(part);
            }
        });
        out
    }
}

impl Node {
    fn leaves<'a>(&'a self, negated: bool, f: &mut impl FnMut(&'a Part, bool)) {
        match self {
            Node::All(nodes) | Node::Any(nodes) => {
                for node in nodes {
                    node.leaves(negated, f);
                }
            }
            Node::Not(node) => node.leaves(!negated, f),
            Node::Part(part) => f(part, negated != part.negated),
        }
    }
}

/// One part of a query, as the window shows it in a chip.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Part {
    /// Bytes of the input, from the `-` to the closing quote.
    pub span: Range<usize>,
    /// Typed with a `-`: the part excludes what it matches.
    pub negated: bool,
    /// `None` for a word, a phrase or a prefix.
    pub operator: Option<Operator>,
    /// The value as typed, without its quotes (without the operator; the
    /// word itself for a word, `*` included).
    pub value: String,
    /// What it means.
    pub term: Term,
}

/// The operators, written in English as in Gmail, case aside.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub enum Operator {
    From,
    To,
    Subject,
    Filename,
    Has,
    Is,
    In,
    Label,
    Before,
    After,
    OlderThan,
    NewerThan,
}

impl Operator {
    const ALL: [Operator; 12] = [
        Operator::From,
        Operator::To,
        Operator::Subject,
        Operator::Filename,
        Operator::Has,
        Operator::Is,
        Operator::In,
        Operator::Label,
        Operator::Before,
        Operator::After,
        Operator::OlderThan,
        Operator::NewerThan,
    ];

    /// Its name as typed, without the colon.
    pub fn name(self) -> &'static str {
        match self {
            Operator::From => "from",
            Operator::To => "to",
            Operator::Subject => "subject",
            Operator::Filename => "filename",
            Operator::Has => "has",
            Operator::Is => "is",
            Operator::In => "in",
            Operator::Label => "label",
            Operator::Before => "before",
            Operator::After => "after",
            Operator::OlderThan => "older_than",
            Operator::NewerThan => "newer_than",
        }
    }

    fn from_name(name: &str) -> Option<Operator> {
        Operator::ALL
            .into_iter()
            .find(|op| op.name().eq_ignore_ascii_case(name))
    }
}

/// What a part means, for the store.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum Term {
    /// Anywhere a word is searched: subject, people, visible text,
    /// attachments' names and text.
    Text(Text),
    /// In one field only.
    Field(Field, Text),
    /// `has:attachment`.
    HasAttachment,
    /// `is:`.
    Is(State),
    /// `in:`.
    In(Place),
    /// `label:`, as typed: the store folds it.
    Label(String),
    /// Received before this local day (`before:`, `older_than:`).
    Before(Day),
    /// Received on this local day or after (`after:`, `newer_than:`).
    After(Day),
}

/// Searched text, as typed: the store folds it into tokens.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum Text {
    /// One word, which may fold into several tokens (`FA-2019-00123`).
    Word(String),
    /// Quoted words, in that order.
    Phrase(String),
    /// A word's beginning, typed with a `*` after it, which is left out.
    Prefix(String),
}

/// The fields an operator searches.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub enum Field {
    /// The From's name or address.
    From,
    /// To, Cc, and the Bcc of the user's own mail.
    To,
    Subject,
    /// An attachment's name or extension.
    Filename,
}

/// `is:`'s values.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub enum State {
    Unread,
    Read,
}

/// `in:`'s values.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub enum Place {
    Inbox,
    Sent,
    Drafts,
    Trash,
    Spam,
    /// Trash and spam included.
    Anywhere,
}
