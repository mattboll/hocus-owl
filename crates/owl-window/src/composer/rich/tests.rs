//! The editor's model in the editor (richer-writing.md 4.8): typing in and
//! around runs, Enter and Backspace in lists, undo and redo with formats,
//! "Texte brut" and back.

use iced::widget::text_editor::{Action, Edit, Motion};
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

#[test]
fn a_paste_of_html_keeps_what_the_list_holds_and_drops_the_rest() {
    let mut f = Fixture::new("Avant ");
    f.ed().paste_html(
        "<p><b>gras</b> et <span style=\"font-size:20px;background:yellow\">grand</span> \
         <font color=\"#d00000\">rouge</font></p><ul><li>un</li>\
         <li><a href=\"https://ondine.example/\">lien</a></li></ul>",
    );
    assert_eq!(f.text(), "Avant gras et grand rouge\n• un\n• lien");
    let line = &f.rich.formats.lines[0];
    let bold = line.runs.iter().find(|r| r.marks.bold).unwrap();
    assert_eq!(bold.range, 6..10);
    let red = line.runs.iter().find(|r| r.marks.colour.is_some()).unwrap();
    assert_eq!(red.marks.colour, Some(Colour::Red));
    assert!(!line.runs.iter().any(|r| r.range == (14..19)));
    assert_eq!(f.rich.formats.lines[1].kind, Kind::Bullet(0));
    let at = Pos { line: 2, col: 6 };
    assert_eq!(
        f.rich.formats.marks_at(at).link.as_deref(),
        Some("https://ondine.example/")
    );
    // One step of the history: Ctrl+Z takes it all back.
    assert!(f.ed().undo());
    assert_eq!(f.text(), "Avant ");
    assert!(f.rich.formats.is_plain());
}

#[test]
fn html_without_words_is_left_to_the_clipboards_text() {
    // An image alone, or an empty offer: nothing done, the text is pasted
    // instead (#217).
    for html in [
        "",
        "<img src=\"cid:logo\">",
        "<meta charset='utf-8'><p> </p>",
    ] {
        let mut f = Fixture::new("Avant ");
        assert!(!f.ed().paste_html(html), "{html:?}");
        assert_eq!(f.text(), "Avant ");
        assert!(!f.ed().undo());
    }
    // What browsers, office suites and editors put there keeps its words.
    for (html, words) in [
        (
            "<meta http-equiv=\"content-type\" content=\"text/html; charset=utf-8\">\
             <html><body>\n<!--StartFragment--><span>Bonjour</span><!--EndFragment-->\n</body></html>",
            "Avant Bonjour",
        ),
        (
            "<!DOCTYPE html><html><head><meta charset=\"utf-8\"><title></title>\
             <style type=\"text/css\">p { margin: 0 }</style></head>\
             <body lang=\"fr-FR\"><p>un</p><p>deux</p></body></html>",
            "Avant un\ndeux",
        ),
        (
            "<meta charset='utf-8'><div style=\"color: #d4d4d4;white-space: pre;\">\
             <div><span>let a = 1;</span></div></div>",
            "Avant let a = 1;",
        ),
    ] {
        let mut f = Fixture::new("Avant ");
        assert!(f.ed().paste_html(html), "{html:?}");
        assert_eq!(f.text(), words);
    }
}

#[test]
fn a_paste_in_plain_text_keeps_only_the_words() {
    let mut f = Fixture::new("");
    f.rich.plain = true;
    f.ed().paste_html("<b>gras</b>");
    assert_eq!(f.text(), "gras");
    assert!(f.rich.formats.is_plain());
}

#[test]
fn what_the_phones_copy_lost_is_said_until_the_first_change() {
    use crate::composer::view::changed_elsewhere;
    use owl_compose::rich::{Dropped, Formats};
    use owl_words::Lang;
    let dropped = Dropped {
        highlight: true,
        colours: true,
        ..Dropped::default()
    };
    let json = Formats::of_text("Salut").to_json_dropped(dropped);
    let rich = Rich::of("Salut", Some(&json));
    assert_eq!(rich.dropped, dropped);
    assert_eq!(
        changed_elsewhere(Lang::French, rich.dropped).as_deref(),
        Some(
            "Modifié ailleurs\u{202f}: le surlignage n’est pas gardé ici, \
             les couleurs prennent celles de la palette."
        )
    );
    let many = Dropped {
        size: true,
        font: true,
        image: true,
        ..Dropped::default()
    };
    assert_eq!(
        changed_elsewhere(Lang::English, many).as_deref(),
        Some(
            "Changed elsewhere: the text size, the font and the image in the text \
             are not kept here."
        )
    );
    assert_eq!(changed_elsewhere(Lang::French, Dropped::default()), None);
}

#[test]
fn the_palette_steps_round_its_ends() {
    assert_eq!(palette_step(0, false), Colour::ALL.len());
    assert_eq!(palette_step(Colour::ALL.len(), true), 0);
    assert_eq!(palette_colour(0), None);
    assert_eq!(palette_colour(1), Some(Colour::ALL[0]));
}
