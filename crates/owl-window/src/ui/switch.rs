//! `Switch`: a setting on or off with its word beside (the mockup's
//! `.w10sw`): a 30 × 18 track, the account's colour when on, its knob
//! to the right.

use iced::widget::{Space, button, container, row, text};
use iced::{Alignment, Border, Color, Element, Length, Padding};

use crate::fonts;
use crate::theme::Look;

/// `on_toggle` turns it the other way.
pub fn switch<'a, Message: Clone + 'a>(
    look: Look,
    words: impl Into<String>,
    on: bool,
    on_toggle: Message,
) -> Element<'a, Message> {
    let t = look.t;
    let acc = look.accent.acc;
    let knob = container(Space::new().width(14).height(14)).style(|_| container::Style {
        background: Some(Color::WHITE.into()),
        border: Border::default().rounded(7.0),
        ..container::Style::default()
    });
    let track = container(knob)
        .width(30)
        .height(18)
        .padding(Padding {
            top: 2.0,
            bottom: 2.0,
            left: if on { 14.0 } else { 2.0 },
            right: 0.0,
        })
        .style(move |_| container::Style {
            background: Some(if on { acc } else { t.swoff }.into()),
            border: Border::default().rounded(9.0),
            ..container::Style::default()
        });
    let content = row![
        track,
        text(words.into())
            .size(12.5)
            .font(fonts::MANROPE_BOLD)
            .color(if on { t.text } else { t.dim }),
    ]
    .spacing(7)
    .align_y(Alignment::Center);
    button(content)
        .padding([4, 0])
        .width(Length::Shrink)
        .on_press(on_toggle)
        .style(move |_, _| button::Style {
            background: None,
            text_color: t.text,
            ..button::Style::default()
        })
        .into()
}
