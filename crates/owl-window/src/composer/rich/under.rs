//! The underline (richer-writing.md 4.2): iced 0.14's `Format` holds no
//! underline and `text_editor` gives no glyph positions, so a cosmic-text
//! layout of the same text, font, size, line height, width and wrapping,
//! kept beside the editor on iced's own font system, places each
//! underlined run and each link; a canvas laid over the editor draws their
//! lines in the run's colour. Ported from spike 13's `under.rs`, the space
//! where a line wraps left out.

use std::cell::RefCell;
use std::collections::HashMap;
use std::hash::{DefaultHasher, Hash, Hasher};
use std::ops::Range;

use crate::ui::grown::Content;
use cosmic_text::{AttrsList, BufferLine, LayoutLine, LineEnding, Shaping, Wrap};
use iced::widget::canvas;
use iced::{Color, Point, Rectangle, Renderer, Size, Theme, mouse};
use iced_graphics::text::{font_system, to_attributes};
use owl_compose::rich::{Formats, Kind, Line};

use super::hl::{font_of, ink};
use crate::fonts;

/// A line under some glyphs: from `x`, `w` wide, at the baseline `y`.
#[derive(Debug, Clone, PartialEq)]
pub struct Seg {
    pub x: f32,
    pub y: f32,
    pub w: f32,
    /// `None`: the text's colour.
    pub color: Option<Color>,
    /// A misspelt word's (gmail-misses.md 5.2): its line and its bytes
    /// there; drawn wavy, in the spell-check's red.
    pub word: Option<(usize, Range<usize>)>,
}

/// What the spell-check says of the text, for the underlines: each word
/// checked, right or not; the word at the caret while it is being typed is
/// left alone.
#[derive(Debug, Clone, Copy)]
pub struct Spelt<'a> {
    pub verdicts: &'a HashMap<String, bool>,
    /// Bumped when the words found misspelt change.
    pub version: u64,
    /// Some word is misspelt.
    pub any: bool,
    /// The text's edits, counted: plain text changes no format's version.
    pub edits: u64,
    /// The caret's line and column at the last keystroke, until idle.
    pub typing: Option<(usize, usize)>,
}

/// What the second layout keeps of a line: its glyphs only where there is
/// something to underline. Spike 13 kept every line's shaping, about 80 MB
/// on 2,000 lines; a line with nothing to underline only needs its count
/// of wrapped rows, to place the lines under it.
enum Kept {
    Rows {
        key: u64,
        rows: usize,
    },
    Laid {
        key: u64,
        text: String,
        rows: Vec<LayoutLine>,
        /// Its segments, each with its row and its baseline in the row
        /// (two terms, added as the rows' tops are), and what they were
        /// found from (its runs and misspelt words): a line unchanged is
        /// not looked through glyph by glyph again.
        segs: Vec<(usize, (f32, f32), Seg)>,
        made: Option<u64>,
    },
}

impl Kept {
    fn key(&self) -> u64 {
        match self {
            Kept::Rows { key, .. } | Kept::Laid { key, .. } => *key,
        }
    }
}

#[derive(Default)]
pub struct Under {
    lines: Vec<Kept>,
    /// Each line's misspelt words, by its text and the caret on it.
    wrong: Vec<(u64, Vec<Range<usize>>)>,
    /// The spell-check's version they were found with.
    wrong_at: Option<u64>,
    /// The width and size the lines were laid out at.
    at: (u32, u32),
    /// The formats' version, the width, the size, the line height, the
    /// count of lines and the spell-check's state last synced.
    synced: Option<Synced>,
    pub segs: Vec<Seg>,
    /// Bumped when the segments change: the canvas draws them again, its
    /// geometry kept otherwise.
    drawn: u64,
}

type Synced = (
    u64,
    u32,
    u32,
    u32,
    usize,
    Option<(u64, u64, Option<(usize, usize)>)>,
);

fn underlined(l: &Line) -> bool {
    l.runs
        .iter()
        .any(|r| r.marks.underline || r.marks.link.is_some())
}

fn hash_of(text: &str) -> u64 {
    let mut h = DefaultHasher::new();
    text.hash(&mut h);
    h.finish()
}

