//! An HTML body mapped to the list of formats (section 4.4): cleaned by
//! the reader's sanitizer first, then `b`, `strong` or a weight of 600 and
//! more to bold; `i`, `em` to italic; `u` or an underline outside a link to
//! underline; a colour to the palette's nearest by hue, one with little
//! saturation to "Automatique"; `ul`, `ol`, `li` to lists; `a` with an
//! allowed address to a link; `blockquote` to a quote; everything else to
//! its text, paragraphs and line breaks kept. What the list cannot hold is
//! said in [`Dropped`] (a draft edited on the phone, section 4.6).
//!
//! Our own HTML ([`super::html`]) reads back to the same text and formats.

use std::cell::RefCell;

use html5ever::tokenizer::states::RawKind;
use html5ever::tokenizer::{
    BufferQueue, Tag, TagKind, Token, TokenSink, TokenSinkResult, Tokenizer, TokenizerOpts,
};

use super::edit::set_marks;
use super::lists::{normalize, prefix};
use super::{Colour, Formats, Kind, Line, Marks};

/// What the list of formats could not hold, said once over the text.
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq, serde::Serialize, serde::Deserialize)]
pub struct Dropped {
    #[serde(default, skip_serializing_if = "std::ops::Not::not")]
    pub highlight: bool,
    #[serde(default, skip_serializing_if = "std::ops::Not::not")]
    pub size: bool,
    #[serde(default, skip_serializing_if = "std::ops::Not::not")]
    pub font: bool,
    #[serde(default, skip_serializing_if = "std::ops::Not::not")]
    pub image: bool,
    /// A colour outside the palette took the palette's nearest.
    #[serde(default, skip_serializing_if = "std::ops::Not::not")]
    pub colours: bool,
}

impl Dropped {
    pub fn any(&self) -> bool {
        self.highlight || self.size || self.font || self.image || self.colours
    }
}

/// An HTML body as text and formats.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Read {
    pub text: String,
    pub formats: Formats,
    pub dropped: Dropped,
}

/// `raw` HTML as text and formats. Reading stops at Gmail's signature or
/// quote block: they are not the text.
pub fn read(raw: &str) -> Read {
    let cleaned = owl_sanitize::builder().clean(raw).to_string();
    let sink = Sink::default();
    let tokenizer = Tokenizer::new(&sink, TokenizerOpts::default());
    let input = BufferQueue::default();
    input.push_back(cleaned.as_str().into());
    let _ = tokenizer.feed(&input);
    tokenizer.end();
    let state = sink.state.into_inner();
    let mut lines: Vec<String> = state.lines.iter().map(|(t, _)| t.clone()).collect();
    let mut formats = Formats {
        lines: state.lines.into_iter().map(|(_, l)| l).collect(),
        ..Formats::default()
    };
    // Trailing empty lines are the markup's, not the text's.
    while lines.len() > 1 && lines.last().is_some_and(String::is_empty) {
        lines.pop();
        formats.lines.pop();
    }
    normalize(&mut lines, &mut formats, None);
    Read {
        text: lines.join("\n"),
        formats,
        dropped: state.dropped,
    }
}

/// What an element sets.
#[derive(Debug, Default, Clone)]
struct Frame {
    name: String,
    bold: Option<bool>,
    italic: Option<bool>,
    underline: Option<bool>,
    colour: Option<Option<Colour>>,
    link: Option<String>,
    /// Where its link's text started: line and byte.
    link_from: (usize, usize),
}

#[derive(Default)]
struct State {
    /// The text's lines and their formats; the last is being written.
    lines: Vec<(String, Line)>,
    /// The current line holds nothing yet: its kind is set at its first
    /// character.
    fresh: bool,
    /// A collapsible space seen, written before the next character with
    /// the marks it was seen under.
    space: Option<Marks>,
    frames: Vec<Frame>,
    dropped: Dropped,
    /// Gmail's signature or quote reached.
    done: bool,
}

#[derive(Default)]
struct Sink {
    state: RefCell<State>,
}

impl State {
    fn marks(&self) -> Marks {
        let mut m = Marks::default();
        for f in &self.frames {
            if let Some(b) = f.bold {
                m.bold = b;
            }
            if let Some(i) = f.italic {
                m.italic = i;
            }
            if let Some(u) = f.underline {
                m.underline = u;
            }
            if let Some(c) = f.colour {
                m.colour = c;
            }
            if let Some(l) = &f.link {
                m.link = Some(l.clone());
            }
        }
        m
    }

    fn kind(&self) -> Kind {
        let lists: Vec<&str> = self
            .frames
            .iter()
            .filter(|f| f.name == "ul" || f.name == "ol")
            .map(|f| f.name.as_str())
            .collect();
        let in_item = self.frames.iter().any(|f| f.name == "li");
        if in_item && let Some(tag) = lists.last() {
            let depth = u8::from(lists.len() > 1);
            return if *tag == "ol" {
                Kind::Numbered(depth)
            } else {
                Kind::Bullet(depth)
            };
        }
        if self.frames.iter().any(|f| f.name == "blockquote") {
            return Kind::Quote;
        }
        Kind::Para
    }

