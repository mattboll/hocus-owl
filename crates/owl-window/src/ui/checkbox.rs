//! `Checkbox`: a row's box (the mockup's `.cbx`), 16 px, ticked on the
//! account's colour; and "Tout cocher" in a list's head (`.chkall`), its
//! 14 px box filled when every conversation is checked.

use iced::widget::{Space, button, container, row, text};
use iced::{Alignment, Border, Element};

use crate::fonts;
use crate::theme::Look;
use crate::ui::icon::{Icon, icon};
use crate::ui::tip::{Hint, hinted};

/// A row's box: `on_toggle` checks or unchecks it; `hint` said over it.
pub fn checkbox<'a, Message: Clone + 'a>(
    look: Look,
    checked: bool,
    hint: Hint,
    on_toggle: Message,
) -> Element<'a, Message> {
    let t = look.t;
    let acc = look.accent.acc;
    let mark: Element<'a, Message> = if checked {
        icon(Icon::Tick, 14.0, t.on_acc)
    } else {
        Space::new().into()
    };
    let toggle = button(container(mark).center(13))
        .padding(0)
        .width(16)
        .height(16)
        .on_press(on_toggle)
        .style(move |_, _| button::Style {
            background: checked.then(|| acc.into()),
            text_color: t.on_acc,
            border: Border::default().rounded(4.0).width(1.5).color(if checked {
                acc
            } else {
                t.swoff
            }),
            ..button::Style::default()
        });
    hinted(look, toggle, hint)
}

/// "Tout cocher", or "Tout décocher" once every conversation is checked:
/// its box and its words.
pub fn check_all<'a, Message: Clone + 'a>(
    look: Look,
    words: impl Into<String>,
    all: bool,
    on_press: Message,
) -> Element<'a, Message> {
    let t = look.t;
    let acc = look.accent.acc;
    let square = container(Space::new().width(14).height(14)).style(move |_| container::Style {
        background: all.then(|| acc.into()),
        border: Border::default()
            .rounded(4.0)
            .width(1.5)
            .color(if all { acc } else { t.faint }),
        ..container::Style::default()
    });
    let content = row![
        square,
        text(words.into())
            .size(12.5)
            .line_height(1.2)
            .font(fonts::MANROPE_SEMIBOLD)
            .color(t.dim),
    ]
    .spacing(7)
    .align_y(Alignment::Center);
    button(content)
        .padding([4, 8])
        .on_press(on_press)
        .style(move |_, status| button::Style {
            background: match status {
                button::Status::Hovered | button::Status::Pressed => Some(t.div.into()),
                _ => None,
            },
            text_color: t.dim,
            border: Border::default().rounded(8.0),
            ..button::Style::default()
        })
        .into()
}

/// The row's empty box's room, when no box shows: kept, so the faces
/// stay in one column whether a box shows or not.
pub fn room<'a, Message: 'a>() -> Element<'a, Message> {
    Space::new().width(16).height(16).into()
}
