//! The editor's history: Ctrl+Z and Ctrl+Shift+Z over iced's
//! `text_editor`, which has none (spike 2; writing.md, section 2). Edits
//! are grouped by word: a word and the spaces or signs typed after it are
//! one step, a paste or a line broken by itself is another, a move of the
//! caret ends the step. 500 steps are kept, for as long as the editor is
//! open.
//!
//! A step is kept as what it changed (where, what was there, what came),
//! not as the whole text: only the step being typed holds a copy of the
//! text it started from. What is kept beside the text (the formats,
//! richer-writing.md 4.2) is a `B`, snapshot at each step's two ends, so
//! that Ctrl+Z undoes a Ctrl+B as it undoes a word.

use std::collections::VecDeque;

use iced::widget::text_editor::{Action, Cursor, Edit, Position};

use crate::ui::grown::Content;

/// Steps kept.
pub const STEPS: usize = 500;

/// What a step changed: `removed` was at byte `at` of the text (its lines
/// joined by `\n`), `inserted` is there now.
#[derive(Debug, Clone)]
struct Step<B> {
    at: usize,
    removed: String,
    inserted: String,
    before: Cursor,
    after: Cursor,
    beside_before: B,
    beside_after: B,
}

/// The kind of edit a step is made of.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum Kind {
    /// Characters typed; whether the last was a word's.
    Typing {
        word: bool,
    },
    Deleting,
    /// A paste, an indent: alone in its step.
    Other,
}

/// The step being typed: the text and the caret it started from.
#[derive(Debug)]
struct Open<B> {
    kind: Kind,
    text: String,
    cursor: Cursor,
    beside: B,
}

#[derive(Debug)]
pub struct History<B = ()> {
    undo: VecDeque<Step<B>>,
    redo: Vec<Step<B>>,
    open: Option<Open<B>>,
}

impl<B> Default for History<B> {
    fn default() -> Self {
        History {
            undo: VecDeque::new(),
            redo: Vec::new(),
            open: None,
        }
    }
}

impl History<()> {
    /// `action` done on `content`, kept for Ctrl+Z when it edits.
    pub fn perform(&mut self, content: &mut Content, action: Action) {
        self.perform_with(content, action, &());
        self.settle(content, &());
    }

    /// The last step undone; `false` when there is none.
    pub fn undo(&mut self, content: &mut Content) -> bool {
        self.undo_with(content, &()).is_some()
    }

    /// The last step undone done again; `false` when there is none.
    pub fn redo(&mut self, content: &mut Content) -> bool {
        self.redo_with(content, &()).is_some()
    }
}

impl<B: Clone> History<B> {
    /// `action` done on `content`, kept for Ctrl+Z when it edits;
    /// `beside` is what is kept beside the text before it.
    pub fn perform_with(&mut self, content: &mut Content, action: Action, beside: &B) {
        let Action::Edit(edit) = &action else {
            // A move, a click, a selection: the word being typed ends.
            if !matches!(action, Action::Scroll { .. }) {
                self.close(content, beside);
            }
            content.perform(action);
            return;
        };
        let kind = match edit {
            Edit::Insert(c) => Kind::Typing {
                word: c.is_alphanumeric(),
            },
            Edit::Enter => Kind::Typing { word: false },
            Edit::Backspace | Edit::Delete => Kind::Deleting,
            Edit::Paste(_) | Edit::Indent | Edit::Unindent => Kind::Other,
        };
        let goes_on = match (self.open.as_ref().map(|o| o.kind), kind) {
            // A word typed after spaces or signs starts the next step.
            (Some(Kind::Typing { word: before }), Kind::Typing { word }) => before || !word,
            (Some(Kind::Deleting), Kind::Deleting) => true,
            _ => false,
        };
        if goes_on {
            if let Some(open) = &mut self.open {
                open.kind = kind;
            }
        } else {
            self.close(content, beside);
            self.open = Some(Open {
                kind,
                text: plain(content),
                cursor: content.cursor(),
                beside: beside.clone(),
            });
        }
        content.perform(action);
    }

