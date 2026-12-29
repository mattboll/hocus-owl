//! The crate's integration tests: one program, each test file a module.

#![allow(
    clippy::unwrap_used,
    clippy::expect_used,
    clippy::panic,
    clippy::indexing_slicing,
    reason = "a test fails by panicking"
)]

mod dates;
mod errors;
mod forms;
mod groups;

use owl_query::{Clock, Day, Part, State, Term, Text};

/// 21 November 2026, a Saturday.
pub fn clock() -> Clock {
    Clock::new(Day::new(2026, 11, 21).unwrap())
}

/// A part in one line, for tables: `-from:word(noreply) 9..22`.
pub fn show(part: &Part) -> String {
    let text = |t: &Text| match t {
        Text::Word(w) => format!("word({w})"),
        Text::Phrase(p) => format!("phrase({p})"),
        Text::Prefix(p) => format!("prefix({p})"),
    };
    let term = match &part.term {
        Term::Text(t) | Term::Field(_, t) => text(t),
        Term::HasAttachment => "attachment".to_owned(),
        Term::Is(State::Unread) => "unread".to_owned(),
        Term::Is(State::Read) => "read".to_owned(),
        Term::In(place) => format!("{place:?}").to_lowercase(),
        Term::Label(l) => format!("label({l})"),
        Term::Before(d) => format!("before({d})"),
        Term::After(d) => format!("after({d})"),
    };
    let negated = if part.negated { "-" } else { "" };
    let operator = part
        .operator
        .map(|op| format!("{}:", op.name()))
        .unwrap_or_default();
    format!(
        "{negated}{operator}{term} {}..{}",
        part.span.start, part.span.end
    )
}

pub fn parsed(input: &str, clock: Clock) -> Vec<String> {
    match owl_query::parse(input, clock) {
        Ok(query) => query.parts().into_iter().map(show).collect(),
        Err(e) => panic!("{input:?} refused: {e} at {:?}", e.span),
    }
}
