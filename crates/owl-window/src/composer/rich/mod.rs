//! Rich text in the composer (richer-writing.md section 4): iced's
//! `text_editor` with the formats beside the text ([`owl_compose::rich`]),
//! moved by each edit, drawn by the highlighter ([`hl`]) and the underline
//! canvas ([`under`]); the bar's toggles, the palette, links, lists and
//! "Texte brut". Each change of formats is a step of the history, so Ctrl+Z
//! undoes a Ctrl+B as it undoes a word.

pub mod hl;
pub mod under;

use std::cell::RefCell;
use std::sync::Arc;

use iced::widget::text_editor::{Action, Cursor, Edit, Position};

use crate::ui::grown::Content;
use owl_compose::rich::{
    self, Colour, Dropped, Formats, Kind, Mark, Marks, Pos, Structure, at_item_start, empty_item,
    indent_item, normalize, set_kind,
};

use crate::ui::history::{History, plain};

/// What the history keeps beside the text: the formats, and whether the
/// mail is in plain text.
pub type Beside = (Arc<Formats>, bool);

/// A press on the bar, or its key.
#[derive(Debug, Clone, PartialEq)]
pub enum Format {
    Mark(Mark),
    Colour(Option<Colour>),
    Bullets,
    Numbers,
    Quote,
    /// Ctrl+K: the link's field opens.
    Link,
}

/// A change of format, said by screen readers once (richer-writing.md
/// 4.3: "Gras activé"), until the next edit or move.
#[derive(Debug, Clone, Copy, PartialEq)]
pub enum Said {
    Mark(Mark, bool),
    Colour(Option<Colour>),
    Bullets(bool),
    Numbers(bool),
    Quote(bool),
    Link(bool),
    /// "Texte brut" on, or "Mise en forme" back.
    Plain(bool),
}

/// The bar's state: what a change is found in.
fn state(content: &Content, rich: &Rich) -> (Marks, Kind) {
    (marks(content, rich), kind(content, rich))
}

/// What changed between two states of the bar: what was turned on first,
/// else what was turned off.
fn said(before: &(Marks, Kind), after: &(Marks, Kind)) -> Option<Said> {
    let ((b, bk), (a, ak)) = (before, after);
    let kinds = |k: &Kind| {
        [
            matches!(k, Kind::Bullet(_)),
            matches!(k, Kind::Numbered(_)),
            *k == Kind::Quote,
        ]
    };
    let (bk, ak) = (kinds(bk), kinds(ak));
    let line = |i: usize, on: bool| match i {
        0 => Said::Bullets(on),
        1 => Said::Numbers(on),
        _ => Said::Quote(on),
    };
    [Mark::Bold, Mark::Italic, Mark::Underline]
        .into_iter()
        .find(|m| m.of(b) != m.of(a))
        .map(|m| Said::Mark(m, m.of(a)))
        .or_else(|| (b.colour != a.colour).then_some(Said::Colour(a.colour)))
        .or_else(|| (b.link.is_some() != a.link.is_some()).then_some(Said::Link(a.link.is_some())))
        .or_else(|| (0..3).find(|&i| ak[i] && !bk[i]).map(|i| line(i, true)))
        .or_else(|| (0..3).find(|&i| bk[i] && !ak[i]).map(|i| line(i, false)))
}

/// The link's field under the bar, open.
#[derive(Debug, Clone, Default, PartialEq)]
pub struct LinkField {
    pub value: String,
}

/// The composer's rich state.
#[derive(Default)]
pub struct Rich {
    pub formats: Arc<Formats>,
    /// "Texte brut", for this mail.
    pub plain: bool,
    /// Marks chosen with no selection: what is typed next takes them.
    pub pending: Option<Marks>,
    pub link: Option<LinkField>,
    /// The palette's menu, open, and the choice ← → stand on (0 is
    /// "Automatique").
    pub palette: Option<usize>,
    /// What a read back of the server's copy, edited elsewhere, could not
    /// hold (section 4.6): said over the text until his first change.
    pub dropped: Dropped,
    /// The last change of format, said once.
    pub said: Option<Said>,
    pub under: RefCell<under::Under>,
}

