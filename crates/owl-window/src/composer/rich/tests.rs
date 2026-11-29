//! The editor's model in the editor (richer-writing.md 4.8): typing in and
//! around runs, Enter and Backspace in lists, undo and redo with formats,
//! "Texte brut" and back.

use iced::widget::text_editor::{Action, Content, Edit, Motion};
use owl_compose::rich::{Kind, Mark, Pos};

use super::*;

struct Fixture {
    content: Content,
    history: History<Beside>,
    rich: Rich,
}

impl Fixture {
    fn new(text: &str) -> Fixture {
        let content = Content::with_text(text);
        let mut f = Fixture {
            content,
            history: History::default(),
            rich: Rich::of(text, Some("[]")),
        };
        f.ed().content.perform(Action::Move(Motion::DocumentEnd));
        f
    }

    fn ed(&mut self) -> Ed<'_> {
        Ed {
            content: &mut self.content,
            history: &mut self.history,
            rich: &mut self.rich,
        }
    }

    fn act(&mut self, action: Action) {
        self.ed().edit(action);
    }

    fn typed(&mut self, words: &str) {
        for c in words.chars() {
            let edit = if c == '\n' {
                Edit::Enter
            } else {
                Edit::Insert(c)
            };
            self.act(Action::Edit(edit));
        }
    }

    fn text(&self) -> String {
        plain(&self.content)
    }

    /// Selects `from..to` of line `line`, in characters.
    fn select(&mut self, line: usize, from: usize, to: usize) {
        self.act(Action::Move(Motion::DocumentStart));
        for _ in 0..line {
            self.act(Action::Move(Motion::Down));
        }
        self.act(Action::Move(Motion::Home));
        for _ in 0..from {
            self.act(Action::Move(Motion::Right));
        }
        for _ in from..to {
            self.act(Action::Select(Motion::Right));
        }
    }

    fn run_text(&self, line: usize) -> Vec<(String, Marks)> {
        let text = self.text();
        let l = text.split('\n').nth(line).unwrap_or_default().to_owned();
        self.rich.formats.lines[line]
            .runs
            .iter()
            .map(|r| (l[r.range.clone()].to_owned(), r.marks.clone()))
            .collect()
    }
}

fn bold() -> Marks {
    Marks {
        bold: true,
        ..Marks::default()
    }
}

#[test]
fn ctrl_b_then_typing_writes_bold_and_ctrl_z_undoes_the_format() {
    let mut f = Fixture::new("");
    f.ed().format(Format::Mark(Mark::Bold));
    f.typed("Gras");
    f.ed().format(Format::Mark(Mark::Bold));
    f.typed(" puis été");
    assert_eq!(f.text(), "Gras puis été");
    assert_eq!(f.run_text(0), vec![("Gras".to_owned(), bold())]);

    // On a selection: the format is one step of the history.
    f.select(0, 10, 13);
    f.ed().format(Format::Mark(Mark::Underline));
    assert!(marks(&f.content, &f.rich).underline);
    assert!(f.ed().undo());
    assert_eq!(f.run_text(0), vec![("Gras".to_owned(), bold())]);
    assert!(f.ed().redo());
    assert_eq!(f.run_text(0).len(), 2);
    assert_eq!(f.text(), "Gras puis été");
}

#[test]
fn deleting_across_runs_shrinks_them() {
    let mut f = Fixture::new("abcdef");
    f.select(0, 1, 4);
    f.ed().format(Format::Mark(Mark::Italic));
    f.select(0, 3, 5);
    f.act(Action::Edit(Edit::Backspace));
    assert_eq!(f.text(), "abcf");
    assert_eq!(f.run_text(0)[0].0, "bc");
    // Backspace and Delete with no selection.
    f.act(Action::Edit(Edit::Backspace));
    assert_eq!(f.run_text(0)[0].0, "b");
    f.act(Action::Move(Motion::Home));
    f.act(Action::Edit(Edit::Delete));
    assert_eq!(f.text(), "bf");
    assert_eq!(f.run_text(0)[0].0, "b");
}

#[test]
fn a_list_continues_on_enter_and_ends_on_an_empty_item() {
    let mut f = Fixture::new("");
    f.ed().format(Format::Numbers);
    f.typed("un\ndeux\n");
    assert_eq!(f.text(), "1. un\n2. deux\n3. ");
    // Enter on the empty item: a paragraph.
    f.act(Action::Edit(Edit::Enter));
    assert_eq!(f.text(), "1. un\n2. deux\n");
    assert_eq!(f.rich.formats.lines[2].kind, Kind::Para);
    f.typed("fin");
    // Backspace at an item's start: a paragraph again.
    f.select(0, 3, 3);
    f.act(Action::Edit(Edit::Backspace));
    assert_eq!(f.text(), "un\n1. deux\nfin");
    // Tab nests an item; Ctrl+Z puts it back.
    f.select(1, 3, 3);
    f.act(Action::Edit(Edit::Indent));
    assert_eq!(f.text(), "un\n    1. deux\nfin");
    assert!(f.ed().undo());
    assert_eq!(f.text(), "un\n1. deux\nfin");
    assert_eq!(f.rich.formats.lines[1].kind, Kind::Numbered(0));
}

#[test]
fn plain_text_drops_the_formats_and_ctrl_z_restores_them() {
    let mut f = Fixture::new("");
    f.ed().format(Format::Bullets);
    f.typed("lien");
    f.select(0, 2, 6);
    f.rich.link = Some(LinkField {
        value: "www.example.com".to_owned(),
    });
    assert!(f.ed().link_kept());
    assert_eq!(
        f.run_text(0)[0].1.link.as_deref(),
        Some("https://www.example.com")
    );
    assert!(f.ed().set_plain(true));
    assert_eq!(f.text(), "- lien <https://www.example.com>");
    assert!(f.rich.formats.is_plain());
    assert!(f.ed().undo());
    assert!(!f.rich.plain);
    assert_eq!(f.text(), "• lien");
    assert_eq!(f.rich.formats.lines[0].kind, Kind::Bullet(0));
    let at = Pos { line: 0, col: 8 };
    assert!(f.rich.formats.marks_at(at).link.is_some());
}
