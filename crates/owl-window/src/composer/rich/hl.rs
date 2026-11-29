//! The highlighter draws the formats beside the text (richer-writing.md
//! 4.2): a colour and a font's weight and style, all iced 0.14's `Format`
//! holds; a list's mark in the account's colour, a quote's `> ` faint.
//! Its settings carry the formats and compare by version; the formats' log
//! lets it start again from the topmost line changed since the version it
//! last saw. Ported from spike 13's `hl.rs`.

use std::ops::Range;
use std::sync::Arc;

use iced::advanced::text::highlighter::{Format, Highlighter};
use iced::font::{Style, Weight};
use iced::{Color, Font, Theme};
use owl_compose::rich::{Colour, Formats, Kind, Marks, prefix_len};

use crate::fonts;

/// A palette colour as drawn: as it will be sent, in both themes.
pub fn colour(c: Colour) -> Color {
    let [r, g, b] = c.rgb();
    Color::from_rgb8(r, g, b)
}

/// A link's colour: the palette's blue.
pub const LINK: Colour = Colour::Blue;

/// The editor's font for some marks; `None` for the plain face.
pub fn font_of(m: &Marks) -> Option<Font> {
    (m.bold || m.italic).then_some(Font {
        weight: if m.bold { Weight::Bold } else { Weight::Normal },
        style: if m.italic {
            Style::Italic
        } else {
            Style::Normal
        },
        ..fonts::LITERATA
    })
}

/// The colour a run is drawn in; `None` for the text's own.
pub fn ink(m: &Marks) -> Option<Color> {
    match (&m.link, m.colour) {
        (_, Some(c)) => Some(colour(c)),
        (Some(_), None) => Some(colour(LINK)),
        (None, None) => None,
    }
}

#[derive(Clone)]
pub struct Settings {
    pub formats: Arc<Formats>,
    /// A list's mark.
    pub accent: Color,
    /// A quote's `> `.
    pub faint: Color,
}

impl PartialEq for Settings {
    fn eq(&self, other: &Self) -> bool {
        self.formats.version == other.formats.version
            && self.accent == other.accent
            && self.faint == other.faint
    }
}

#[derive(Debug, Clone, Copy)]
pub struct Hi {
    color: Option<Color>,
    font: Option<Font>,
}

pub struct Hl {
    settings: Settings,
    seen: u64,
    current: usize,
}

impl Highlighter for Hl {
    type Settings = Settings;
    type Highlight = Hi;
    type Iterator<'a> = std::vec::IntoIter<(Range<usize>, Hi)>;

    fn new(settings: &Settings) -> Self {
        Self {
            settings: settings.clone(),
            seen: settings.formats.version,
            current: 0,
        }
    }

    fn update(&mut self, settings: &Settings) {
        let from =
            if settings.accent == self.settings.accent && settings.faint == self.settings.faint {
                settings.formats.first_changed_since(self.seen)
            } else {
                0
            };
        self.current = self.current.min(from);
        self.settings = settings.clone();
        self.seen = settings.formats.version;
    }

    fn change_line(&mut self, line: usize) {
        self.current = self.current.min(line);
    }

    fn highlight_line(&mut self, text: &str) -> Self::Iterator<'_> {
        let i = self.current;
        self.current += 1;
        let mut v = Vec::new();
        if let Some(line) = self.settings.formats.lines.get(i) {
            let n = prefix_len(line.kind, text);
            if n > 0 {
                let color = if line.kind == Kind::Quote {
                    self.settings.faint
                } else {
                    self.settings.accent
                };
                v.push((
                    0..n,
                    Hi {
                        color: Some(color),
                        font: None,
                    },
                ));
            }
            for r in &line.runs {
                if r.range.end <= text.len() {
                    v.push((
                        r.range.clone(),
                        Hi {
                            color: ink(&r.marks),
                            font: font_of(&r.marks),
                        },
                    ));
                }
            }
        }
        v.into_iter()
    }

    fn current_line(&self) -> usize {
        self.current
    }
}

pub fn to_format(h: &Hi, _: &Theme) -> Format<Font> {
    Format {
        color: h.color,
        font: h.font,
    }
}
