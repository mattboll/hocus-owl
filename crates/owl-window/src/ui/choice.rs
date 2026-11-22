//! `Choice`: a card to pick (the mockup's `.cho`), a radio among others
//! or a check on its own: its title and its one line of what it means;
//! `choices` heads a group of them.

use iced::widget::{Space, button, column, container, row, text};
use iced::{Alignment, Border, Element, Length};

use crate::fonts;
use crate::theme::Look;

pub struct Choice<Message> {
    look: Look,
    title: String,
    line: Option<String>,
    checked: bool,
    on_press: Option<Message>,
}

/// A card; without [`Choice::on_press`] it shows disabled (an account
/// added already).
pub fn choice<Message>(look: Look, title: impl Into<String>, checked: bool) -> Choice<Message> {
    Choice {
        look,
        title: title.into(),
        line: None,
        checked,
        on_press: None,
    }
}

impl<Message> Choice<Message> {
    /// What it means, in one line.
    pub fn line(mut self, line: impl Into<String>) -> Self {
        self.line = Some(line.into());
        self
    }

    pub fn on_press(mut self, message: Message) -> Self {
        self.on_press = Some(message);
        self
    }
}

impl<'a, Message: Clone + 'a> From<Choice<Message>> for Element<'a, Message> {
    fn from(c: Choice<Message>) -> Self {
        let t = c.look.t;
        let accent = c.look.accent;
        let checked = c.checked;
        let disabled = c.on_press.is_none();
        let fade = move |colour: iced::Color| {
            if disabled {
                colour.scale_alpha(0.5)
            } else {
                colour
            }
        };
        let ring = if checked { accent.acc } else { t.swoff };
        let inner = container(Space::new().width(8).height(8)).style(move |_| container::Style {
            background: checked.then(|| fade(accent.acc).into()),
            border: Border::default().rounded(4.0),
            ..container::Style::default()
        });
        let mark = container(inner)
            .center(16)
            .style(move |_| container::Style {
                border: Border::default().rounded(8.0).color(fade(ring)).width(1.5),
                ..container::Style::default()
            });
        let mut words = column![
            text(c.title)
                .size(13.5)
                .line_height(1.35)
                .font(fonts::MANROPE_BOLD)
                .color(fade(t.text))
        ]
        .spacing(2);
        if let Some(line) = c.line {
            words = words.push(
                text(line)
                    .size(12.5)
                    .line_height(1.4)
                    .font(fonts::MANROPE)
                    .color(fade(t.dim)),
            );
        }
        button(
            row![container(mark).width(18), words.width(Length::Fill)]
                .spacing(10)
                .align_y(Alignment::Center),
        )
        .width(Length::Fill)
        .padding([9, 11])
        .on_press_maybe(c.on_press)
        .style(move |_, status| {
            let hovered = matches!(status, button::Status::Hovered | button::Status::Pressed);
            let (background, rim) = if checked {
                (accent.bg, accent.acc)
            } else if hovered {
                (t.ctl, accent.line)
            } else {
                (t.ctl, t.ctlrim)
            };
            button::Style {
                background: Some(fade(background).into()),
                text_color: t.text,
                border: Border::default().rounded(10.0).color(fade(rim)).width(1.0),
                ..button::Style::default()
            }
        })
        .into()
    }
}

/// A group of cards under its label (`.choice > span`).
pub fn choices<'a, Message: 'a>(
    look: Look,
    label: impl Into<String>,
    cards: impl IntoIterator<Item = Element<'a, Message>>,
) -> Element<'a, Message> {
    column![
        text(label.into())
            .size(12.5)
            .font(fonts::MANROPE_BOLD)
            .color(look.t.dim)
    ]
    .extend(cards)
    .spacing(6)
    .into()
}