    /// A paragraph's edge: a new line unless the current one is empty.
    fn edge(&mut self) {
        self.space = None;
        if self.lines.last().is_some_and(|(t, _)| !t.is_empty()) {
            self.new_line();
        }
    }

    fn new_line(&mut self) {
        self.lines.push((String::new(), Line::default()));
        self.fresh = true;
        self.space = None;
    }

    /// The current line's kind and mark set, at its first character.
    fn begin(&mut self) {
        if self.lines.is_empty() {
            self.new_line();
        }
        if self.fresh {
            self.fresh = false;
            let kind = self.kind();
            if let Some((text, line)) = self.lines.last_mut() {
                line.kind = kind;
                text.push_str(&prefix(kind, 1));
            }
        }
    }

    fn push(&mut self, s: &str) {
        let marks = self.marks();
        self.push_marked(s, marks);
    }

    fn push_marked(&mut self, s: &str, marks: Marks) {
        if s.is_empty() {
            return;
        }
        self.begin();
        let Some((text, line)) = self.lines.last_mut() else {
            return;
        };
        let start = text.len();
        text.push_str(s);
        if !marks.is_plain() {
            set_marks(&mut line.runs, start..text.len(), |_| marks.clone());
        }
    }

    fn chars(&mut self, s: &str) {
        let mut word = String::new();
        for c in s.chars() {
            match c {
                '\u{a0}' => {
                    self.flush_space(&mut word);
                    word.push(' ');
                }
                c if c.is_whitespace() => {
                    if !word.is_empty() {
                        self.push(&std::mem::take(&mut word));
                    }
                    if self.space.is_none() {
                        self.space = Some(self.marks());
                    }
                }
                c => {
                    self.flush_space(&mut word);
                    word.push(c);
                }
            }
        }
        if !word.is_empty() {
            self.push(&word);
        }
    }

    /// A pending space written, unless the line starts there.
    fn flush_space(&mut self, word: &mut String) {
        let Some(marks) = self.space.take() else {
            return;
        };
        if !word.is_empty() {
            word.push(' ');
        } else if !(self.fresh || self.lines.last().is_none_or(|(t, _)| t.is_empty())) {
            self.push_marked(" ", marks);
        }
    }

    fn start(&mut self, tag: &Tag) {
        let name = tag.name.to_string();
        let attr = |n: &str| {
            tag.attrs
                .iter()
                .find(|a| &*a.name.local == n)
                .map(|a| a.value.to_string())
        };
        if attr("class").is_some_and(|c| c.contains("gmail_signature") || c.contains("gmail_quote"))
        {
            self.done = true;
            return;
        }
        match name.as_str() {
            "br" => {
                if self.lines.is_empty() {
                    self.new_line();
                } else if self.fresh && self.kind() != Kind::Para {
                    // An empty item or quote line keeps its mark.
                    self.begin();
                }
                self.new_line();
                return;
            }
            "img" => {
                self.dropped.image = true;
                return;
            }
            "hr" | "wbr" | "col" | "meta" | "input" | "area" | "source" => return,
            _ => {}
        }
        if is_block(&name) {
            self.edge();
        }
        let mut frame = Frame {
            name: name.clone(),
            ..Frame::default()
        };
        match name.as_str() {
            "b" | "strong" => frame.bold = Some(true),
            "i" | "em" => frame.italic = Some(true),
            "u" | "ins" => frame.underline = Some(true),
            "mark" => self.dropped.highlight = true,
            "small" | "big" | "h1" | "h2" | "h3" | "h4" | "h5" | "h6" => self.dropped.size = true,
            "a" => {
                if let Some(href) = attr("href").filter(|h| allowed(h)) {
                    frame.link = Some(href.trim().to_owned());
                    let line = self.lines.len().saturating_sub(1);
                    let at = self.lines.last().map_or(0, |(t, _)| t.len());
                    frame.link_from = (line, at);
                    // A link's own underline is not a mark.
                    frame.underline = Some(false);
                }
            }
            _ => {}
        }
        if let Some(c) = attr("color") {
            frame.colour = Some(self.colour(&c));
        }
        if attr("face").is_some() {
            self.dropped.font = true;
        }
        if name == "font" && attr("size").is_some() {
            self.dropped.size = true;
        }
        if attr("bgcolor").is_some() {
            self.dropped.highlight = true;
        }
        if let Some(style) = attr("style") {
            for (prop, value) in owl_sanitize::css::declarations(&style) {
                let value = value
                    .trim_end_matches("!important")
                    .trim()
                    .to_ascii_lowercase();
                match prop.as_str() {
                    "font-weight" => {
                        let heavy = match value.as_str() {
                            "bold" | "bolder" => true,
                            v => v.parse::<u32>().is_ok_and(|w| w >= 600),
                        };
                        frame.bold = Some(heavy);
                    }
                    "font-style" => {
                        frame.italic = Some(value.contains("italic") || value.contains("oblique"))
                    }
                    "text-decoration" | "text-decoration-line" if name != "a" => {
                        if value.contains("underline") {
                            frame.underline = Some(true);
                        } else if value == "none" {
                            frame.underline = Some(false);
                        }
                    }
                    "color" => frame.colour = Some(self.colour(&value)),
                    "background" | "background-color" => {
                        if !matches!(
                            value.as_str(),
                            "transparent" | "none" | "inherit" | "initial"
                        ) && parse_colour(&value).is_none_or(|c| c != [255, 255, 255])
                        {
                            self.dropped.highlight = true;
                        }
                    }
                    "font-size" => self.dropped.size = true,
                    "font-family" => self.dropped.font = true,
                    _ => {}
                }
            }
        }
        if !tag.self_closing {
            self.frames.push(frame);
        }
    }

