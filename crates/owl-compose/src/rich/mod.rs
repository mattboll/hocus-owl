//! Rich text in the mails written (richer-writing.md section 4): the
//! formats kept beside the text, never in it. A line's kind (paragraph,
//! list item, quote) and its runs of marks (bold, italic, underline, a
//! palette colour, a link); a list's mark and a quote's `> ` are real text
//! at the line's start, so that the editor shows what the plain part says.
//!
//! The editor (the window) moves the runs with each edit ([`Formats`]'s
//! `insert`, `delete`, `apply`); [`html`] and [`plain`] write the
//! message's two parts from the text and its formats; [`read`] maps an
//! HTML body back to them (a paste, a draft edited elsewhere).
//!
//! Ported from spike 13's model (`spikes/rich-editor/src/model.rs`), its
//! links given their address and its lists their depth and prefixes.

mod edit;
mod lists;
mod read;
mod write;

use std::collections::VecDeque;
use std::ops::Range;

use serde::{Deserialize, Serialize};

pub use lists::{
    Structure, at_item_start, depth, empty_item, indent_item, normalize, prefix, prefix_len,
    set_kind,
};
pub use read::{Dropped, Read, read};
pub use write::{html, plain};

/// The palette (section 4.1): five colours, each at least 3.6:1 on
/// Gmail's white page and on the reader's dark paper at once. "Automatique"
/// is no colour at all (`None` where one is kept).
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, Serialize, Deserialize)]
#[serde(rename_all = "lowercase")]
pub enum Colour {
    Red,
    Orange,
    Green,
    Blue,
    Violet,
}

impl Colour {
    pub const ALL: [Colour; 5] = [
        Colour::Red,
        Colour::Orange,
        Colour::Green,
        Colour::Blue,
        Colour::Violet,
    ];

    pub fn rgb(self) -> [u8; 3] {
        match self {
            Colour::Red => [0xE0, 0x38, 0x2C],
            Colour::Orange => [0xC4, 0x5C, 0x00],
            Colour::Green => [0x1E, 0x8E, 0x3E],
            Colour::Blue => [0x2F, 0x7B, 0xEA],
            Colour::Violet => [0xA1, 0x42, 0xF4],
        }
    }

    /// As the HTML sent writes it.
    pub fn hex(self) -> String {
        let [r, g, b] = self.rgb();
        format!("#{r:02x}{g:02x}{b:02x}")
    }

    /// The palette's nearest by hue; `None` ("Automatique") for a colour
    /// with little saturation (black, greys, white), so that a page's dark
    /// text never stays fixed for a dark reader (section 4.4).
    pub fn nearest(rgb: [u8; 3]) -> Option<Colour> {
        let (hue, saturation, lightness) = hsl(rgb);
        if saturation < 0.25 || !(0.12..=0.92).contains(&lightness) {
            return None;
        }
        Colour::ALL.into_iter().min_by(|a, b| {
            let d = |c: Colour| {
                let d = (hsl(c.rgb()).0 - hue).abs();
                d.min(360.0 - d)
            };
            d(*a).total_cmp(&d(*b))
        })
    }
}

/// Hue in degrees, saturation and lightness in 0..=1.
fn hsl([r, g, b]: [u8; 3]) -> (f32, f32, f32) {
    let [r, g, b] = [r, g, b].map(|c| f32::from(c) / 255.0);
    let max = r.max(g).max(b);
    let min = r.min(g).min(b);
    let lightness = (max + min) / 2.0;
    let delta = max - min;
    if delta < f32::EPSILON {
        return (0.0, 0.0, lightness);
    }
    let saturation = delta / (1.0 - (2.0 * lightness - 1.0).abs());
    let hue = if max == r {
        60.0 * ((g - b) / delta).rem_euclid(6.0)
    } else if max == g {
        60.0 * ((b - r) / delta + 2.0)
    } else {
        60.0 * ((r - g) / delta + 4.0)
    };
    (hue, saturation, lightness)
}

/// What a run of text is: all `false` and `None` is plain text.
#[derive(Debug, Clone, PartialEq, Eq, Default, Serialize, Deserialize)]
pub struct Marks {
    #[serde(default, skip_serializing_if = "std::ops::Not::not")]
    pub bold: bool,
    #[serde(default, skip_serializing_if = "std::ops::Not::not")]
    pub italic: bool,
    #[serde(default, skip_serializing_if = "std::ops::Not::not")]
    pub underline: bool,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub colour: Option<Colour>,
    /// The link's address (`https`, `http` or `mailto`).
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub link: Option<String>,
}

