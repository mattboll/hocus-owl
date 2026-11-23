//! `Batch`: the bar above a list while conversations are checked (the
//! mockup's `.batch`): how many, then what the gestures are, each a small
//! button with its key, on the account's wash.

use iced::widget::{Space, container, row, text};
use iced::{Alignment, Border, Element, Length, Padding};

use crate::fonts;
use crate::theme::Look;

pub struct Batch<'a, Message> {
    look: Look,
    count: String,
    actions: Vec<Element<'a, Message>>,
}

/// The bar, `count` its words ("3 cochées").
pub fn batch<'a, Message>(look: Look, count: impl Into<String>) -> Batch<'a, Message> {
    Batch {
        look,
        count: count.into(),
        actions: Vec::new(),
    }
}

impl<'a, Message> Batch<'a, Message> {
    /// A gesture's button, after the others.
    pub fn action(mut self, button: impl Into<Element<'a, Message>>) -> Self {
        self.actions.push(button.into());
        self
    }
}

impl<'a, Message: 'a> From<Batch<'a, Message>> for Element<'a, Message> {
    fn from(b: Batch<'a, Message>) -> Self {
        let t = b.look.t;
        let accent = b.look.accent;
        // The count at the left, the buttons at the right, wrapping among
        // themselves when the list is narrow.
        let actions = iced::widget::Row::with_children(b.actions)
            .spacing(6)
            .align_y(Alignment::Center)
            .wrap()
            .vertical_spacing(6);
        let content = row![
            container(
                text(b.count)
                    .size(12.5)
                    .font(fonts::MANROPE_BOLD)
                    .color(t.text)
            )
            .padding(Padding::default().left(2.0)),
            Space::new().width(Length::Fill),
            actions,
        ]
        .spacing(6)
        .align_y(Alignment::Center);
        container(
            container(content)
                .padding([6, 8])
                .width(Length::Fill)
                .style(move |_| container::Style {
                    background: Some(accent.bg.into()),
                    border: Border::default()
                        .rounded(10.0)
                        .width(1.0)
                        .color(accent.line),
                    ..container::Style::default()
                }),
        )
        .padding(Padding::default().left(10.0).right(10.0).bottom(8.0))
        .into()
    }
}
