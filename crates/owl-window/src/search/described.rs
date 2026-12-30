//! A search for screen readers (window-reading.md, section 13): its
//! results a list box named by the query and their count, the rows on
//! screen with their positions, each named as the list's are, with its
//! account under "Tous les comptes" and where its words were found; the
//! query's chips and where it searches; a query that does not run, its
//! words.

use owl_words::{Lang, search as words, when};

use super::{Item, Msg, Scope, Search};
use crate::a11y::{Acts, Node, Role, join};
use crate::list;
use crate::ui;

impl Search {
    /// The key of the result the keys are on, for the screen reader's
    /// focus.
    pub fn cursor_key(&self) -> Option<String> {
        let id = self.shown.as_ref()?.cursor?;
        Some(format!("hit:{}:{}", id.account, id.conversation))
    }

    pub fn accessible(&self, lang: Lang, acts: &mut Acts<Msg>) -> Option<Node> {
        let shown = self.shown.as_ref()?;
        let counted = match &shown.query {
            Err(error) => join(&[words::NOT_RUN.get(lang), &error.problem.words(lang)]),
            Ok(_) if shown.done() || !shown.hits.is_empty() => {
                words::conversations(lang, shown.hits.len() as u64)
            }
            Ok(_) => String::new(),
        };
        let mut results = Node::new("search", Role::ListBox, join(&[&shown.text, &counted]));
        let clear = Node::new("search:clear", Role::Button, words::CLEAR.get(lang))
            .shortcut(lang, crate::shortcut::escape(lang));
        results = results.child(acts.click(clear, Msg::Clear));
        if let Ok(query) = &shown.query {
            // Each word of the query a chip, its ✕ taking it out; then
            // where it searches, as the view shows them.
            for (n, part) in query.parts().into_iter().enumerate() {
                let chip = super::chip(lang, part);
                let remove = Node::new(
                    format!("search:chip:{n}"),
                    Role::Button,
                    owl_words::composer::remove(lang, &chip.value),
                );
                results = results.child(acts.click(remove, Msg::Remove(chip.span)));
            }
            let mut scopes: Vec<(String, Scope)> = shown
                .options
                .iter()
                .map(|(id, name)| (name.clone(), Scope::Account(id.clone())))
                .collect();
            scopes.push((words::ALL_ACCOUNTS.get(lang).to_owned(), Scope::All));
            let count = scopes.len();
            for (n, (name, scope)) in scopes.into_iter().enumerate() {
                let choice = Node::new(format!("search:scope:{n}"), Role::RadioButton, name)
                    .checked(shown.scope == scope)
                    .set(n + 1, count);
                results = results.child(acts.click(choice, Msg::Scope(scope)));
            }
        }
        if !shown.hits.is_empty() {
            let all = shown.all_checked();
            let said = if all {
                owl_words::triage::UNCHECK_ALL
            } else {
                owl_words::triage::CHECK_ALL
            };
            let node = Node::new("search:check-all", Role::CheckBox, said.get(lang)).checked(all);
            results = results.child(acts.click(node, Msg::CheckAll));
        }
        if let Some(batch) = shown.batch() {
            results = results.child(list::batch_described(lang, "search:batch", batch, acts));
        }
        let range = shown.heights.range(
            shown.offset - ui::row::HEIGHT,
            shown.height + 2.0 * ui::row::HEIGHT,
        );
        let total = shown.hits.len();
        for i in range {
            let Some(Item::Row(n)) = shown.items.get(i).copied() else {
                continue;
            };
            let Some(hit) = shown.hits.get(n) else {
                continue;
            };
            let target = shown.account(hit);
            let name = match shown.row(hit) {
                Some(row) => {
                    let time = when::short(lang, self.clock.local(row.date), self.clock.today());
                    let gmail = target.is_some_and(|t| t.gmail);
                    let account = match (shown.scope == Scope::All, target) {
                        (true, Some(target)) => target.name.as_str(),
                        _ => "",
                    };
                    let found = shown
                        .found(hit)
                        .map(|f| {
                            words::found_in(lang, f.name.as_deref().unwrap_or(f.mime_type.as_str()))
                        })
                        .unwrap_or_default();
                    join(&[
                        account,
                        &list::row_words(lang, row, &time, false, gmail, &self.clock),
                        &found,
                    ])
                }
                None => String::new(),
            };
            let id = hit.id();
            let key = format!("hit:{}:{}", hit.account, hit.conversation);
            let mut node = Node::new(key.clone(), Role::Row, name)
                .selected(shown.cursor == Some(id))
                .set(n + 1, total);
            if let Some(row) = shown.row(hit) {
                node = node.children(list::row_tools(
                    lang,
                    &key,
                    row,
                    shown.is_checked(id),
                    Msg::Check {
                        hit: id,
                        range: false,
                    },
                    |act| Msg::Act(act, Some(id)),
                    Msg::Later(crate::later::Msg::Open(crate::later::From::Hit(id))),
                    target.map_or(crate::triage::Offers::ALL, |t| t.offers),
                    acts,
                ));
            }
            results = results.child(acts.click(node, Msg::Press(id)));
        }
        Some(results)
    }
}