/// What a line's layout depends on: its text, its fonts, and whether it is
/// kept whole.
fn key_of(text: u64, line: Option<&Line>, laid: bool) -> u64 {
    let mut h = DefaultHasher::new();
    text.hash(&mut h);
    if let Some(l) = line {
        for r in &l.runs {
            if let Some(font) = font_of(&r.marks) {
                r.range.hash(&mut h);
                font.hash(&mut h);
            }
        }
    }
    laid.hash(&mut h);
    h.finish()
}

/// The misspelt words of line `i`: none in a quote or a link, nor the
/// word being typed.
fn wrong_of(i: usize, text: &str, line: Option<&Line>, spelt: &Spelt<'_>) -> Vec<Range<usize>> {
    if line.is_some_and(|l| l.kind == Kind::Quote) {
        return Vec::new();
    }
    let typing = spelt.typing.filter(|(l, _)| *l == i).map(|(_, c)| c);
    owl_spell::words(text)
        .into_iter()
        .filter(|r| {
            text.get(r.clone())
                .is_some_and(|w| spelt.verdicts.get(w) == Some(&false))
        })
        .filter(|r| typing.is_none_or(|c| c < r.start || c > r.end))
        .filter(|r| {
            !line.is_some_and(|l| {
                l.runs.iter().any(|run| {
                    run.marks.link.is_some() && run.range.start < r.end && r.start < run.range.end
                })
            })
        })
        .collect()
}

impl Under {
    /// The second layout brought in line with the editor. Only lines whose
    /// text or fonts changed are laid out again; only those whose text
    /// changed, or all when the spell-check's verdicts did, are looked
    /// through for misspelt words.
    pub fn sync(
        &mut self,
        content: &Content,
        f: &Formats,
        spelt: Option<&Spelt<'_>>,
        width: f32,
        size: f32,
        line_height: f32,
    ) {
        let n = content.line_count();
        let spelt = spelt.filter(|s| s.any);
        let synced = (
            f.version,
            width.to_bits(),
            size.to_bits(),
            line_height.to_bits(),
            n,
            spelt.map(|s| (s.version, s.edits, s.typing)),
        );
        if self.synced == Some(synced) {
            return;
        }
        self.synced = Some(synced);
        let before = std::mem::take(&mut self.segs);
        self.lay(content, f, spelt, width, size, line_height);
        // What is drawn: a word's bytes may move (typed before it on its
        // line) and its line stay as it was.
        let drawn = |a: &Seg, b: &Seg| {
            (a.x, a.y, a.w, a.color, a.word.is_some()) == (b.x, b.y, b.w, b.color, b.word.is_some())
        };
        if self.segs.len() != before.len()
            || !self.segs.iter().zip(&before).all(|(a, b)| drawn(a, b))
        {
            self.drawn += 1;
        }
    }

