//! `DayHeader`: a list's group of days ("Aujourd'hui" and the date at its
//! right, "Hier", "Cette semaine", "Plus tôt"; the mockup's `.dayh`).

use iced::widget::{Space, column, container, row};
use iced::{Alignment, Color, Element, Length, Padding};

use crate::fonts;
use crate::theme::Look;
use crate::ui::{Heights, text};

/// Its height in a list: 10 + 17.4 + 4, rounded.
pub const HEIGHT: f32 = 31.0;

/// The header, on `ground` when it has one.
fn day_header<'a, Message: 'a>(
    look: Look,
    title: impl Into<String>,
    aside: Option<String>,
    ground: Option<Color>,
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
    container(line)
        .padding(Padding {
            top: 10.0,
            right: SIDE,
            bottom: 4.0,
            left: SIDE,
        })
        .width(Length::Fill)
        .height(HEIGHT)
        .style(move |_| container::Style {
            background: ground.map(Into::into),
            ..container::Style::default()
        })
        .into()
}

/// Its words' room left and right, as the rows' (`.dayh{padding:12px 14px
/// 5px}`).
const SIDE: f32 = 14.0;

/// A header between a list's items.
pub fn in_list<'a, Message: 'a>(
    look: Look,
    title: impl Into<String>,
    aside: Option<String>,
) -> Element<'a, Message> {
    // Edge to edge on its hairline, as the rows (opening.md, section
    // 6.4.2); no ground of its own: the list's edge shows through.
    let div = look.t.div;
    column![
        day_header(look, title, aside, None),
        container(Space::new().width(Length::Fill).height(1)).style(move |_| container::Style {
            background: Some(div.into()),
            ..container::Style::default()
        }),
    ]
    .height(HEIGHT)
    .into()
}

/// The header kept over a list's top, `room` of it showing.
pub fn sticky<'a, Message: 'a>(
    look: Look,
    title: impl Into<String>,
    aside: Option<String>,
    room: f32,
) -> Element<'a, Message> {
    // Short of the scrollbar, and of the list's edge.
    container(day_header(look, title, aside, Some(look.t.win)))
        .padding(Padding::default().right(12.0))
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
