//! `Text`: iced's text on one line, cut with an ellipsis by measuring when
//! it does not fit the room it is given (spike 1 left it clipped); a file
//! name is cut in its middle, its extension kept (CONT-23).

use iced::advanced::layout::{self, Layout};
use iced::advanced::renderer;
use iced::advanced::text::paragraph::{self, Paragraph as _};
use iced::advanced::widget::tree::{self, Tree};
use iced::advanced::widget::{self, Widget};
use iced::advanced::{mouse, text};
use iced::alignment;
use iced::{Color, Element, Font, Length, Pixels, Rectangle, Size};

use crate::fonts;

const ELLIPSIS: &str = "…";

/// Where a text too long is cut.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Cut {
    /// Its end: a name, a subject.
    End,
    /// Its middle, the extension kept whole: a file's name.
    Middle,
}

/// One line of text, cut to fit.
pub struct Text {
    content: String,
    size: f32,
    line_height: f32,
    font: Font,
    color: Option<Color>,
    width: Length,
    cut: Cut,
    /// Room left to what follows it in a row (a count after a name).
    reserve: f32,
}

/// Text in the window's face, 13.5 px, as most of the mockup's.
pub fn text(content: impl Into<String>) -> Text {
    Text {
        content: content.into(),
        size: 13.5,
        line_height: 1.45,
        font: fonts::MANROPE,
        color: None,
        width: Length::Shrink,
        cut: Cut::End,
        reserve: 0.0,
    }
}

impl Text {
    pub fn size(mut self, size: f32) -> Self {
        self.size = size;
        self
    }

    /// As a factor of the size (CSS's `line-height`).
    pub fn line_height(mut self, factor: f32) -> Self {
        self.line_height = factor;
        self
    }

    pub fn font(mut self, font: Font) -> Self {
        self.font = font;
        self
    }

    pub fn color(mut self, color: Color) -> Self {
        self.color = Some(color);
        self
    }

    /// `Shrink` (the default) takes the text's width, up to the room;
    /// `Fill` takes the room, the text at its start.
    pub fn width(mut self, width: impl Into<Length>) -> Self {
        self.width = width.into();
        self
    }

    /// Leaves `px` of the room it is given to what follows it: iced lays a
    /// row's children out in order, so a name before its count would
    /// otherwise take the count's room.
    pub fn reserve(mut self, px: f32) -> Self {
        self.reserve = px;
        self
    }

    /// Cut in the middle: a file's name.
    pub fn middle(mut self) -> Self {
        self.cut = Cut::Middle;
        self
    }

    fn spec<'t>(&self, content: &'t str) -> text::Text<&'t str, Font> {
        text::Text {
            content,
            bounds: Size::INFINITE,
            size: Pixels(self.size),
            line_height: text::LineHeight::Relative(self.line_height),
            font: self.font,
            align_x: text::Alignment::Left,
            align_y: alignment::Vertical::Top,
            shaping: text::Shaping::Advanced,
            wrapping: text::Wrapping::None,
        }
    }
}

/// What the widget keeps between layouts: the paragraph shown, and what
/// it was cut for.
struct State<P: text::Paragraph> {
    shown: paragraph::Plain<P>,
    cut_for: Option<(String, u32, f32, Font)>,
    line: String,
}

impl<P: text::Paragraph> Default for State<P> {
    fn default() -> Self {
        State {
            shown: paragraph::Plain::default(),
            cut_for: None,
            line: String::new(),
        }
    }
}

impl<Message, Theme, Renderer> Widget<Message, Theme, Renderer> for Text
where
    Renderer: text::Renderer<Font = Font>,
{
    fn tag(&self) -> tree::Tag {
        tree::Tag::of::<State<Renderer::Paragraph>>()
    }

    fn state(&self) -> tree::State {
        tree::State::new(State::<Renderer::Paragraph>::default())
    }

    fn size(&self) -> Size<Length> {
        Size::new(self.width, Length::Shrink)
    }

    fn layout(
        &mut self,
        tree: &mut Tree,
        _renderer: &Renderer,
        limits: &layout::Limits,
    ) -> layout::Node {
        let state = tree.state.downcast_mut::<State<Renderer::Paragraph>>();
        layout::sized(limits, self.width, Length::Shrink, |limits| {
            let room = (limits.max().width - self.reserve).max(0.0);
            // The room in tenths of a pixel: a layout at the same width
            // cuts nothing again.
            let key = (
                self.content.clone(),
                (room * 10.0) as u32,
                self.size,
                self.font,
            );
            if state.cut_for.as_ref() != Some(&key) {
                let width = |s: &str| Renderer::Paragraph::with_text(self.spec(s)).min_width();
                state.line = match self.cut {
                    Cut::End => elide(&self.content, room, width),
                    Cut::Middle => elide_middle(&self.content, room, width),
                };
                state.cut_for = Some(key);
            }
            let _ = state.shown.update(self.spec(&state.line));
            state.shown.min_bounds()
        })
    }

    fn draw(
        &self,
        tree: &Tree,
        renderer: &mut Renderer,
        _theme: &Theme,
        style: &renderer::Style,
        layout: Layout<'_>,
        _cursor: mouse::Cursor,
        viewport: &Rectangle,
    ) {
        let state = tree.state.downcast_ref::<State<Renderer::Paragraph>>();
        widget::text::draw(
            renderer,
            style,
            layout.bounds(),
            state.shown.raw(),
            widget::text::Style { color: self.color },
            viewport,
        );
    }

    fn operate(
        &mut self,
        _tree: &mut Tree,
        layout: Layout<'_>,
        _renderer: &Renderer,
        operation: &mut dyn widget::Operation,
    ) {
        // The whole text, not the cut: what a test or a screen reader
        // finds.
        operation.text(None, layout.bounds(), &self.content);
    }
}

