//! The underline: `text_editor` gives no glyph positions, so a cosmic-text
//! layout of the same text, font, size, line height, width and wrapping,
//! kept beside it, places each underlined run and each link; a canvas laid
//! over the editor draws their lines (richer-writing.md 4.2).
use std::time::{Duration, Instant};

use cosmic_text::{AttrsList, Buffer, BufferLine, LineEnding, Metrics, Shaping, Wrap};
use iced::widget::text_editor::Content;
use iced::{Color, Font};
use iced_graphics::text::{font_system, to_attributes};

use crate::hl::{LINK, PALETTE, font_of};
use crate::model::Formats;

pub struct Seg {
    pub x: f32,
    /// The baseline.
    pub y: f32,
    pub w: f32,
    /// `None`: the text's colour.
    pub color: Option<Color>,
}

#[derive(Default)]
pub struct Under {
    buf: Option<Buffer>,
    key: (u64, u32, u32, usize),
    pub segs: Vec<Seg>,
    pub times: Vec<Duration>,
}

impl Under {
    /// Brings the second layout in line with the editor; true when the
    /// segments changed. Only lines whose text or attributes changed are
    /// shaped again (cosmic-text keeps each line's layout).
    pub fn sync(&mut self, content: &Content, f: &Formats, width: f32, size: f32, lh: f32) -> bool {
        let n = content.line_count();
        let key = (f.version, width.to_bits(), size.to_bits(), n);
        if self.buf.is_some() && self.key == key {
            return false;
        }
        let t = Instant::now();
        let mut guard = font_system().write().expect("font system");
        let fs = guard.raw();
        let metrics = Metrics::new(size, lh);
        let buf = self.buf.get_or_insert_with(|| Buffer::new(fs, metrics));
        buf.set_metrics_and_size(fs, metrics, Some(width), None);
        buf.set_wrap(fs, Wrap::Word);
        let default = to_attributes(Font::DEFAULT);

        let texts: Vec<String> = content.lines().map(|l| l.text.into_owned()).collect();
        let old = &mut buf.lines;
        // Line count changed: keep the common head and tail, replace the middle.
        if old.len() != n {
            let head = old.iter().zip(&texts).take_while(|(a, b)| a.text() == b.as_str()).count();
            let tail = old
                .iter()
                .rev()
                .zip(texts.iter().rev())
                .take(old.len().min(n) - head)
                .take_while(|(a, b)| a.text() == b.as_str())
                .count();
            let fresh = (head..n - tail).map(|i| {
                BufferLine::new(texts[i].clone(), LineEnding::default(), AttrsList::new(&default), Shaping::Advanced)
            });
            let end = old.len() - tail;
            old.splice(head..end, fresh.collect::<Vec<_>>());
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
                *line = BufferLine::new(texts[i].clone(), LineEnding::default(), attrs, Shaping::Advanced);
            } else {
                line.set_attrs_list(attrs);
            }
        }
        buf.shape_until_scroll(fs, false);

        self.segs.clear();
        for run in buf.layout_runs() {
            let Some(fl) = f.lines.get(run.line_i) else { continue };
            if !fl.runs.iter().any(|r| r.marks.underline || r.marks.link) {
                continue;
            }
            let mut cur: Option<Seg> = None;
            for g in run.glyphs {
                let hit = fl
                    .runs
                    .iter()
                    .find(|r| (r.marks.underline || r.marks.link) && g.start >= r.range.start && g.end <= r.range.end);
                match hit {
                    Some(r) => {
                        let color = if r.marks.link { Some(LINK) } else { r.marks.color.map(|i| PALETTE[i as usize]) };
                        match &mut cur {
                            Some(s) if s.color == color && (g.x - (s.x + s.w)).abs() < 0.5 => s.w = g.x + g.w - s.x,
                            _ => {
                                self.segs.extend(cur.take());
                                cur = Some(Seg { x: g.x, y: run.line_y, w: g.w, color });
                            }
                        }
                    }
                    None => self.segs.extend(cur.take()),
                }
            }
            self.segs.extend(cur.take());
        }
        self.key = key;
        self.times.push(t.elapsed());
        true
    }
}
