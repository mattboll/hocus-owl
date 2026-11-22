//! `DayHeader`: a list's group of days ("Aujourd'hui" and the date at its
//! right, "Hier", "Cette semaine", "Plus tôt"; the mockup's `.dayh`).

use iced::widget::{Space, container, row};
use iced::{Element, Length, Padding};

use crate::fonts;
use crate::theme::Look;
use crate::ui::text;

/// Its height in a list: 10 + 17.4 + 4, rounded.
pub const HEIGHT: f32 = 31.0;

pub fn day_header<'a, Message: 'a>(
    look: Look,
    title: impl Into<String>,
    aside: Option<String>,
) -> Element<'a, Message> {
    let t = look.t;
    let mut line = row![
        text(title)
            .size(12.0)
            .font(fonts::MANROPE_BOLD)
            .color(t.dim),
        Space::new().width(Length::Fill),
    ];
    if let Some(aside) = aside {
        line = line.push(
            text(aside)
                .size(12.0)
                .font(fonts::MANROPE_SEMIBOLD)
                .color(t.faint),
        );
    }
    let win = t.win;
    container(line)
        .padding(Padding {
            top: 10.0,
            right: 8.0,
            bottom: 4.0,
            left: 8.0,
        })
        .width(Length::Fill)
        .height(HEIGHT)
        .style(move |_| container::Style {
            background: Some(win.into()),
            ..container::Style::default()
        })
        .into()
}
