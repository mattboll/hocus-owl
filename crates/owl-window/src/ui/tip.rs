//! `Tip`: what an element says on hover (the mockup's `.tip`): a
//! recipient's address over its chip, why Envoyer waits over it. Small
//! words on the toast's colours, over the element.

use iced::widget::{container, text, tooltip};
use iced::{Border, Element, Shadow, Vector};

use crate::fonts;
use crate::theme::Look;

/// `content`, saying `words` while the pointer is over it; nothing more
/// when `words` is empty.
pub fn tip<'a, Message: 'a>(
    look: Look,
    content: impl Into<Element<'a, Message>>,
    words: impl Into<String>,
) -> Element<'a, Message> {
    let words = words.into();
    let content = content.into();
    if words.is_empty() {
        return content;
    }
    let t = look.t;
    let said = container(
        text(words)
            .size(12.0)
            .line_height(1.4)
            .font(fonts::MANROPE_SEMIBOLD)
            .color(t.toast_text),
    )
    .max_width(340)
    .padding([8, 10]);
    tooltip(content, said, tooltip::Position::Top)
        .gap(6)
        .style(move |_| container::Style {
            background: Some(t.toast.into()),
            border: Border::default().rounded(8.0),
            shadow: Shadow {
                color: iced::Color::from_rgba8(0, 0, 0, 0.35),
                offset: Vector::new(0.0, 10.0),
                blur_radius: 30.0,
            },
            ..container::Style::default()
        })
        .into()
}