    fn lay(
        &mut self,
        content: &Content,
        f: &Formats,
        spelt: Option<&Spelt<'_>>,
        width: f32,
        size: f32,
        line_height: f32,
    ) {
        let n = content.line_count();
        if !f.lines.iter().any(underlined) && spelt.is_none() {
            // Nothing to underline: no layout kept at all.
            self.lines = Vec::new();
            self.wrong = Vec::new();
            return;
        }
        if self.at != (width.to_bits(), size.to_bits()) {
            self.at = (width.to_bits(), size.to_bits());
            self.lines.clear();
        }
        let texts: Vec<String> = content.lines().map(|l| l.text.into_owned()).collect();
        let hashes: Vec<u64> = texts.iter().map(|t| hash_of(t)).collect();
        self.find_wrong(&texts, &hashes, f, spelt);
        let Ok(mut guard) = font_system().write() else {
            return;
        };
        let fs = guard.raw();
        let default = to_attributes(fonts::LITERATA);
        let laid = |i: usize| {
            f.lines.get(i).is_some_and(underlined)
                || self.wrong.get(i).is_some_and(|(_, w)| !w.is_empty())
        };
        let keys: Vec<u64> = hashes
            .iter()
            .enumerate()
            .map(|(i, t)| key_of(*t, f.lines.get(i), laid(i)))
            .collect();
        let lays: Vec<bool> = (0..n).map(laid).collect();
        // Keep the common head and tail, lay out the middle again.
        let old = &mut self.lines;
        let head = old
            .iter()
            .zip(&keys)
            .take_while(|(k, key)| k.key() == **key)
            .count();
        let tail = old
            .iter()
            .rev()
            .zip(keys.iter().rev())
            .take(old.len().min(n) - head)
            .take_while(|(k, key)| k.key() == **key)
            .count();
        let fresh: Vec<Kept> = (head..n - tail)
            .map(|i| {
                let mut attrs = AttrsList::new(&default);
                let fl = f.lines.get(i);
                for r in fl.into_iter().flat_map(|l| &l.runs) {
                    if let Some(font) = font_of(&r.marks) {
                        attrs.add_span(r.range.clone(), &to_attributes(font));
                    }
                }
                let mut line = BufferLine::new(
                    texts[i].clone(),
                    LineEnding::default(),
                    attrs,
                    Shaping::Advanced,
                );
                let rows = line.layout(fs, size, Some(width.max(1.0)), Wrap::Word, None, 8);
                if lays[i] {
                    Kept::Laid {
                        key: keys[i],
                        text: texts[i].clone(),
                        rows: rows.to_vec(),
                        segs: Vec::new(),
                        made: None,
                    }
                } else {
                    Kept::Rows {
                        key: keys[i],
                        rows: rows.len(),
                    }
                }
            })
            .collect();
        let end = old.len() - tail;
        old.splice(head..end, fresh);
        drop(guard);

        let mut top = 0.0;
        for (i, kept) in self.lines.iter_mut().enumerate() {
            let (text, rows, segs, made) = match kept {
                Kept::Rows { rows, .. } => {
                    top += *rows as f32 * line_height;
                    continue;
                }
                Kept::Laid {
                    text,
                    rows,
                    segs,
                    made,
                    ..
                } => (text, rows, segs, made),
            };
            // A line laid for its misspelt words alone has no run to
            // look for under each glyph.
            let fl = f.lines.get(i).filter(|l| underlined(l));
            let wrong: &[Range<usize>] = self.wrong.get(i).map_or(&[], |(_, w)| w);
            let from = {
                let mut h = DefaultHasher::new();
                for r in fl.into_iter().flat_map(|l| &l.runs) {
                    (&r.range, r.marks.underline, &r.marks.link, r.marks.colour).hash(&mut h);
                }
                wrong.hash(&mut h);
                line_height.to_bits().hash(&mut h);
                h.finish()
            };
            if *made != Some(from) {
                *segs = line_segs(text, rows, fl, wrong, line_height);
                *made = Some(from);
            }
            let tops: Vec<f32> = rows
                .iter()
                .map(|r| {
                    let at = top;
                    top += r.line_height_opt.unwrap_or(line_height);
                    at
                })
                .collect();
            self.segs
                .extend(segs.iter().map(|(k, (half, ascent), s)| Seg {
                    y: tops.get(*k).copied().unwrap_or(top) + half + ascent,
                    word: s.word.as_ref().map(|(_, r)| (i, r.clone())),
                    ..s.clone()
                }));
        }
    }

    /// Each line's misspelt words, looked for again where its text, the
    /// caret on it, or the verdicts changed.
    fn find_wrong(
        &mut self,
        texts: &[String],
        hashes: &[u64],
        f: &Formats,
        spelt: Option<&Spelt<'_>>,
    ) {
        let Some(spelt) = spelt else {
            self.wrong = Vec::new();
            self.wrong_at = None;
            return;
        };
        if self.wrong_at != Some(spelt.version) {
            self.wrong.clear();
            self.wrong_at = Some(spelt.version);
        }
        let keys: Vec<u64> = hashes
            .iter()
            .enumerate()
            .map(|(i, t)| {
                let mut h = DefaultHasher::new();
                t.hash(&mut h);
                spelt.typing.filter(|(l, _)| *l == i).hash(&mut h);
                f.lines.get(i).map(|l| l.kind == Kind::Quote).hash(&mut h);
                h.finish()
            })
            .collect();
        let n = keys.len();
        let old = &mut self.wrong;
        let head = old
            .iter()
            .zip(&keys)
            .take_while(|((k, _), key)| k == *key)
            .count();
        let tail = old
            .iter()
            .rev()
            .zip(keys.iter().rev())
            .take(old.len().min(n) - head)
            .take_while(|((k, _), key)| k == *key)
            .count();
        let fresh: Vec<(u64, Vec<Range<usize>>)> = (head..n - tail)
            .map(|i| (keys[i], wrong_of(i, &texts[i], f.lines.get(i), spelt)))
            .collect();
        let end = old.len() - tail;
        old.splice(head..end, fresh);
    }

