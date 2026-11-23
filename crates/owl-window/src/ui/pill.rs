//! `Pill`: the header's state of the account, a dot and its short words
//! (the mockup's `.net`).

use iced::widget::{Space, container, row, text};
use iced::{Alignment, Border, Element};

use crate::fonts;
use crate::theme::Look;

/// The dot's colour: what the state amounts to.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Dot {
    /// Up to date: green.
    Good,
    /// Connecting, copying: the account's colour.
    Busy,
    /// Paused, waiting, our budget: amber.
    Waiting,
    /// Needs the user, stopped: orange.
    Bad,
    /// Offline: grey, its words darker.
    Off,
}

pub fn pill<'a, Message: 'a>(
    look: Look,
    dot: Dot,
    words: impl Into<String>,
) -> Element<'a, Message> {
    let t = look.t;
    let colour = match dot {
        Dot::Good => t.back,
        Dot::Busy => look.accent.acc,
        Dot::Waiting => t.wait,
        Dot::Bad => t.stuck,
        Dot::Off => t.faint,
    };
    let ink = if dot == Dot::Off { t.text2 } else { t.dim };
    let mark = container(Space::new().width(7).height(7)).style(move |_| container::Style {
        background: Some(colour.into()),
        border: Border::default().rounded(3.5),
        ..container::Style::default()
    });
    let background = t.soft;
    container(
        row![
            mark,
            text(words.into())
                .size(12.0)
                .line_height(1.45)
                .font(fonts::MANROPE_SEMIBOLD)
                .color(ink),
        ]
        .spacing(6)
        .align_y(Alignment::Center),
    )
    .padding([3, 9])
    .style(move |_| container::Style {
        background: Some(background.into()),
        border: Border::default().rounded(20.0),
        ..container::Style::default()
    })
    .into()
}
