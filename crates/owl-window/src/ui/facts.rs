//! `Facts`: a grid of keys and values (the mockup's `.facts`): "Avant de
//! copier", a deceptive link's sheet. A fact may be marked safe or a
//! warning.

use iced::widget::{column, container, row, text};
use iced::{Border, Color, Element, Length};

use crate::fonts;
use crate::theme::Look;
use crate::ui::banner::rule;

/// How a fact reads.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Tone {
    Plain,
    /// "Sur Gmail : rien ne change": green.
    Safe,
    /// Over 90 % full, where a link leads: the warning's colours.
    Warning,
}

pub struct Fact<'a, Message> {
    key: String,
    value: Element<'a, Message>,
    tone: Tone,
}

/// A fact whose value is words.
pub fn fact<'a, Message: 'a>(
    look: Look,
    key: impl Into<String>,
    value: impl Into<String>,
) -> Fact<'a, Message> {
    Fact {
        key: key.into(),
        value: text(value.into())
            .size(13.5)
            .line_height(1.5)
            .font(fonts::MANROPE)
            .color(look.t.text2)
            .into(),
        tone: Tone::Plain,
    }
}

impl<'a, Message> Fact<'a, Message> {
    /// A value of its own: words with a path, a size in bold.
    pub fn value(mut self, value: impl Into<Element<'a, Message>>) -> Self {
        self.value = value.into();
        self
    }

    pub fn tone(mut self, tone: Tone) -> Self {
        self.tone = tone;
        self
    }
}

pub fn facts<'a, Message: 'a>(
    look: Look,
    facts: impl IntoIterator<Item = Fact<'a, Message>>,
) -> Element<'a, Message> {
    let t = look.t;
    let mut grid = column![];
    for (i, f) in facts.into_iter().enumerate() {
        if i > 0 {
            grid = grid.push(rule(t.div));
        }
        let (key_ink, key_background, value_background) = match f.tone {
            Tone::Plain => (t.text, None, None),
            Tone::Safe => (t.back_t, Some(t.back_bg), Some(t.back_bg)),
            Tone::Warning => (t.stuck_t, None, Some(t.stuck_bg)),
        };
        let cell = |background: Option<Color>| {
            move |_: &iced::Theme| container::Style {
                background: background.map(Into::into),
                ..container::Style::default()
            }
        };
        grid = grid.push(
            row![
                container(
                    text(f.key)
                        .size(13.0)
                        .line_height(1.5)
                        .font(fonts::MANROPE_BOLD)
                        .color(key_ink)
                )
                .width(150)
                .height(Length::Fill)
                .padding([11, 14])
                .style(cell(key_background)),
                // The value sets the row's height; the key's cell, of a
                // fixed width, fills it (iced lays it out last).
                container(f.value)
                    .width(Length::Fill)
                    .padding([11, 14])
                    .style(cell(value_background)),
            ]
            // The key's Fill would make the row fill the grid: it takes
            // its value's height only.
            .height(Length::Shrink),
        );
    }
    let (card, rim) = (t.card, t.rim);
    container(grid)
        .width(Length::Fill)
        .clip(true)
        .style(move |_| container::Style {
            background: Some(card.into()),
            border: Border::default().rounded(12.0).color(rim).width(1.0),
            ..container::Style::default()
        })
        .into()
}