    /// The misspelt word under `p` (the editor's coordinates, its padding
    /// taken off): its line and bytes, and the box of its first part.
    pub fn word_at(&self, p: Point, line_height: f32) -> Option<(usize, Range<usize>, Rectangle)> {
        self.segs.iter().find_map(|s| {
            let (line, range) = s.word.clone()?;
            let rect = word_box(s, line_height);
            rect.contains(p).then_some((line, range, rect))
        })
    }

    /// The misspelt word around column `col` of `line`, as the caret
    /// stands: its bytes and the box of its first part.
    pub fn word_around(
        &self,
        line: usize,
        col: usize,
        line_height: f32,
    ) -> Option<(Range<usize>, Rectangle)> {
        self.segs.iter().find_map(|s| {
            let (l, range) = s.word.clone()?;
            (l == line && range.start <= col && col <= range.end)
                .then(|| (range, word_box(s, line_height)))
        })
    }
}

/// A laid line's segments, each with its row and its baseline there: its
/// underlined runs' and links', its misspelt words'.
fn line_segs(
    text: &str,
    rows: &[LayoutLine],
    fl: Option<&Line>,
    wrong: &[Range<usize>],
    line_height: f32,
) -> Vec<(usize, (f32, f32), Seg)> {
    let mut out = Vec::new();
    for (k, row) in rows.iter().enumerate() {
        // Where cosmic-text puts a row's baseline.
        let height = row.line_height_opt.unwrap_or(line_height);
        let at = (
            (height - (row.max_ascent + row.max_descent)) / 2.0,
            row.max_ascent,
        );
        let y = 0.0;
        let put = |s: Option<Seg>, out: &mut Vec<(usize, (f32, f32), Seg)>| {
            out.extend(s.map(|s| (k, at, s)));
        };
        // The space where a line wraps is not underlined.
        let inked = row
            .glyphs
            .iter()
            .rposition(|g| {
                !text
                    .get(g.start..g.end)
                    .is_some_and(|t| t.trim().is_empty())
            })
            .map_or(0, |i| i + 1);
        let glyphs = row.glyphs.get(..inked).unwrap_or_default();
        if let Some(fl) = fl {
            let mut cur: Option<Seg> = None;
            for g in glyphs {
                let hit = fl.runs.iter().find(|r| {
                    (r.marks.underline || r.marks.link.is_some())
                        && g.start >= r.range.start
                        && g.end <= r.range.end
                });
                match hit {
                    Some(r) => {
                        let color = ink(&r.marks);
                        match &mut cur {
                            Some(s) if s.color == color && (g.x - (s.x + s.w)).abs() < 0.5 => {
                                s.w = g.x + g.w - s.x;
                            }
                            _ => {
                                put(cur.take(), &mut out);
                                cur = Some(Seg {
                                    x: g.x,
                                    y,
                                    w: g.w,
                                    color,
                                    word: None,
                                });
                            }
                        }
                    }
                    None => put(cur.take(), &mut out),
                }
            }
            put(cur.take(), &mut out);
        }
        // A misspelt word's glyphs on this row: one wavy line, from its
        // first to its last (a word wraps only where cosmic-text must
        // break it, its parts then on two rows).
        for r in wrong {
            let mut on = glyphs
                .iter()
                .filter(|g| g.start >= r.start && g.end <= r.end);
            if let Some(first) = on.next() {
                let (from, to) = on.fold((first.x, first.x + first.w), |(a, b), g| {
                    (a.min(g.x), b.max(g.x + g.w))
                });
                put(
                    Some(Seg {
                        x: from,
                        y,
                        w: to - from,
                        color: None,
                        word: Some((0, r.clone())),
                    }),
                    &mut out,
                );
            }
        }
    }
    out
}

/// A misspelt word's box, from its underline: its row's height above the
/// baseline, a little below.
fn word_box(s: &Seg, line_height: f32) -> Rectangle {
    Rectangle {
        x: s.x,
        y: s.y - line_height * 0.72,
        width: s.w,
        height: line_height,
    }
}

/// The canvas over the editor: always in the tree, so that the editor
/// keeps its state when the formats come and go. A right click on a
/// misspelt word asks for its suggestions.
pub struct Overlay<'a, Message> {
    pub under: &'a RefCell<Under>,
    pub content: &'a Content,
    pub formats: &'a Formats,
    pub plain: bool,
    pub spelt: Option<Spelt<'a>>,
    pub text: Color,
    /// The spell-check's red.
    pub wavy: Color,
    /// The editor's padding: left and top.
    pub pad: (f32, f32),
    pub size: f32,
    pub line_height: f32,
    /// A right click, where it fell (the padding taken off).
    pub on_right: Option<Box<dyn Fn(Point) -> Message + 'a>>,
}

