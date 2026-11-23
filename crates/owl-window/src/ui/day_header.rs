//! `DayHeader`: a list's group of days ("Aujourd'hui" and the date at its
//! right, "Hier", "Cette semaine", "Plus tôt"; the mockup's `.dayh`).

use iced::widget::{Space, container, row};
use iced::{Alignment, Element, Length, Padding};

use crate::fonts;
use crate::theme::Look;
use crate::ui::{Heights, text};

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

/// A header between a list's items.
pub fn in_list<'a, Message: 'a>(
    look: Look,
    title: impl Into<String>,
    aside: Option<String>,
) -> Element<'a, Message> {
    container(day_header(look, title, aside))
        .padding(Padding::default().left(6.0).right(6.0))
        .into()
}

/// The header kept over a list's top, `room` of it showing.
pub fn sticky<'a, Message: 'a>(
    look: Look,
    title: impl Into<String>,
    aside: Option<String>,
    room: f32,
) -> Element<'a, Message> {
    container(day_header(look, title, aside))
        .padding(Padding::default().left(6.0).right(12.0))
        .height(room)
        .align_y(Alignment::End)
        .clip(true)
        .into()
}

/// Which of the headers `heads` (their items, in order) is kept over a
/// list scrolled to `offset`: the one the first item on screen is under,
/// and the room it has, pushed up by the next header as it comes.
pub fn sticky_at(heights: &Heights, heads: &[usize], offset: f32) -> Option<(usize, f32)> {
    if offset <= 0.0 {
        return None;
    }
    let first = heights.at(offset);
    let at = heads.partition_point(|h| *h <= first).checked_sub(1)?;
    let room = match heads.get(at + 1) {
        Some(next) => (heights.top(*next) - offset).min(HEIGHT),
        None => HEIGHT,
    };
    (room > 0.0).then_some((heads[at], room))
}

/// Where a list `height` tall, scrolled to `offset`, scrolls for item
/// `at` to show whole below the sticky header; none when it does.
pub fn reveal(heights: &Heights, at: usize, offset: f32, height: f32) -> Option<f32> {
    let top = heights.top(at);
    let bottom = top + heights.height(at);
    if top - HEIGHT < offset {
        Some((top - HEIGHT).max(0.0))
    } else if bottom > offset + height {
        Some(bottom - height)
    } else {
        None
    }
}
