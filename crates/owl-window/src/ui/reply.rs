//! Writing in the window's places (writing.md, section 8): "Nouveau
//! message" at the sidebar's top (the mockup's `.newmsg`), its key `c` in
//! its tip (opening.md, section 6.4.1), and "Ta réponse · <état>" under a
//! conversation's last mail while it is on its way (`.pendmsg`).

use iced::widget::{button, container, row, text};
use iced::{Alignment, Border, Color, Element, Length};

use crate::fonts;
use crate::theme::Look;
use crate::ui::button::brighter;
use crate::ui::icon::{Icon, icon};
use crate::ui::tip::Hint;

/// The mockup's dark ink on the account's colour.
const ON_ACCENT: Color = Color::from_rgb(
    0x0B as f32 / 255.0,
    0x0F as f32 / 255.0,
    0x17 as f32 / 255.0,
);

/// "Nouveau message", its key in its tip: 40 px, the account's colour,
/// the sidebar's width.
pub fn new_message<'a, Message: Clone + 'a>(
    look: Look,
    words: impl Into<String>,
    on_press: Message,
) -> Element<'a, Message> {
    let acc = look.accent.acc;
    let content = row![
        icon(Icon::Pen, 16.0, ON_ACCENT),
        text(words.into())
            .size(14.0)
            .font(fonts::MANROPE_BOLD)
            .color(ON_ACCENT)
            .width(Length::Fill),
    ]
    .spacing(9)
    .height(Length::Fill)
    .align_y(Alignment::Center);
    let button = button(content)
        .height(40)
        .width(Length::Fill)
        .padding([0, 14])
        .on_press(on_press)
        .style(move |_, status| {
            let ground = match status {
                button::Status::Hovered | button::Status::Pressed => brighter(acc),
                _ => acc,
            };
            button::Style {
                background: Some(ground.into()),
                text_color: ON_ACCENT,
                border: Border::default().rounded(12.0),
                ..button::Style::default()
            }
        });
    crate::ui::hinted(look, button, Hint::key_only(crate::shortcut::NEW))
}

/// "**Ta réponse** · <état>": the reply sent from here, until its copy
/// comes. iced draws no dashed border: the account's line, solid.
pub fn pending<'a, Message: 'a>(
    look: Look,
    who: impl Into<String>,
    state: impl Into<String>,
) -> Element<'a, Message> {
    let t = look.t;
    let rim = look.accent.line;
    container(
        row![
            icon(Icon::Out, 16.0, t.text2),
            text(who.into())
                .size(13.0)
                .font(fonts::MANROPE_BOLD)
                .color(t.text2),
            text(format!("· {}", state.into()))
                .size(13.0)
                .color(t.text2)
                .width(Length::Fill),
        ]
        .spacing(8)
        .align_y(Alignment::Center),
    )
    .padding([10, 12])
    .width(Length::Fill)
    .style(move |_| container::Style {
        border: Border::default().rounded(10.0).width(1.0).color(rim),
        ..container::Style::default()
    })
    .into()
}