/// The canvas's own: its geometry, and the segments' version it holds.
#[derive(Default)]
pub struct Drawn {
    cache: canvas::Cache,
    of: std::cell::Cell<Option<u64>>,
}

impl<Message> canvas::Program<Message> for Overlay<'_, Message> {
    type State = Drawn;

    fn update(
        &self,
        _: &mut Drawn,
        event: &iced::Event,
        bounds: Rectangle,
        cursor: mouse::Cursor,
    ) -> Option<canvas::Action<Message>> {
        let iced::Event::Mouse(mouse::Event::ButtonPressed(mouse::Button::Right)) = event else {
            return None;
        };
        let at = cursor.position_in(bounds)?;
        let on_right = self.on_right.as_ref()?;
        let p = Point::new(at.x - self.pad.0, at.y - self.pad.1);
        Some(canvas::Action::publish(on_right(p)).and_capture())
    }

    fn draw(
        &self,
        drawn: &Drawn,
        renderer: &Renderer,
        _: &Theme,
        bounds: Rectangle,
        _: mouse::Cursor,
    ) -> Vec<canvas::Geometry> {
        let Ok(mut u) = self.under.try_borrow_mut() else {
            return Vec::new();
        };
        // Plain text: no format, but the spelling still.
        let none = Formats::default();
        let formats = if self.plain { &none } else { self.formats };
        u.sync(
            self.content,
            formats,
            self.spelt.as_ref(),
            bounds.width - 2.0 * self.pad.0,
            self.size,
            self.line_height,
        );
        if u.segs.is_empty() {
            return Vec::new();
        }
        // The same segments: the geometry kept (wgpu tessellates it once).
        if drawn.of.get() != Some(u.drawn) {
            drawn.cache.clear();
            drawn.of.set(Some(u.drawn));
        }
        let geometry = drawn.cache.draw(renderer, bounds.size(), |frame| {
            self.paint(&u.segs, frame);
        });
        vec![geometry]
    }
}

impl<Message> Overlay<'_, Message> {
    /// Each segment its own primitive, so that a renderer leaves out
    /// those off screen.
    fn paint(&self, segs: &[Seg], frame: &mut canvas::Frame) {
        let thick = (self.size / 14.0).round().max(1.0);
        let below = (self.size * 0.1).round().max(1.0);
        for g in segs.iter().filter(|g| g.word.is_none()) {
            frame.fill_rectangle(
                Point::new(
                    (self.pad.0 + g.x).round(),
                    (self.pad.1 + g.y).round() + below,
                ),
                Size::new(g.w.round(), thick),
                g.color.unwrap_or(self.text),
            );
        }
        // The misspelt words' wavy lines, over a text's own underline (the
        // mockup's `.sp15`: 1.6 px, 4 px under the text).
        let amp = (self.size * 0.09).max(1.2);
        let half = amp * 1.7;
        let stroke = canvas::Stroke::default()
            .with_color(self.wavy)
            .with_width(1.6)
            .with_line_join(canvas::LineJoin::Round);
        for g in segs.iter().filter(|g| g.word.is_some()) {
            let wavy = canvas::Path::new(|b| {
                let y = (self.pad.1 + g.y).round() + below + amp;
                let (x0, x1) = (self.pad.0 + g.x, self.pad.0 + g.x + g.w);
                b.move_to(Point::new(x0, y + amp));
                let (mut x, mut up) = (x0, true);
                while x < x1 {
                    x = (x + half).min(x1);
                    b.line_to(Point::new(x, if up { y - amp } else { y + amp }));
                    up = !up;
                }
            });
            frame.stroke(&wavy, stroke);
        }
    }
}

#[cfg(test)]
mod tests {
    use cosmic_text::{Buffer, Metrics};
    use iced::widget::text_editor::{Action, Edit, Motion};
    use owl_compose::rich::{Colour, Marks, Pos};

    use super::*;

    const LINE_HEIGHT: f32 = 26.4;