    /// A paste or an indent is alone in its step: closed once what is
    /// beside the text followed it.
    pub fn settle(&mut self, content: &Content, beside: &B) {
        if self.open.as_ref().is_some_and(|o| o.kind == Kind::Other) {
            self.close(content, beside);
        }
    }

    /// A change made outside the editor's actions (a format, a list, plain
    /// text): one step, from `text` and `cursor` and `before` to what
    /// `content` and `after` are now.
    pub fn record(&mut self, text: String, cursor: Cursor, before: B, content: &Content, after: B) {
        self.close(content, &before);
        let (at, removed, inserted) =
            changed(&text, &plain(content)).unwrap_or((0, String::new(), String::new()));
        self.push(Step {
            at,
            removed,
            inserted,
            before: cursor,
            after: content.cursor(),
            beside_before: before,
            beside_after: after,
        });
    }

    /// The last step undone: what was beside the text before it; `None`
    /// when there is none.
    pub fn undo_with(&mut self, content: &mut Content, beside: &B) -> Option<B> {
        self.close(content, beside);
        let step = self.undo.pop_back()?;
        apply(content, &step.inserted, &step.removed, step.at, step.before);
        let back = step.beside_before.clone();
        self.redo.push(step);
        Some(back)
    }

    /// The last step undone done again: what was beside the text after it.
    pub fn redo_with(&mut self, content: &mut Content, beside: &B) -> Option<B> {
        self.close(content, beside);
        let step = self.redo.pop()?;
        apply(content, &step.removed, &step.inserted, step.at, step.after);
        let back = step.beside_after.clone();
        self.undo.push_back(step);
        Some(back)
    }

    /// Steps that Ctrl+Z would undo.
    pub fn steps(&self) -> usize {
        self.undo.len() + usize::from(self.open.is_some())
    }

    /// The step being typed, kept as what it changed.
    fn close(&mut self, content: &Content, beside: &B) {
        let Some(open) = self.open.take() else {
            return;
        };
        let now = plain(content);
        let Some((at, removed, inserted)) = changed(&open.text, &now) else {
            return;
        };
        self.push(Step {
            at,
            removed,
            inserted,
            before: open.cursor,
            after: content.cursor(),
            beside_before: open.beside,
            beside_after: beside.clone(),
        });
    }

    fn push(&mut self, step: Step<B>) {
        self.undo.push_back(step);
        if self.undo.len() > STEPS {
            self.undo.pop_front();
        }
        self.redo.clear();
    }
}

/// The editor's text, its lines joined by `\n` whatever their endings: the
/// text a draft keeps.
pub fn plain(content: &Content) -> String {
    let mut text = String::new();
    for (n, line) in content.lines().enumerate() {
        if n > 0 {
            text.push('\n');
        }
        text.push_str(&line.text);
    }
    text
}

/// Where `before` and `after` differ: the byte it starts at, what was
/// there, what is there now. `None` when they are the same.
fn changed(before: &str, after: &str) -> Option<(usize, String, String)> {
    if before == after {
        return None;
    }
    let mut start = before
        .bytes()
        .zip(after.bytes())
        .take_while(|(a, b)| a == b)
        .count();
    while !before.is_char_boundary(start) || !after.is_char_boundary(start) {
        start -= 1;
    }
    let room = before.len().min(after.len()) - start;
    let mut end = before
        .bytes()
        .rev()
        .zip(after.bytes().rev())
        .take(room)
        .take_while(|(a, b)| a == b)
        .count();
    while !before.is_char_boundary(before.len() - end) || !after.is_char_boundary(after.len() - end)
    {
        end -= 1;
    }
    Some((
        start,
        before[start..before.len() - end].to_owned(),
        after[start..after.len() - end].to_owned(),
    ))
}

/// `content` with `from` at byte `at` turned into `to`, the caret put at
/// `cursor`: its text set whole (the composer's editor grows with its
/// text, so nothing scrolls inside it).
fn apply(content: &mut Content, from: &str, to: &str, at: usize, cursor: Cursor) {
    let text = plain(content);
    let end = at + from.len();
    if text.get(at..end) != Some(from) {
        // The text changed without the history: nothing to put back.
        return;
    }
    let mut next = String::with_capacity(text.len() + to.len());
    next.push_str(&text[..at]);
    next.push_str(to);
    next.push_str(&text[end..]);
    *content = Content::with_text(&next);
    content.move_to(within(&next, cursor));
}