impl Marks {
    pub fn is_plain(&self) -> bool {
        *self == Marks::default()
    }
}

/// One of the toggles of the bar.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Mark {
    Bold,
    Italic,
    Underline,
}

impl Mark {
    pub fn of(self, marks: &Marks) -> bool {
        match self {
            Mark::Bold => marks.bold,
            Mark::Italic => marks.italic,
            Mark::Underline => marks.underline,
        }
    }

    pub fn set(self, marks: &mut Marks, on: bool) {
        match self {
            Mark::Bold => marks.bold = on,
            Mark::Italic => marks.italic = on,
            Mark::Underline => marks.underline = on,
        }
    }
}

/// Marks over a byte range of a line.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct Run {
    pub range: Range<usize>,
    #[serde(flatten)]
    pub marks: Marks,
}

/// A line's kind. A list item's depth is 0 or 1 (Tab, Maj+Tab).
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default, Serialize, Deserialize)]
#[serde(rename_all = "lowercase")]
pub enum Kind {
    #[default]
    Para,
    Bullet(u8),
    Numbered(u8),
    Quote,
}

impl Kind {
    pub fn is_list(self) -> bool {
        matches!(self, Kind::Bullet(_) | Kind::Numbered(_))
    }
}

#[derive(Debug, Clone, PartialEq, Eq, Default)]
pub struct Line {
    pub kind: Kind,
    /// Sorted, disjoint, never plain.
    pub runs: Vec<Run>,
}

/// A place in the text: a line and a byte in it, as iced's cursor says.
#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord, Default)]
pub struct Pos {
    pub line: usize,
    pub col: usize,
}

/// The formats of a text: one [`Line`] for each of its lines.
#[derive(Debug, Clone, Default)]
pub struct Formats {
    pub lines: Vec<Line>,
    /// Bumped by each change: the highlighter compares it.
    pub version: u64,
    /// (version, first line it changed): the highlighter starts again from
    /// the topmost line changed since the version it last saw, however many
    /// edits came between two frames.
    log: VecDeque<(u64, usize)>,
}

impl PartialEq for Formats {
    fn eq(&self, other: &Self) -> bool {
        self.lines == other.lines
    }
}

impl Eq for Formats {}

/// A line as kept: only the lines with a kind or a run are written.
#[derive(Serialize, Deserialize)]
struct Kept {
    at: usize,
    #[serde(default, skip_serializing_if = "is_para")]
    kind: Kind,
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    runs: Vec<Run>,
}

/// A draft read back from a server's copy edited elsewhere: its lines,
/// and what they could not hold, said once when it opens (section 4.6).
/// The window writes the bare list back, so the line goes with his first
/// change.
#[derive(Serialize, Deserialize)]
struct KeptDropped {
    lines: Vec<Kept>,
    dropped: Dropped,
}

fn is_para(kind: &Kind) -> bool {
    *kind == Kind::Para
}

impl Formats {
    /// No format on `lines` lines.
    pub fn plain(lines: usize) -> Formats {
        Formats {
            lines: vec![Line::default(); lines.max(1)],
            ..Formats::default()
        }
    }

    /// No format on `text`.
    pub fn of_text(text: &str) -> Formats {
        Formats::plain(text.split('\n').count())
    }

    /// Nothing but paragraphs without marks.
    pub fn is_plain(&self) -> bool {
        self.lines
            .iter()
            .all(|l| l.kind == Kind::Para && l.runs.is_empty())
    }

    /// As a draft keeps them (section 4.6): the lines with a format.
    pub fn to_json(&self) -> String {
        serde_json::to_string(&self.kept()).unwrap_or_else(|_| "[]".to_owned())
    }

    /// As [`Formats::to_json`], with what a read back dropped, when it
    /// dropped something.
    pub fn to_json_dropped(&self, dropped: Dropped) -> String {
        if !dropped.any() {
            return self.to_json();
        }
        let kept = KeptDropped {
            lines: self.kept(),
            dropped,
        };
        serde_json::to_string(&kept).unwrap_or_else(|_| "[]".to_owned())
    }