    /// The underlines from one layout of the whole text, as the editor
    /// lays it out (spike 13's way: every line's shaping kept).
    fn whole(text: &str, f: &Formats, width: f32) -> Vec<(f32, f32, f32)> {
        let mut guard = font_system().write().unwrap();
        let fs = guard.raw();
        let mut buf = Buffer::new(fs, Metrics::new(16.0, LINE_HEIGHT));
        buf.set_size(fs, Some(width), None);
        buf.set_wrap(fs, Wrap::Word);
        let default = to_attributes(fonts::LITERATA);
        buf.lines = text
            .split('\n')
            .enumerate()
            .map(|(i, t)| {
                let mut attrs = AttrsList::new(&default);
                for r in &f.lines[i].runs {
                    if let Some(font) = font_of(&r.marks) {
                        attrs.add_span(r.range.clone(), &to_attributes(font));
                    }
                }
                BufferLine::new(t, LineEnding::default(), attrs, Shaping::Advanced)
            })
            .collect();
        buf.shape_until_scroll(fs, false);
        let mut out = Vec::new();
        for run in buf.layout_runs() {
            for r in f.lines[run.line_i]
                .runs
                .iter()
                .filter(|r| r.marks.underline)
            {
                let glyphs: Vec<_> = run
                    .glyphs
                    .iter()
                    .filter(|g| g.start >= r.range.start && g.end <= r.range.end)
                    .filter(|g| !run.text[g.start..g.end].trim().is_empty())
                    .collect();
                if let (Some(a), Some(b)) = (glyphs.first(), glyphs.last()) {
                    out.push((a.x, run.line_y, b.x + b.w));
                }
            }
        }
        out
    }

    fn ours(under: &mut Under, content: &Content, f: &Formats, width: f32) -> Vec<(f32, f32, f32)> {
        under.sync(content, f, None, width, 16.0, LINE_HEIGHT);
        under.segs.iter().map(|s| (s.x, s.y, s.x + s.w)).collect()
    }

    /// The same lines, to a thousandth of a pixel: a sum of rows and a
    /// row's height added up round apart.
    fn same(a: &[(f32, f32, f32)], b: &[(f32, f32, f32)]) {
        let close = |(x, y, z): &(f32, f32, f32), (u, v, w): &(f32, f32, f32)| {
            (x - u).abs() < 1e-3 && (y - v).abs() < 1e-3 && (z - w).abs() < 1e-3
        };
        assert!(
            a.len() == b.len() && a.iter().zip(b).all(|(p, q)| close(p, q)),
            "{a:?}\n{b:?}"
        );
    }

    #[test]
    fn rows_counted_place_the_underlines_as_one_layout_does() {
        let mut lines: Vec<String> = (0..40)
            .map(|i| match i % 4 {
                0 => format!(
                    "Ligne {i} où l'équipe déplace la réunion de jeudi à vendredi \
                     matin, café 🎉 compris, et ça déborde"
                ),
                1 => String::new(),
                _ => format!(
                    "Ligne {i} : une ligne sans rien de souligné, assez longue pour \
                     passer à la ligne suivante elle aussi"
                ),
            })
            .collect();
        let mut f = Formats::plain(lines.len());
        let ends: Vec<usize> = lines.iter().map(String::len).collect();
        let at = |line, col| Pos { line, col };
        for i in (0..40).step_by(4) {
            // Underlined across a wrap, an emoji inside; the bold of a
            // line below changes its wrapping.
            let a = lines[i].find("déplace").unwrap();
            let b = lines[i].find(" compris").unwrap();
            f.apply(at(i, a), at(i, b), &ends, |m| Marks {
                underline: true,
                colour: Some(Colour::Blue),
                ..m
            });
            f.apply(at(i + 2, 0), at(i + 2, ends[i + 2]), &ends, |m| Marks {
                bold: true,
                ..m
            });
        }
        let text = lines.join("\n");
        let mut content = Content::with_text(&text);
        let mut under = Under::default();
        for width in [520.0, 333.0] {
            let seen = ours(&mut under, &content, &f, width);
            assert!(seen.len() > 10, "{seen:?}");
            same(&seen, &whole(&text, &f, width));
        }
        let laid = |u: &Under| {
            u.lines
                .iter()
                .filter(|k| matches!(k, Kept::Laid { .. }))
                .count()
        };
        assert_eq!(laid(&under), 10);

        // A line typed in the middle: the lines around it kept, the
        // underlines under it moved down.
        content.perform(Action::Move(Motion::DocumentStart));
        for _ in 0..13 {
            content.perform(Action::Move(Motion::Down));
        }
        content.perform(Action::Edit(Edit::Insert('x')));
        content.perform(Action::Edit(Edit::Enter));
        lines.insert(13, "x".to_owned());
        let mut moved = f.clone();
        moved.lines.insert(13, f.lines[13].clone());
        moved.version += 1;
        let text = lines.join("\n");
        assert_eq!(content.text().trim_end_matches('\n'), text);
        same(
            &ours(&mut under, &content, &moved, 333.0),
            &whole(&text, &moved, 333.0),
        );
        assert_eq!(laid(&under), 10);
    }