/// `cursor`, kept inside `text`'s lines.
fn within(text: &str, cursor: Cursor) -> Cursor {
    let lines: Vec<&str> = text.split('\n').collect();
    let fit = |p: Position| {
        let line = p.line.min(lines.len().saturating_sub(1));
        let room = lines.get(line).map_or(0, |l| l.len());
        let mut column = p.column.min(room);
        while let Some(l) = lines.get(line)
            && !l.is_char_boundary(column)
        {
            column -= 1;
        }
        Position { line, column }
    };
    Cursor {
        position: fit(cursor.position),
        selection: cursor.selection.map(fit),
    }
}

#[cfg(test)]
mod tests {
    use std::sync::Arc;

    use super::*;

    fn typed(history: &mut History, content: &mut Content, words: &str) {
        for c in words.chars() {
            let edit = if c == '\n' {
                Edit::Enter
            } else {
                Edit::Insert(c)
            };
            history.perform(content, Action::Edit(edit));
        }
    }

    #[test]
    fn undo_and_redo_go_by_word() {
        let mut content = Content::new();
        let mut history = History::default();
        typed(
            &mut history,
            &mut content,
            "Bonjour Gérard,\nVoici le devis",
        );
        assert_eq!(plain(&content), "Bonjour Gérard,\nVoici le devis");
        let mut seen = Vec::new();
        while history.undo(&mut content) {
            seen.push(plain(&content));
        }
        assert_eq!(
            seen,
            [
                "Bonjour Gérard,\nVoici le ",
                "Bonjour Gérard,\nVoici ",
                "Bonjour Gérard,\n",
                "Bonjour ",
                "",
            ]
        );
        assert!(history.redo(&mut content));
        assert!(history.redo(&mut content));
        assert_eq!(plain(&content), "Bonjour Gérard,\n");
        // Typed again: what was undone is gone for good.
        typed(&mut history, &mut content, "Merci");
        assert!(!history.redo(&mut content));
        assert!(history.undo(&mut content));
        assert_eq!(plain(&content), "Bonjour Gérard,\n");
    }

    #[test]
    fn a_paste_a_move_and_deletions_are_steps_of_their_own() {
        let mut content = Content::new();
        let mut history = History::default();
        typed(&mut history, &mut content, "Bien à vous");
        history.perform(
            &mut content,
            Action::Edit(Edit::Paste(Arc::new(",\nAlex".to_owned()))),
        );
        history.perform(
            &mut content,
            Action::Move(iced::widget::text_editor::Motion::DocumentStart),
        );
        typed(&mut history, &mut content, "Oui. ");
        for _ in 0..3 {
            history.perform(&mut content, Action::Edit(Edit::Delete));
        }
        assert_eq!(plain(&content), "Oui. n à vous,\nAlex");
        history.undo(&mut content);
        assert_eq!(plain(&content), "Oui. Bien à vous,\nAlex");
        history.undo(&mut content);
        assert_eq!(plain(&content), "Bien à vous,\nAlex");
        history.undo(&mut content);
        assert_eq!(plain(&content), "Bien à vous");
        // The caret back where the paste started.
        assert_eq!(
            content.cursor().position,
            Position {
                line: 0,
                column: "Bien à vous".len()
            }
        );
    }

    #[test]
    fn only_the_last_steps_are_kept() {
        let mut content = Content::new();
        let mut history = History::default();
        for _ in 0..STEPS + 20 {
            typed(&mut history, &mut content, "mot ");
        }
        let mut n = 0;
        while history.undo(&mut content) {
            n += 1;
        }
        assert_eq!(n, STEPS);
        assert_eq!(plain(&content).len(), 20 * "mot ".len());
    }

    #[test]
    fn a_change_is_found_whole_between_its_same_ends() {
        assert_eq!(
            changed("aaa", "aaaa"),
            Some((3, String::new(), "a".to_owned()))
        );
        assert_eq!(
            changed("été", "éte"),
            Some((3, "é".to_owned(), "e".to_owned()))
        );
        assert_eq!(changed("x", "x"), None);
    }
}