    /// What a draft's formats say was dropped by their read back.
    pub fn dropped_of_json(json: &str) -> Dropped {
        serde_json::from_str::<KeptDropped>(json).map_or_else(|_| Dropped::default(), |k| k.dropped)
    }

    fn kept(&self) -> Vec<Kept> {
        self.lines
            .iter()
            .enumerate()
            .filter(|(_, l)| l.kind != Kind::Para || !l.runs.is_empty())
            .map(|(at, l)| Kept {
                at,
                kind: l.kind,
                runs: l.runs.clone(),
            })
            .collect()
    }

    /// A draft's formats for `text`; what does not fit the text (a line or
    /// a byte beyond it, a range off a character's boundary) is dropped.
    pub fn from_json(json: &str, text: &str) -> Formats {
        let lines: Vec<&str> = text.split('\n').collect();
        let mut formats = Formats::plain(lines.len());
        let kept = match serde_json::from_str::<Vec<Kept>>(json) {
            Ok(kept) => kept,
            Err(_) => match serde_json::from_str::<KeptDropped>(json) {
                Ok(k) => k.lines,
                Err(_) => return formats,
            },
        };
        for k in kept {
            let (Some(line), Some(text)) = (formats.lines.get_mut(k.at), lines.get(k.at)) else {
                continue;
            };
            line.kind = k.kind;
            line.runs = k
                .runs
                .into_iter()
                .filter(|r| {
                    r.range.start < r.range.end
                        && r.range.end <= text.len()
                        && text.is_char_boundary(r.range.start)
                        && text.is_char_boundary(r.range.end)
                        && !r.marks.is_plain()
                })
                .collect();
            line.runs.sort_by_key(|r| r.range.start);
            line.runs.dedup_by(|b, a| b.range.start < a.range.end);
        }
        formats
    }

    /// The topmost line changed since version `seen`; `usize::MAX` when
    /// nothing changed.
    pub fn first_changed_since(&self, seen: u64) -> usize {
        if seen >= self.version {
            return usize::MAX;
        }
        match self.log.front() {
            Some((v, _)) if *v <= seen + 1 => self
                .log
                .iter()
                .filter(|(v, _)| *v > seen)
                .map(|(_, l)| *l)
                .min()
                .unwrap_or(0),
            _ => 0,
        }
    }

    /// A change from `line` on.
    pub fn touched(&mut self, line: usize) {
        self.version += 1;
        self.log.push_back((self.version, line));
        if self.log.len() > 256 {
            self.log.pop_front();
        }
    }

    /// The marks of the character before `at` (what typing there takes).
    pub fn marks_at(&self, at: Pos) -> Marks {
        self.lines
            .get(at.line)
            .and_then(|l| {
                l.runs
                    .iter()
                    .find(|r| r.range.start < at.col && at.col <= r.range.end)
            })
            .map(|r| r.marks.clone())
            .unwrap_or_default()
    }

    /// The marks over the whole of `from..to`: a mark is on when every
    /// character of the range has it (the bar's state on a selection).
    pub fn marks_over(&self, from: Pos, to: Pos, lines: &[&str]) -> Marks {
        if from >= to {
            return self.marks_at(from);
        }
        let mut all: Option<Marks> = None;
        for l in from.line..=to.line {
            let Some(text) = lines.get(l) else { break };
            let a = if l == from.line { from.col } else { 0 };
            let b = if l == to.line { to.col } else { text.len() };
            let mut x = a;
            let runs = self.lines.get(l).map_or(&[][..], |l| &l.runs[..]);
            let mut pieces = Vec::new();
            for r in runs {
                if r.range.end <= a || r.range.start >= b {
                    continue;
                }
                if r.range.start > x {
                    pieces.push(Marks::default());
                }
                pieces.push(r.marks.clone());
                x = r.range.end;
            }
            if x < b {
                pieces.push(Marks::default());
            }
            for m in pieces {
                all = Some(match all {
                    None => m,
                    Some(prev) => Marks {
                        bold: prev.bold && m.bold,
                        italic: prev.italic && m.italic,
                        underline: prev.underline && m.underline,
                        colour: if prev.colour == m.colour {
                            prev.colour
                        } else {
                            None
                        },
                        link: if prev.link == m.link { prev.link } else { None },
                    },
                });
            }
        }
        all.unwrap_or_default()
    }
}

#[cfg(test)]
mod tests;