    /// The glyphs' span of `word` in one layout of the whole text: its
    /// left, its row's baseline, its right, per row it is on.
    fn spans(text: &str, word: &str, width: f32) -> Vec<(f32, f32, f32)> {
        let mut guard = font_system().write().unwrap();
        let fs = guard.raw();
        let mut buf = Buffer::new(fs, Metrics::new(16.0, LINE_HEIGHT));
        buf.set_size(fs, Some(width), None);
        buf.set_wrap(fs, Wrap::Word);
        let default = to_attributes(fonts::LITERATA);
        buf.lines = text
            .split('\n')
            .map(|t| {
                BufferLine::new(
                    t,
                    LineEnding::default(),
                    AttrsList::new(&default),
                    Shaping::Advanced,
                )
            })
            .collect();
        buf.shape_until_scroll(fs, false);
        let mut out = Vec::new();
        for run in buf.layout_runs() {
            let at = run.text.match_indices(word).map(|(p, _)| p..p + word.len());
            for r in at {
                let g: Vec<_> = run
                    .glyphs
                    .iter()
                    .filter(|g| g.start >= r.start && g.end <= r.end)
                    .collect();
                if let (Some(a), Some(b)) = (g.first(), g.last()) {
                    out.push((a.x, run.line_y, b.x + b.w));
                }
            }
        }
        out
    }

    #[test]
    fn a_misspelt_word_is_marked_under_its_glyphs_across_a_wrap_and_after_an_edit() {
        let text = "Une première ligne qui reste courte\n\
                    Oui aux deux : le délai de huit semaines tient, et l'accompte \
                    de trente pour cent peut partir à la signature, recieve compris";
        let verdicts: HashMap<String, bool> = [
            ("accompte".to_owned(), false),
            ("recieve".to_owned(), false),
        ]
        .into();
        let spelt = Spelt {
            verdicts: &verdicts,
            version: 1,
            any: true,
            edits: 0,
            typing: None,
        };
        let f = Formats::plain(2);
        let mut content = Content::with_text(text);
        let mut under = Under::default();
        let width = 300.0;
        let words = |u: &Under| -> Vec<(f32, f32, f32)> {
            u.segs
                .iter()
                .filter(|s| s.word.is_some())
                .map(|s| (s.x, s.y, s.x + s.w))
                .collect()
        };
        under.sync(&content, &f, Some(&spelt), width, 16.0, LINE_HEIGHT);
        let seen = words(&under);
        let mut want = spans(text, "accompte", width);
        want.extend(spans(text, "recieve", width));
        assert_eq!(seen.len(), 2, "{seen:?}");
        // The same glyphs, on rows of the wrapped line below its first.
        same(&seen, &want);
        assert!(seen[0].1 > LINE_HEIGHT * 2.0, "wrapped below: {seen:?}");

        // Words typed before them: the marks move with their glyphs.
        content.perform(Action::Move(Motion::DocumentStart));
        content.perform(Action::Move(Motion::Down));
        for c in "Bon, ".chars() {
            content.perform(Action::Edit(Edit::Insert(c)));
        }
        let text = content.text();
        let text = text.trim_end_matches('\n');
        let spelt = Spelt { edits: 1, ..spelt };
        under.sync(&content, &f, Some(&spelt), width, 16.0, LINE_HEIGHT);
        let seen = words(&under);
        let mut want = spans(text, "accompte", width);
        want.extend(spans(text, "recieve", width));
        assert_eq!(seen.len(), 2);
        same(&seen, &want);

        // The word being typed is left alone until idle.
        let at = text.split('\n').nth(1).unwrap().find("recieve").unwrap() + 3;
        let typing = Spelt {
            typing: Some((1, at)),
            edits: 2,
            ..spelt
        };
        under.sync(&content, &f, Some(&typing), width, 16.0, LINE_HEIGHT);
        assert_eq!(words(&under).len(), 1);
    }
}