    fn end(&mut self, tag: &Tag) {
        let name = tag.name.to_string();
        let Some(at) = self.frames.iter().rposition(|f| f.name == name) else {
            return;
        };
        for frame in self.frames.drain(at..).rev().collect::<Vec<_>>() {
            if let Some(href) = &frame.link {
                self.unlink_bare(&frame, href);
            }
        }
        if is_block(&name) {
            self.edge();
        }
    }

    /// A link whose text is its address is what the sender's autolink
    /// makes of a typed address: no mark, it is linked again when sent.
    fn unlink_bare(&mut self, frame: &Frame, href: &str) {
        let (line, from) = frame.link_from;
        if line + 1 != self.lines.len() {
            return;
        }
        let Some((text, l)) = self.lines.last_mut() else {
            return;
        };
        let from = from.min(text.len());
        if text.get(from..) == Some(href) {
            set_marks(&mut l.runs, from..text.len(), |mut m| {
                m.link = None;
                m
            });
        }
    }

    fn colour(&mut self, value: &str) -> Option<Colour> {
        let rgb = parse_colour(value)?;
        let near = Colour::nearest(rgb);
        if near.is_some_and(|c| c.rgb() != rgb) {
            self.dropped.colours = true;
        }
        near
    }
}

fn is_block(name: &str) -> bool {
    matches!(
        name,
        "div"
            | "p"
            | "li"
            | "ul"
            | "ol"
            | "blockquote"
            | "h1"
            | "h2"
            | "h3"
            | "h4"
            | "h5"
            | "h6"
            | "tr"
            | "table"
            | "pre"
            | "dd"
            | "dt"
            | "dl"
            | "center"
    )
}

/// `https`, `http` or `mailto` (section 4.3).
pub(crate) fn allowed(href: &str) -> bool {
    let lower = href.trim().to_ascii_lowercase();
    ["https://", "http://", "mailto:"]
        .iter()
        .any(|s| lower.starts_with(s) && lower.len() > s.len())
}

/// A CSS or `<font color>` colour: `#rgb`, `#rrggbb`, `rgb(…)`, or a few
/// names mail uses.
fn parse_colour(value: &str) -> Option<[u8; 3]> {
    let v = value.trim().to_ascii_lowercase();
    if let Some(hex) = v.strip_prefix('#') {
        let digits: Vec<u8> = hex
            .chars()
            .map(|c| c.to_digit(16).and_then(|d| u8::try_from(d).ok()))
            .collect::<Option<_>>()?;
        return match digits.len() {
            3 | 4 => Some([digits[0] * 17, digits[1] * 17, digits[2] * 17]),
            6 | 8 => Some([
                digits[0] * 16 + digits[1],
                digits[2] * 16 + digits[3],
                digits[4] * 16 + digits[5],
            ]),
            _ => None,
        };
    }
    if let Some(inner) = v
        .strip_prefix("rgba(")
        .or_else(|| v.strip_prefix("rgb("))
        .and_then(|r| r.strip_suffix(')'))
    {
        let parts: Vec<u8> = inner
            .split([',', ' ', '/'])
            .filter(|p| !p.is_empty())
            .take(3)
            .map(|p| {
                p.trim()
                    .parse::<f32>()
                    .ok()
                    .map(|n| n.clamp(0.0, 255.0) as u8)
            })
            .collect::<Option<_>>()?;
        return (parts.len() == 3).then(|| [parts[0], parts[1], parts[2]]);
    }
    Some(match v.as_str() {
        "black" => [0, 0, 0],
        "white" => [255, 255, 255],
        "gray" | "grey" => [128, 128, 128],
        "red" => [255, 0, 0],
        "green" => [0, 128, 0],
        "blue" => [0, 0, 255],
        "orange" => [255, 165, 0],
        "purple" => [128, 0, 128],
        _ => return None,
    })
}

impl TokenSink for &Sink {
    type Handle = ();

    fn process_token(&self, token: Token, _line: u64) -> TokenSinkResult<()> {
        let mut state = self.state.borrow_mut();
        if state.done {
            return TokenSinkResult::Continue;
        }
        match token {
            Token::CharacterTokens(text) => state.chars(&text),
            Token::TagToken(tag) => {
                if tag.kind == TagKind::StartTag {
                    if matches!(&*tag.name, "script" | "style") {
                        return TokenSinkResult::RawData(RawKind::Rawtext);
                    }
                    state.start(&tag);
                } else {
                    state.end(&tag);
                }
            }
            _ => {}
        }
        TokenSinkResult::Continue
    }
}
