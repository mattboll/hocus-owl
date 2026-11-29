//! The underline (richer-writing.md 4.2): iced 0.14's `Format` holds no
//! underline and `text_editor` gives no glyph positions, so a cosmic-text
//! layout of the same text, font, size, line height, width and wrapping,
//! kept beside the editor on iced's own font system, places each
//! underlined run and each link; a canvas laid over the editor draws their
//! lines in the run's colour. Ported from spike 13's `under.rs`, the space
//! where a line wraps left out.

use std::cell::RefCell;
use std::hash::{DefaultHasher, Hash, Hasher};

use cosmic_text::{AttrsList, BufferLine, LayoutLine, LineEnding, Shaping, Wrap};
use iced::widget::canvas;
use iced::widget::text_editor::Content;
use iced::{Color, Point, Rectangle, Renderer, Size, Theme, mouse};
use iced_graphics::text::{font_system, to_attributes};
use owl_compose::rich::{Formats, Line};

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
    /// The width and size the lines were laid out at.
    at: (u32, u32),
    /// The formats' version, the width, the size, the line height and the
    /// count of lines last synced.
    synced: Option<(u64, u32, u32, u32, usize)>,
    pub segs: Vec<Seg>,
}

fn underlined(l: &Line) -> bool {
    l.runs
        .iter()
        .any(|r| r.marks.underline || r.marks.link.is_some())
}

/// What a line's layout depends on: its text, its fonts, and whether it is
/// kept whole.
fn key_of(text: &str, line: Option<&Line>) -> u64 {
    let mut h = DefaultHasher::new();
    text.hash(&mut h);
    if let Some(l) = line {
        for r in &l.runs {
            if let Some(font) = font_of(&r.marks) {
                r.range.hash(&mut h);
                font.hash(&mut h);
            }
        }
        underlined(l).hash(&mut h);
    }
    h.finish()
}

impl Under {
    /// The second layout brought in line with the editor. Only lines whose
    /// text or fonts changed are laid out again.
    pub fn sync(
        &mut self,
        content: &Content,
        f: &Formats,
        width: f32,
        size: f32,
        line_height: f32,
    ) {
        let n = content.line_count();
        let synced = (
            f.version,
            width.to_bits(),
            size.to_bits(),
            line_height.to_bits(),
            n,
        );
        if self.synced == Some(synced) {
            return;
        }
        self.synced = Some(synced);
        self.segs.clear();
        if !f.lines.iter().any(underlined) {
            // Nothing to underline: no layout kept at all.
            self.lines = Vec::new();
            return;
        }
        if self.at != (width.to_bits(), size.to_bits()) {
            self.at = (width.to_bits(), size.to_bits());
            self.lines.clear();
        }
        let Ok(mut guard) = font_system().write() else {
            return;
        };
        let fs = guard.raw();
        let default = to_attributes(fonts::LITERATA);
        let texts: Vec<String> = content.lines().map(|l| l.text.into_owned()).collect();
        let keys: Vec<u64> = texts
            .iter()
            .enumerate()
            .map(|(i, t)| key_of(t, f.lines.get(i)))
            .collect();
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
                if fl.is_some_and(underlined) {
                    Kept::Laid {
                        key: keys[i],
                        text: texts[i].clone(),
                        rows: rows.to_vec(),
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
        for (i, kept) in self.lines.iter().enumerate() {
            let (text, rows) = match kept {
                Kept::Rows { rows, .. } => {
                    top += *rows as f32 * line_height;
                    continue;
                }
                Kept::Laid { text, rows, .. } => (text, rows),
            };
            let Some(fl) = f.lines.get(i) else {
                top += rows.len() as f32 * line_height;
                continue;
            };
            for row in rows {
                // Where cosmic-text puts a row's baseline.
                let height = row.line_height_opt.unwrap_or(line_height);
                let y = top + (height - (row.max_ascent + row.max_descent)) / 2.0 + row.max_ascent;
                top += height;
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
                let mut cur: Option<Seg> = None;
                for g in &row.glyphs[..inked] {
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
                                    self.segs.extend(cur.take());
                                    cur = Some(Seg {
                                        x: g.x,
                                        y,
                                        w: g.w,
                                        color,
                                    });
                                }
                            }
                        }
                        None => self.segs.extend(cur.take()),
                    }
                }
                self.segs.extend(cur.take());
            }
        }
    }
}

/// The canvas over the editor: always in the tree, so that the editor
/// keeps its state when the formats come and go.
pub struct Overlay<'a> {
    pub under: &'a RefCell<Under>,
    pub content: &'a Content,
    pub formats: &'a Formats,
    pub plain: bool,
    pub text: Color,
    /// The editor's padding: left and top.
    pub pad: (f32, f32),
    pub size: f32,
    pub line_height: f32,
}

impl<Message> canvas::Program<Message> for Overlay<'_> {
    type State = ();

    fn draw(
        &self,
        _: &(),
        renderer: &Renderer,
        _: &Theme,
        bounds: Rectangle,
        _: mouse::Cursor,
    ) -> Vec<canvas::Geometry> {
        if self.plain {
            return Vec::new();
        }
        let Ok(mut u) = self.under.try_borrow_mut() else {
            return Vec::new();
        };
        u.sync(
            self.content,
            self.formats,
            bounds.width - 2.0 * self.pad.0,
            self.size,
            self.line_height,
        );
        if u.segs.is_empty() {
            return Vec::new();
        }
        let mut frame = canvas::Frame::new(renderer, bounds.size());
        let thick = (self.size / 14.0).round().max(1.0);
        let below = (self.size * 0.1).round().max(1.0);
        for g in &u.segs {
            frame.fill_rectangle(
                Point::new(
                    (self.pad.0 + g.x).round(),
                    (self.pad.1 + g.y).round() + below,
                ),
                Size::new(g.w.round(), thick),
                g.color.unwrap_or(self.text),
            );
        }
        vec![frame.into_geometry()]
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
        under.sync(content, f, width, 16.0, LINE_HEIGHT);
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
}
