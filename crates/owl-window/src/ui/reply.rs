//! Writing in the window's places (writing.md, section 8): "Nouveau
//! message" at the sidebar's top (the mockup's `.newmsg`), "Répondre à
//! <prénom>… `r`" under a conversation's last mail (`.replyhint`), and
//! "Ta réponse · <état>" there while it is on its way (`.pendmsg`).

use iced::widget::{button, container, row, text};
use iced::{Alignment, Border, Color, Element, Length};

use crate::fonts;
use crate::theme::Look;
use crate::ui::button::key;
use crate::ui::icon::{Icon, icon};

/// The mockup's dark ink on the account's colour.
const ON_ACCENT: Color = Color::from_rgb(
    0x0B as f32 / 255.0,
    0x0F as f32 / 255.0,
    0x17 as f32 / 255.0,
);

/// "Nouveau message" with its key: 40 px, the account's colour, the
/// sidebar's width.
pub fn new_message<'a, Message: Clone + 'a>(
    look: Look,
    words: impl Into<String>,
    on_press: Message,
) -> Element<'a, Message> {
    let acc = look.accent.acc;
    let hint = container(
        text("c")
            .size(10.5)
            .line_height(1.0)
            .font(fonts::MANROPE_BOLD)
            .color(ON_ACCENT),
    )
    .padding([2, 5])
    .style(|_| container::Style {
        background: Some(Color::from_rgba(0.0, 0.0, 0.0, 0.14).into()),
        border: Border::default().rounded(5.0),
        ..container::Style::default()
    });
    let content = row![
        icon(Icon::Pen, 16.0, ON_ACCENT),
        text(words.into())
            .size(14.0)
            .font(fonts::MANROPE_BOLD)
            .color(ON_ACCENT)
            .width(Length::Fill),
        hint,
    ]
    .spacing(9)
    .height(Length::Fill)
    .align_y(Alignment::Center);
    button(content)
        .height(40)
        .width(Length::Fill)
        .padding([0, 14])
        .on_press(on_press)
        .style(move |_, status| {
            let ground = match status {
                // `filter: brightness(1.06)`.
                button::Status::Hovered | button::Status::Pressed => Color {
                    r: (acc.r * 1.06).min(1.0),
                    g: (acc.g * 1.06).min(1.0),
                    b: (acc.b * 1.06).min(1.0),
                    a: acc.a,
                },
                _ => acc,
            };
            button::Style {
                background: Some(ground.into()),
                text_color: ON_ACCENT,
                border: Border::default().rounded(12.0),
                ..button::Style::default()
            }
        })
        .into()
}

/// "Répondre à <prénom>… `r`": a field's look, which opens the reply.
pub fn hint<'a, Message: Clone + 'a>(
    look: Look,
    words: impl Into<String>,
    on_press: Message,
) -> Element<'a, Message> {
    let t = look.t;
    let line = look.accent.line;
    let content = row![
        icon(Icon::Reply, 16.0, t.faint),
        text(words.into())
            .size(13.5)
            .font(fonts::MANROPE)
            .color(t.faint)
            .width(Length::Fill),
        key(look, "r", false),
    ]
    .spacing(10)
    .align_y(Alignment::Center);
    button(content)
        .padding([12, 14])
        .width(Length::Fill)
        .on_press(on_press)
        .style(move |_, status| {
            let rim = match status {
                button::Status::Hovered | button::Status::Pressed => line,
                _ => t.ctlrim,
            };
            button::Style {
                background: None,
                text_color: t.faint,
                border: Border::default().rounded(12.0).width(1.0).color(rim),
                ..button::Style::default()
            }
        })
        .into()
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
