//! The highlighter draws runs and lines from the model: a colour and a
//! font's weight and style (all iced 0.14's `Format` holds).
use std::ops::Range;
use std::sync::Arc;

use iced::advanced::text::highlighter::{Format, Highlighter};
use iced::font::{Style, Weight};
use iced::{Color, Font, Theme};

use crate::model::{Formats, Kind, Marks};

/// The spec's palette (richer-writing.md 4.1).
pub const PALETTE: [Color; 5] = [
    Color::from_rgb8(0xE0, 0x38, 0x2C),
    Color::from_rgb8(0xC4, 0x5C, 0x00),
    Color::from_rgb8(0x1E, 0x8E, 0x3E),
    Color::from_rgb8(0x2F, 0x7B, 0xEA),
    Color::from_rgb8(0xA1, 0x42, 0xF4),
];
pub const LINK: Color = PALETTE[3];

#[derive(Clone)]
pub struct Settings {
    pub formats: Arc<Formats>,
}

impl PartialEq for Settings {
    fn eq(&self, other: &Self) -> bool {
        self.formats.version == other.formats.version
    }
}

#[derive(Clone, Copy, Debug)]
pub enum Hi {
    Marks(Marks),
    /// A quote's `> `.
    Faint,
    /// A list's mark, in the account's colour.
    Accent,
}

pub struct Hl {
    formats: Arc<Formats>,
    seen: u64,
    current: usize,
}

impl Highlighter for Hl {
    type Settings = Settings;
    type Highlight = Hi;
    type Iterator<'a> = std::vec::IntoIter<(Range<usize>, Hi)>;

    fn new(settings: &Settings) -> Self {
        Self { formats: settings.formats.clone(), seen: settings.formats.version, current: 0 }
    }

    fn update(&mut self, settings: &Settings) {
        let from = settings.formats.first_changed_since(self.seen);
        self.current = self.current.min(from);
        self.formats = settings.formats.clone();
        self.seen = settings.formats.version;
    }

    fn change_line(&mut self, line: usize) {
        self.current = self.current.min(line);
    }

    fn highlight_line(&mut self, text: &str) -> Self::Iterator<'_> {
        let i = self.current;
        self.current += 1;
        let mut v = Vec::new();
        if let Some(line) = self.formats.lines.get(i) {
            let mark = match line.kind {
                Kind::Quote if text.starts_with("> ") => Some((2, Hi::Faint)),
                Kind::Bullet | Kind::Numbered => text.find(' ').map(|n| (n + 1, Hi::Accent)),
                _ => None,
            };
            if let Some((n, h)) = mark {
                v.push((0..n, h));
            }
            for r in &line.runs {
                if r.range.end <= text.len() {
                    v.push((r.range.clone(), Hi::Marks(r.marks)));
                }
            }
        }
        v.into_iter()
    }

    fn current_line(&self) -> usize {
        self.current
    }
}

pub fn to_format(h: &Hi, theme: &Theme) -> Format<Font> {
    match h {
        Hi::Faint => Format { color: Some(theme.palette().text.scale_alpha(0.45)), font: None },
        Hi::Accent => Format { color: Some(theme.palette().primary), font: None },
        Hi::Marks(m) => Format {
            color: if m.link { Some(LINK) } else { m.color.map(|i| PALETTE[i as usize]) },
            font: font_of(m),
        },
    }
}

pub fn font_of(m: &Marks) -> Option<Font> {
    (m.bold || m.italic).then(|| Font {
        weight: if m.bold { Weight::Bold } else { Weight::Normal },
        style: if m.italic { Style::Italic } else { Style::Normal },
        ..Font::DEFAULT
    })
}
