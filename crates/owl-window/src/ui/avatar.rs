//! `Avatar`: a sender's initials on their name's colour, round for a
//! person, square and grey for automated mail, with the unread dot at its
//! left (the mockup's `.av`, `.av.sq.bot`, `.av.dot`).

use iced::widget::{Space, container, stack, text};
use iced::{Border, Color, Element, Length, Padding, alignment};

use crate::fonts;
use crate::theme::Look;

/// The mockup's palette for people (`PAL`).
const PALETTE: [Color; 8] = [
    Color::from_rgb8(0x8F, 0xB3, 0xFF),
    Color::from_rgb8(0xE0, 0x7A, 0xB5),
    Color::from_rgb8(0x6C, 0xC2, 0x87),
    Color::from_rgb8(0xF5, 0xB4, 0x4A),
    Color::from_rgb8(0x9B, 0x84, 0xF0),
    Color::from_rgb8(0x3F, 0xB8, 0xAF),
    Color::from_rgb8(0xF2, 0xA9, 0x7B),
    Color::from_rgb8(0x7F, 0xD8, 0xD0),
];

/// A name's colour, as the mockup picks it (`colorOf`): the sum of its
/// UTF-16 units, modulo the palette.
pub fn colour_of(name: &str) -> Color {
    let sum: usize = name.encode_utf16().map(usize::from).sum();
    PALETTE[sum % PALETTE.len()]
}

/// Up to two initials, of the words split at spaces and hyphens
/// (`initials`): "Gérard Lenoir" is "GL", "Jean-Moulin" "JM".
pub fn initials(name: &str) -> String {
    name.split(|c: char| c.is_whitespace() || c == '-')
        .filter(|w| !w.is_empty())
        .take(2)
        .filter_map(|w| w.chars().next())
        .flat_map(char::to_uppercase)
        .collect()
}

/// Who an avatar stands for.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum Kind {
    Person,
    /// The account's owner: on the account's colour.
    Me,
    /// Automated mail: square, grey.
    Automated,
}

pub struct Avatar {
    look: Look,
    initials: String,
    colour: Color,
    kind: Kind,
    size: f32,
    unread: bool,
    /// An icon instead of the initials: a new message's pen.
    glyph: Option<crate::ui::Icon>,
}

/// A person's avatar, 30 px: a row's.
pub fn avatar(look: Look, name: &str) -> Avatar {
    Avatar {
        look,
        initials: initials(name),
        colour: colour_of(name),
        kind: Kind::Person,
        size: 30.0,
        unread: false,
        glyph: None,
    }
}

impl Avatar {
    /// 34 (a message's head), 26 (folded), 20 (a fold's item).
    pub fn size(mut self, size: f32) -> Self {
        self.size = size;
        self
    }

    /// The account's owner, on its colour.
    pub fn me(mut self) -> Self {
        self.kind = Kind::Me;
        self
    }

    /// Automated mail: square and grey, its source's initials.
    pub fn automated(mut self) -> Self {
        self.kind = Kind::Automated;
        self
    }

    /// A thing of the account's rather than a person: `glyph` on its
    /// colour (Brouillons' new message, the outbox's rows).
    pub fn glyph(mut self, glyph: crate::ui::Icon) -> Self {
        self.kind = Kind::Me;
        self.glyph = Some(glyph);
        self
    }

    /// Initials of its own (a forge's `GH`).
    pub fn initials(mut self, initials: &str) -> Self {
        self.initials = initials.to_owned();
        self
    }

    /// The unread dot at its left.
    pub fn unread(mut self, unread: bool) -> Self {
        self.unread = unread;
        self
    }
}

/// How far the dot reaches left of the avatar, and its size.
const DOT_OUT: f32 = 5.0;
const DOT: f32 = 6.0;

impl<'a, Message: 'a> From<Avatar> for Element<'a, Message> {
    fn from(a: Avatar) -> Self {
        let t = a.look.t;
        let (background, ink) = match a.kind {
            Kind::Person => (a.colour, t.on_acc),
            Kind::Me => (a.look.accent.acc, t.on_acc),
            Kind::Automated => (t.sel, t.dim),
        };
        let radius = match a.kind {
            // 8 of 30, 5 of 20: the mockup's squares.
            Kind::Automated => (a.size * 0.27).round(),
            _ => a.size / 2.0,
        };
        // 12 of 30, 10.5 of 24, 9 of 20.
        let font_size = (a.size * 0.4).max(9.0);
        let inside: Element<'a, Message> = match a.glyph {
            Some(glyph) => crate::ui::icon(glyph, (a.size * 0.47).round(), ink),
            None => text(a.initials)
                .size(font_size)
                .font(fonts::MANROPE_EXTRABOLD)
                .color(ink)
                .into(),
        };
        let face = container(inside)
            .center(a.size)
            .style(move |_| container::Style {
                background: Some(background.into()),
                border: Border::default().rounded(radius),
                ..container::Style::default()
            });
        if !a.unread {
            return face.into();
        }
        let dot_colour = a.look.accent.acc;
        let dot = container(Space::new().width(DOT).height(DOT)).style(move |_| container::Style {
            background: Some(dot_colour.into()),
            border: Border::default().rounded(DOT / 2.0),
            ..container::Style::default()
        });
        // The dot overhangs the avatar's left edge, as `.av.dot::after`
        // does: the avatar keeps its place, the dot sits in its margin.
        stack![
            container(face).padding(Padding::default().left(DOT_OUT)),
            container(dot)
                .height(Length::Fixed(a.size))
                .align_y(alignment::Vertical::Center),
        ]
        .into()
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn initials_as_the_mockup_takes_them() {
        assert_eq!(initials("Gérard Lenoir"), "GL");
        assert_eq!(initials("Collège Jean-Moulin"), "CJ");
        assert_eq!(initials("renovate[bot]"), "R");
        assert_eq!(initials("élodie"), "É");
        assert_eq!(initials(""), "");
    }

    #[test]
    fn colours_as_the_mockup_picks_them() {
        // JavaScript's `charCodeAt`: UTF-16 units, so "é" counts 233.
        assert_eq!(colour_of("é"), PALETTE[233 % 8]);
        assert_eq!(colour_of("GL"), PALETTE[(71 + 76) % 8]);
    }
}