impl Rich {
    /// A draft's text and its formats as the store keeps them (`None`:
    /// plain text).
    pub fn of(text: &str, formats: Option<&str>) -> Rich {
        Rich {
            formats: Arc::new(match formats {
                Some(json) => Formats::from_json(json, text),
                None => Formats::of_text(text),
            }),
            plain: formats.is_none(),
            dropped: formats.map(Formats::dropped_of_json).unwrap_or_default(),
            ..Rich::default()
        }
    }

    pub fn beside(&self) -> Beside {
        (self.formats.clone(), self.plain)
    }

    /// What the history gives back, its version moved past the current
    /// one so that the highlighter draws it again.
    fn restore(&mut self, (formats, plain): Beside) {
        let version = self.formats.version;
        let mut f = (*formats).clone();
        f.version = version;
        f.touched(0);
        self.formats = Arc::new(f);
        self.plain = plain;
        self.pending = None;
        self.said = None;
    }
}

/// The palette's choice at the caret: 0 "Automatique", then the five.
pub fn palette_at(content: &Content, rich: &Rich) -> usize {
    marks(content, rich)
        .colour
        .and_then(|c| Colour::ALL.iter().position(|a| *a == c))
        .map_or(0, |n| n + 1)
}

/// The palette's next choice (`forward`) or previous, round its ends.
pub fn palette_step(at: usize, forward: bool) -> usize {
    let n = Colour::ALL.len() + 1;
    if forward {
        (at + 1) % n
    } else {
        (at + n - 1) % n
    }
}

/// The colour of the palette's choice `at`.
pub fn palette_colour(at: usize) -> Option<Colour> {
    at.checked_sub(1).and_then(|n| Colour::ALL.get(n).copied())
}

fn pos(p: Position) -> Pos {
    Pos {
        line: p.line,
        col: p.column,
    }
}

/// The cursor's selection, in order; both ends the caret without one.
fn span(c: Cursor) -> (Pos, Pos) {
    let a = pos(c.position);
    let b = c.selection.map_or(a, pos);
    (a.min(b), a.max(b))
}

fn lines_of(content: &Content) -> Vec<String> {
    content.lines().map(|l| l.text.into_owned()).collect()
}

/// The editor's text, its history and its formats, borrowed together.
pub struct Ed<'a> {
    pub content: &'a mut Content,
    pub history: &'a mut History<Beside>,
    pub rich: &'a mut Rich,
}

/// The marks the bar shows: the selection's, or what typing takes.
pub fn marks(content: &Content, rich: &Rich) -> Marks {
    let (from, to) = span(content.cursor());
    if from == to {
        return rich
            .pending
            .clone()
            .unwrap_or_else(|| rich.formats.marks_at(from));
    }
    let lines = lines_of(content);
    let lines: Vec<&str> = lines.iter().map(String::as_str).collect();
    rich.formats.marks_over(from, to, &lines)
}

/// The caret's line's kind.
pub fn kind(content: &Content, rich: &Rich) -> Kind {
    let at = content.cursor().position.line;
    rich.formats.lines.get(at).map_or(Kind::Para, |l| l.kind)
}

