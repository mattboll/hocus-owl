//! The underline (richer-writing.md 4.2): iced 0.14's `Format` holds no
//! underline and `text_editor` gives no glyph positions, so a cosmic-text
//! layout of the same text, font, size, line height, width and wrapping,
//! kept beside the editor on iced's own font system, places each
//! underlined run and each link; a canvas laid over the editor draws their
//! lines in the run's colour. Ported from spike 13's `under.rs`, the space
//! where a line wraps left out.

use std::cell::RefCell;

use cosmic_text::{AttrsList, Buffer, BufferLine, LineEnding, Metrics, Shaping, Wrap};
use iced::widget::canvas;
use iced::widget::text_editor::Content;
use iced::{Color, Point, Rectangle, Renderer, Size, Theme, mouse};
use iced_graphics::text::{font_system, to_attributes};
use owl_compose::rich::Formats;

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

#[derive(Default)]
pub struct Under {
    buf: Option<Buffer>,
    key: (u64, u32, usize),
    pub segs: Vec<Seg>,
}

impl Under {
    /// The second layout brought in line with the editor. Only lines whose
    /// text or attributes changed are shaped again.
    pub fn sync(
        &mut self,
        content: &Content,
        f: &Formats,
        width: f32,
        size: f32,
        line_height: f32,
    ) {
        let n = content.line_count();
        let key = (f.version, width.to_bits(), n);
        if self.buf.is_some() && self.key == key {
            return;
        }
        self.key = key;
        self.segs.clear();
        if !f.lines.iter().any(|l| {
            l.runs
                .iter()
                .any(|r| r.marks.underline || r.marks.link.is_some())
        }) {
            // Nothing to underline: no layout kept at all.
            self.buf = None;
            return;
        }
        let Ok(mut guard) = font_system().write() else {
            return;
        };
        let fs = guard.raw();
        let metrics = Metrics::new(size, line_height);
        let buf = self.buf.get_or_insert_with(|| Buffer::new(fs, metrics));
        buf.set_metrics_and_size(fs, metrics, Some(width.max(1.0)), None);
        buf.set_wrap(fs, Wrap::Word);
        let default = to_attributes(fonts::LITERATA);
        let texts: Vec<String> = content.lines().map(|l| l.text.into_owned()).collect();
        let old = &mut buf.lines;
        if old.len() != n {
            // Keep the common head and tail, replace the middle.
            let head = old
                .iter()
                .zip(&texts)
                .take_while(|(a, b)| a.text() == b.as_str())
                .count();
            let tail = old
                .iter()
                .rev()
                .zip(texts.iter().rev())
                .take(old.len().min(n) - head)
                .take_while(|(a, b)| a.text() == b.as_str())
                .count();
            let fresh: Vec<BufferLine> = (head..n - tail)
                .map(|i| {
                    BufferLine::new(
                        texts[i].clone(),
                        LineEnding::default(),
                        AttrsList::new(&default),
                        Shaping::Advanced,
                    )
                })
                .collect();
            let end = old.len() - tail;
            old.splice(head..end, fresh);
        }
        for (i, line) in old.iter_mut().enumerate() {
            let mut attrs = AttrsList::new(&default);
            if let Some(fl) = f.lines.get(i) {
                for r in &fl.runs {
                    if let Some(font) = font_of(&r.marks) {
                        attrs.add_span(r.range.clone(), &to_attributes(font));
                    }
                }
            }
            if line.text() != texts[i] {
                *line = BufferLine::new(
                    texts[i].clone(),
                    LineEnding::default(),
                    attrs,
                    Shaping::Advanced,
                );
            } else {
                line.set_attrs_list(attrs);
            }
        }
        buf.shape_until_scroll(fs, false);

        for run in buf.layout_runs() {
            let Some(fl) = f.lines.get(run.line_i) else {
                continue;
            };
            if !fl
                .runs
                .iter()
                .any(|r| r.marks.underline || r.marks.link.is_some())
            {
                continue;
            }
            // The space where a line wraps is not underlined.
            let inked = run
                .glyphs
                .iter()
                .rposition(|g| {
                    !run.text
                        .get(g.start..g.end)
                        .is_some_and(|t| t.trim().is_empty())
                })
                .map_or(0, |i| i + 1);
            let mut cur: Option<Seg> = None;
            for g in &run.glyphs[..inked] {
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
                                    y: run.line_y,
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
