//! `Facts`: a grid of keys and values (the mockup's `.facts`): "Avant de
//! copier", a deceptive link's sheet. A fact may be marked safe or a
//! warning.

use iced::border::Radius;
use iced::widget::{column, container, row, text};
use iced::{Border, Element, Length};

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

/// The grid's corners and rim; a row's corners inside it.
const RADIUS: f32 = 12.0;
const RIM: f32 = 1.0;
const INNER: f32 = RADIUS - RIM;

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
    let facts: Vec<_> = facts.into_iter().collect();
    let last = facts.len().saturating_sub(1);
    let mut grid = column![];
    for (i, f) in facts.into_iter().enumerate() {
        if i > 0 {
            grid = grid.push(rule(t.div));
        }
        let (key_ink, background) = match f.tone {
            Tone::Plain => (t.text, None),
            Tone::Safe => (t.back_t, Some(t.back_bg)),
            Tone::Warning => (t.stuck_t, Some(t.stuck_bg)),
        };
        // A tinted row is tinted whole, and rounded as the grid where it
        // meets its corners: iced clips to the grid's rectangle, not to
        // its rounded border.
        let mut corners = Radius::default();
        if i == 0 {
            corners = corners.top(INNER);
        }
        if i == last {
            corners = corners.bottom(INNER);
        }
        grid = grid.push(
            container(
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
                    .padding([11, 14]),
                    // The value sets the row's height; the key's cell, of a
                    // fixed width, fills it (iced lays it out last).
                    container(f.value).width(Length::Fill).padding([11, 14]),
                ]
                // The key's Fill would make the row fill the grid: it
                // takes its value's height only.
                .height(Length::Shrink),
            )
            .width(Length::Fill)
            .style(move |_| container::Style {
                background: background.map(Into::into),
                border: Border::default().rounded(corners),
                ..container::Style::default()
            }),
        );
    }
    let (card, rim) = (t.card, t.rim);
    // The rows inside the rim, which they would otherwise cover.
    container(grid)
        .width(Length::Fill)
        .padding(RIM)
        .clip(true)
        .style(move |_| container::Style {
            background: Some(card.into()),
            border: Border::default().rounded(RADIUS).color(rim).width(RIM),
            ..container::Style::default()
        })
        .into()
}
