//! The recipients' suggestions (writing.md, section 2; CONT-57): under À,
//! Cc or Cci from the second letter typed, up to six people this account
//! wrote to or answered, best first, as its store ranks them; ↑ ↓ and
//! Enter, or a click, make one a chip. Facts the copy holds, never a
//! guess: nothing is suggested in the text.

use std::sync::Arc;

use iced::widget::column;
use iced::{Element, Task};
use owl_link::Person;
use owl_store::Correspondent;
use owl_types::address;

use super::{Draft, Line, Msg};
use crate::stores::Store;
use crate::theme::Look;
use crate::ui;

/// At most, in the list.
const MOST: usize = 6;
/// Letters typed before the list shows.
const FROM: usize = 2;

/// The list under a field: its line, who it offers, the one ↑ ↓ chose.
#[derive(Debug, Clone)]
pub struct Suggested {
    pub line: Line,
    pub people: Vec<Correspondent>,
    /// Enter takes it: the first, unless what is typed is an address
    /// already.
    pub chosen: Option<usize>,
}

/// Everyone the account wrote to or answered, from its store, once the
/// composer opened: `me` is the address it sends from.
pub(super) fn read(store: Option<&Store>, draft: i64, me: String) -> Task<Msg> {
    let Some(store) = store.cloned() else {
        return Task::none();
    };
    let now = chrono::Utc::now().timestamp();
    Task::perform(
        async move { store.read(move |r| r.correspondents(&[me], now)).await },
        move |read| match read {
            Ok(Ok(people)) => Msg::People {
                draft,
                people: Arc::new(people),
            },
            Ok(Err(e)) => {
                tracing::warn!(error = %e, "the people written to did not read");
                Msg::Done
            }
            Err(e) => {
                tracing::warn!(error = %e, "the people written to did not read");
                Msg::Done
            }
        },
    )
}

impl Draft {
    /// The list for what `line`'s field holds now: none under two letters,
    /// nor anyone already a recipient.
    pub(super) fn suggest(&mut self, line: Line) {
        let typed = self.typing(line).trim();
        if typed.chars().count() < FROM {
            self.suggested = None;
            return;
        }
        let there = |address: &str| {
            Line::ALL.iter().any(|l| {
                self.recipients(*l)
                    .iter()
                    .any(|p| p.address.eq_ignore_ascii_case(address))
            })
        };
        let people: Vec<Correspondent> =
            owl_store::suggestions(&self.people, typed, MOST + 3 * MOST)
                .into_iter()
                .filter(|p| !there(&p.address))
                .take(MOST)
                .cloned()
                .collect();
        self.suggested = (!people.is_empty()).then(|| Suggested {
            line,
            chosen: (!address::valid(typed)).then_some(0),
            people,
        });
    }

    /// ↑ or ↓ in the list. Whether there was one to move in.
    pub(super) fn step(&mut self, down: bool) -> bool {
        let Some(list) = &mut self.suggested else {
            return false;
        };
        let last = list.people.len() - 1;
        list.chosen = Some(match (list.chosen, down) {
            (None, true) => 0,
            (None, false) => last,
            (Some(n), true) => (n + 1).min(last),
            (Some(n), false) => n.saturating_sub(1),
        });
        true
    }

    /// Enter in `line`'s field: the one chosen in its list, if any. Whether
    /// one became a chip.
    pub(super) fn take_chosen(&mut self, line: Line) -> bool {
        match self.suggested.as_ref().filter(|s| s.line == line) {
            Some(list) => match list.chosen {
                Some(n) => self.take_suggestion(line, n),
                None => false,
            },
            None => false,
        }
    }

    /// The `n`th of `line`'s list made a chip, what was typed gone.
    pub(super) fn take_suggestion(&mut self, line: Line, n: usize) -> bool {
        let Some(person) = self
            .suggested
            .take()
            .filter(|s| s.line == line)
            .and_then(|s| s.people.into_iter().nth(n))
        else {
            return false;
        };
        self.typed[line.index()].clear();
        self.recipients[line.index()].push(Person {
            name: person.name,
            address: person.address,
        });
        true
    }

    /// The list under `line`'s field, when it has one.
    pub(super) fn suggestions_view<'a>(
        &'a self,
        look: Look,
        line: Line,
    ) -> Option<Element<'a, Msg>> {
        let list = self.suggested.as_ref().filter(|s| s.line == line)?;
        let mut items = column![].spacing(2);
        for (n, person) in list.people.iter().enumerate() {
            let (words, value) = match &person.name {
                Some(name) => (name.clone(), Some(person.address.clone())),
                None => (person.address.clone(), None),
            };
            let mut choice = ui::popover::choice(look, words, Msg::Suggestion(line, n))
                .checked(list.chosen == Some(n));
            if let Some(value) = value {
                choice = choice.value(value);
            }
            items = items.push(choice);
        }
        Some(ui::popover::card(look, items.into()))
    }
}