impl Ed<'_> {
    fn marks(&self) -> Marks {
        marks(self.content, self.rich)
    }

    /// An action of the editor, its formats moved with it.
    pub fn edit(&mut self, action: Action) {
        if !matches!(action, Action::Scroll { .. }) {
            self.rich.said = None;
        }
        if !matches!(action, Action::Edit(_)) {
            // A move ends what a toggle with no selection chose.
            if !matches!(action, Action::Scroll { .. }) {
                self.rich.pending = None;
            }
            self.history
                .perform_with(self.content, action, &self.rich.beside());
            return;
        }
        let beside = self.rich.beside();
        if self.rich.plain {
            self.history.perform_with(self.content, action, &beside);
            self.history.settle(self.content, &self.rich.beside());
            return;
        }
        let before = self.content.cursor();
        let (from, to) = span(before);
        let selected = from != to;
        let kind = self
            .rich
            .formats
            .lines
            .get(from.line)
            .map_or(Kind::Para, |l| l.kind);
        let line = self
            .content
            .line(from.line)
            .map(|l| l.text.into_owned())
            .unwrap_or_default();
        match &action {
            // Enter on an empty item ends the list; Backspace at an item's
            // start turns it back into a paragraph.
            Action::Edit(Edit::Enter) if !selected && empty_item(kind, &line) => {
                self.structure(|lines, f| set_kind(lines, f, from.line, from.line, kind));
                return;
            }
            Action::Edit(Edit::Backspace) if !selected && at_item_start(kind, &line, from.col) => {
                self.structure(|lines, f| set_kind(lines, f, from.line, from.line, kind));
                return;
            }
            Action::Edit(Edit::Indent | Edit::Unindent) if kind.is_list() => {
                let deeper = matches!(action, Action::Edit(Edit::Indent));
                self.structure(|lines, f| {
                    indent_item(lines, f, from.line, deeper).unwrap_or_default()
                });
                return;
            }
            _ => {}
        }
        let lines_before = self.content.line_count();
        let Action::Edit(edit) = &action else { return };
        let edit = edit.clone();
        self.history.perform_with(self.content, action, &beside);
        let after = pos(self.content.cursor().position);
        let pending = self.rich.pending.clone();
        let f = Arc::make_mut(&mut self.rich.formats);
        let mut fresh = None;
        match edit {
            Edit::Insert(c) => {
                f.delete(from, to);
                f.insert(from, c.encode_utf8(&mut [0; 4]), pending.as_ref());
            }
            Edit::Paste(text) => {
                f.delete(from, to);
                f.insert(from, &text, pending.as_ref());
            }
            Edit::Enter => {
                f.delete(from, to);
                f.insert(from, "\n", pending.as_ref());
                fresh = Some(from.line + 1);
            }
            Edit::Backspace | Edit::Delete if selected => f.delete(from, to),
            Edit::Backspace => f.delete(after, from),
            Edit::Delete => {
                if self.content.line_count() < lines_before {
                    f.delete(
                        from,
                        Pos {
                            line: from.line + 1,
                            col: 0,
                        },
                    );
                } else {
                    let now = self.content.line(from.line).map_or(0, |l| l.text.len());
                    let gone = line.len().saturating_sub(now);
                    f.delete(
                        from,
                        Pos {
                            line: from.line,
                            col: from.col + gone,
                        },
                    );
                }
            }
            // A tab outside a list: the line's runs move with the text.
            Edit::Indent | Edit::Unindent => {
                let now = self.content.line(from.line).map_or(0, |l| l.text.len());
                let grew = now as isize - line.len() as isize;
                if grew > 0 {
                    f.insert(
                        Pos {
                            line: from.line,
                            col: 0,
                        },
                        &" ".repeat(grew as usize),
                        None,
                    );
                } else if grew < 0 {
                    f.delete(
                        Pos {
                            line: from.line,
                            col: 0,
                        },
                        Pos {
                            line: from.line,
                            col: (-grew) as usize,
                        },
                    );
                }
            }
        }
        // The formats always have the text's lines.
        let n = self.content.line_count();
        f.lines.resize_with(n.max(1), Default::default);
        if f.lines.iter().any(|l| l.kind != Kind::Para) {
            let mut lines = lines_of(self.content);
            let s = normalize(&mut lines, f, fresh);
            if !s.shifted.is_empty() {
                let cursor = self.content.cursor();
                self.reset(&lines, cursor, &s);
            }
        }
        self.history.settle(self.content, &self.rich.beside());
    }

    /// A paste that offered HTML (section 4.4): its text, and its
    /// formats mapped to the list by the reader's mapping, laid on it; one
    /// step of the history. False, and nothing done, when the HTML holds
    /// no words (an image alone, an empty offer): the clipboard's text is
    /// the paste then (#217).
    pub fn paste_html(&mut self, html: &str) -> bool {
        let read = rich::read(html);
        if read.text.trim().is_empty() {
            return false;
        }
        if self.rich.plain || read.formats.is_plain() {
            self.edit(Action::Edit(Edit::Paste(Arc::new(read.text))));
            return true;
        }
        let before = self.rich.beside();
        let text = plain(self.content);
        let cursor = self.content.cursor();
        let (from, to) = span(cursor);
        self.content
            .perform(Action::Edit(Edit::Paste(Arc::new(read.text.clone()))));
        let ends: Vec<usize> = self.content.lines().map(|l| l.text.len()).collect();
        let f = Arc::make_mut(&mut self.rich.formats);
        f.delete(from, to);
        // What it pasted takes its own marks, not those around it.
        f.insert(from, &read.text, Some(&Marks::default()));
        f.lines.resize_with(ends.len().max(1), Default::default);
        for (n, line) in read.formats.lines.iter().enumerate() {
            let at = from.line + n;
            let shift = if n == 0 { from.col } else { 0 };
            if (n > 0 || from.col == 0)
                && let Some(l) = f.lines.get_mut(at)
            {
                l.kind = line.kind;
            }
            for run in &line.runs {
                let p = |col: usize| Pos {
                    line: at,
                    col: col + shift,
                };
                let marks = run.marks.clone();
                f.apply(p(run.range.start), p(run.range.end), &ends, |_| {
                    marks.clone()
                });
            }
        }
        f.touched(from.line);
        let mut lines = lines_of(self.content);
        let s = normalize(&mut lines, f, None);
        if !s.shifted.is_empty() {
            let cursor = self.content.cursor();
            self.reset(&lines, cursor, &s);
        }
        self.rich.pending = None;
        self.history
            .record(text, cursor, before, self.content, self.rich.beside());
        true
    }

    /// The text set whole (a list's marks changed), the caret moved with
    /// its line's start.
    fn reset(&mut self, lines: &[String], cursor: Cursor, s: &Structure) {
        let text = lines.join("\n");
        let moved = |p: Position| Position {
            line: p.line,
            column: p.column.saturating_add_signed(s.shift_of(p.line)),
        };
        *self.content = Content::with_text(&text);
        self.content.move_to(Cursor {
            position: moved(cursor.position),
            selection: cursor.selection.map(moved),
        });
    }

    /// A change of the lines' kinds, one step of the history.
    fn structure(&mut self, change: impl FnOnce(&mut [String], &mut Formats) -> Structure) {
        let before = self.rich.beside();
        let text = plain(self.content);
        let cursor = self.content.cursor();
        let mut lines = lines_of(self.content);
        let s = change(&mut lines, Arc::make_mut(&mut self.rich.formats));
        self.reset(&lines, cursor, &s);
        self.history
            .record(text, cursor, before, self.content, self.rich.beside());
    }

    /// A press on the bar or its key.
    pub fn format(&mut self, format: Format) {
        if self.rich.plain {
            return;
        }
        let before = state(self.content, self.rich);
        self.format_only(format);
        if let Some(said) = said(&before, &state(self.content, self.rich)) {
            self.rich.said = Some(said);
        }
    }

    fn format_only(&mut self, format: Format) {
        self.rich.palette = None;
        let (from, to) = span(self.content.cursor());
        let set: Box<dyn Fn(&mut Marks)> = match format {
            Format::Bullets => {
                return self.structure(|l, f| set_kind(l, f, from.line, to.line, Kind::Bullet(0)));
            }
            Format::Numbers => {
                return self
                    .structure(|l, f| set_kind(l, f, from.line, to.line, Kind::Numbered(0)));
            }
            Format::Quote => {
                return self.structure(|l, f| set_kind(l, f, from.line, to.line, Kind::Quote));
            }
            Format::Link => {
                let value = self.marks().link.unwrap_or_default();
                self.rich.link = Some(LinkField { value });
                return;
            }
            Format::Mark(mark) => {
                let on = !mark.of(&self.marks());
                Box::new(move |m| mark.set(m, on))
            }
            Format::Colour(colour) => Box::new(move |m| m.colour = colour),
        };
        if from == to {
            let mut marks = self.marks();
            set(&mut marks);
            self.rich.pending = Some(marks);
            return;
        }
        self.marked(from, to, |m| set(m));
    }

    /// Marks changed over `from..to`, one step of the history.
    fn marked(&mut self, from: Pos, to: Pos, set: impl Fn(&mut Marks)) {
        let before = self.rich.beside();
        let text = plain(self.content);
        let cursor = self.content.cursor();
        let ends: Vec<usize> = self.content.lines().map(|l| l.text.len()).collect();
        Arc::make_mut(&mut self.rich.formats).apply(from, to, &ends, |mut m| {
            set(&mut m);
            m
        });
        self.history
            .record(text, cursor, before, self.content, self.rich.beside());
    }

    /// The link's field kept: on a selection, the selection becomes the
    /// link's text, else the address does. `https`, `http` or `mailto`;
    /// `www.…` gets `https://`.
    pub fn link_kept(&mut self) -> bool {
        let Some(field) = self.rich.link.take() else {
            return false;
        };
        let typed = field.value.trim();
        let address = if typed.to_ascii_lowercase().starts_with("www.") {
            format!("https://{typed}")
        } else {
            typed.to_owned()
        };
        let lower = address.to_ascii_lowercase();
        if !["https://", "http://", "mailto:"]
            .iter()
            .any(|s| lower.starts_with(s) && lower.len() > s.len())
        {
            return false;
        }
        let (from, to) = span(self.content.cursor());
        if from != to {
            self.marked(from, to, |m| m.link = Some(address.clone()));
            self.rich.said = Some(Said::Link(true));
            return true;
        }
        // At the caret, the address as the link's text.
        let mut marks = self.marks();
        marks.link = Some(address.clone());
        self.rich.pending = Some(marks);
        self.edit(Action::Edit(Edit::Paste(Arc::new(address))));
        self.rich.pending = None;
        self.rich.said = Some(Said::Link(true));
        true
    }

    /// "Retirer le lien": the link under the caret, or the selection's.
    pub fn unlink(&mut self) -> bool {
        let (from, to) = span(self.content.cursor());
        let (from, to) = if from == to {
            let Some(r) = self.rich.formats.lines.get(from.line).and_then(|l| {
                l.runs.iter().find(|r| {
                    r.marks.link.is_some() && r.range.start <= from.col && from.col <= r.range.end
                })
            }) else {
                return false;
            };
            (
                Pos {
                    line: from.line,
                    col: r.range.start,
                },
                Pos {
                    line: from.line,
                    col: r.range.end,
                },
            )
        } else {
            (from, to)
        };
        self.marked(from, to, |m| m.link = None);
        self.rich.said = Some(Said::Link(false));
        true
    }

    /// "Texte brut" or "Mise en forme" for this mail: plain text drops the
    /// formats (lists keep their `- `, quotes their `> `, a link its
    /// address); Ctrl+Z restores them.
    pub fn set_plain(&mut self, plain_text: bool) -> bool {
        if self.rich.plain == plain_text {
            return false;
        }
        let before = self.rich.beside();
        let text = plain(self.content);
        let cursor = self.content.cursor();
        if plain_text {
            let next = rich::plain(&text, &self.rich.formats);
            if next != text {
                *self.content = Content::with_text(&next);
                self.content.move_to(cursor);
            }
            self.rich.formats = Arc::new(Formats::of_text(&next));
        } else {
            self.rich.formats = Arc::new(Formats::of_text(&text));
        }
        let mut f = (*self.rich.formats).clone();
        f.version = before.0.version;
        f.touched(0);
        self.rich.formats = Arc::new(f);
        self.rich.plain = plain_text;
        self.rich.said = Some(Said::Plain(plain_text));
        self.rich.pending = None;
        self.rich.link = None;
        self.rich.palette = None;
        self.history
            .record(text, cursor, before, self.content, self.rich.beside());
        true
    }

    /// Ctrl+Z: the text and its formats as they were.
    /// `range` of `line` replaced by `word` (a spelling suggestion): one
    /// step of Ctrl+Z, its formats those of the word it replaces.
    pub fn replace(&mut self, line: usize, range: std::ops::Range<usize>, word: &str) {
        let at = |column| Position { line, column };
        self.content.move_to(Cursor {
            position: at(range.start),
            selection: Some(at(range.end)),
        });
        // The marks of the word's last letter.
        self.rich.pending = Some(self.rich.formats.marks_at(Pos {
            line,
            col: range.end,
        }));
        self.edit(Action::Edit(Edit::Paste(Arc::new(word.to_owned()))));
        self.rich.pending = None;
    }

    pub fn undo(&mut self) -> bool {
        let beside = self.rich.beside();
        match self.history.undo_with(self.content, &beside) {
            Some(back) => {
                self.rich.restore(back);
                true
            }
            None => false,
        }
    }

    pub fn redo(&mut self) -> bool {
        let beside = self.rich.beside();
        match self.history.redo_with(self.content, &beside) {
            Some(back) => {
                self.rich.restore(back);
                true
            }
            None => false,
        }
    }
}

#[cfg(test)]
mod tests;