impl<'a, Message, Theme, Renderer> From<Text> for Element<'a, Message, Theme, Renderer>
where
    Renderer: text::Renderer<Font = Font> + 'a,
{
    fn from(text: Text) -> Self {
        Element::new(text)
    }
}

/// `text` cut at its end with "…" to fit `room` as `width` measures it:
/// the longest start that fits, found by halving; nothing where not even
/// "…" fits.
pub fn elide(text: &str, room: f32, mut width: impl FnMut(&str) -> f32) -> String {
    if width(text) <= room {
        return text.to_owned();
    }
    if width(ELLIPSIS) > room {
        return String::new();
    }
    let ends: Vec<usize> = text.char_indices().map(|(i, _)| i).collect();
    let cut = |keep: usize| format!("{}{ELLIPSIS}", text[..ends[keep]].trim_end());
    // The most characters kept that fit: `lo` fits, `hi` does not.
    let (mut lo, mut hi) = (0, ends.len());
    while hi - lo > 1 {
        let mid = (lo + hi) / 2;
        if width(&cut(mid)) <= room {
            lo = mid;
        } else {
            hi = mid;
        }
    }
    if lo == 0 {
        ELLIPSIS.to_owned()
    } else {
        cut(lo)
    }
}

/// `name` cut in its middle with "…" to fit `room`: its start and its
/// end, the extension whole (`facture-…-11.pdf`), as long as they fit.
pub fn elide_middle(name: &str, room: f32, mut width: impl FnMut(&str) -> f32) -> String {
    if width(name) <= room {
        return name.to_owned();
    }
    let chars: Vec<char> = name.chars().collect();
    // The extension and the character before it stay.
    let tail = name
        .rfind('.')
        .map(|dot| name[dot..].chars().count() + 1)
        .unwrap_or(1)
        .min(chars.len());
    let cut = |keep: usize| {
        // `keep` characters of the name besides the tail, two thirds
        // from its start.
        let front = keep - keep / 3;
        let back = keep / 3 + tail;
        let start: String = chars[..front].iter().collect();
        let end: String = chars[chars.len() - back.min(chars.len() - front)..]
            .iter()
            .collect();
        format!("{start}{ELLIPSIS}{end}")
    };
    let most = chars.len().saturating_sub(tail);
    let (mut lo, mut hi) = (0, most);
    if width(&cut(0)) > room {
        return elide(name, room, width);
    }
    while hi - lo > 1 {
        let mid = (lo + hi) / 2;
        if width(&cut(mid)) <= room {
            lo = mid;
        } else {
            hi = mid;
        }
    }
    cut(lo)
}

#[cfg(test)]
mod tests {
    use super::*;

    fn seven(t: &str) -> f32 {
        t.chars().count() as f32 * 7.0
    }

    #[test]
    fn a_long_line_is_cut_at_its_end() {
        assert_eq!(elide("Gérard Lenoir", 200.0, seven), "Gérard Lenoir");
        assert_eq!(
            elide("Re: Devis pour la refonte du portail client", 100.0, seven),
            "Re: Devis pou…"
        );
        // No space before the ellipsis.
        assert_eq!(elide("Gérard Lenoir", 56.0, seven), "Gérard…");
        assert_eq!(elide("abc", 8.0, seven), "…");
        // Not even the ellipsis: nothing (a snippet after a long subject).
        assert_eq!(elide("abc", 1.0, seven), "");
    }

    #[test]
    fn a_file_name_keeps_its_extension() {
        let name = "cahier-des-charges-lenoir-v3.pdf";
        assert_eq!(elide_middle(name, 400.0, seven), name);
        let cut = elide_middle(name, 140.0, seven);
        assert!(cut.ends_with("3.pdf"), "{cut}");
        assert!(cut.starts_with("cahier"), "{cut}");
        assert!(seven(&cut) <= 140.0, "{cut}");
        // Too narrow for even the extension: cut at the end.
        assert_eq!(elide_middle(name, 30.0, seven), "cah…");
    }
}
