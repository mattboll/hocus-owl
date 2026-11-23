//! `Seg`: a choice of a few, side by side (the mockup's `.seg`): the
//! search's scope.

use iced::widget::{button, container, row, text};
use iced::{Border, Element, Shadow, Vector};

use crate::fonts;
use crate::theme::Look;

/// `options` as labels and values, `selected` pressed; a press gives its
/// value to `on_select`.
pub fn seg<'a, T, Message>(
    look: Look,
    options: impl IntoIterator<Item = (String, T)>,
    selected: &T,
    on_select: impl Fn(T) -> Message,
) -> Element<'a, Message>
where
    T: PartialEq + Clone,
    Message: Clone + 'a,
{
    let t = look.t;
    let buttons = options.into_iter().map(|(label, value)| {
        let pressed = &value == selected;
        button(
            text(label)
                .size(12.5)
                .line_height(1.45)
                .font(fonts::MANROPE_SEMIBOLD),
        )
        .padding([3, 11])
        .on_press(on_select(value))
        .style(move |_, status| {
            let hovered = matches!(status, button::Status::Hovered | button::Status::Pressed);
            button::Style {
                background: pressed.then(|| t.segon.into()),
                text_color: if pressed || hovered { t.text } else { t.dim },
                border: Border::default().rounded(8.0),
                shadow: if pressed {
                    Shadow {
                        color: t.shadow,
                        offset: Vector::new(0.0, 1.0),
                        blur_radius: 2.0,
                    }
                } else {
                    Shadow::default()
                },
                ..button::Style::default()
            }
        })
        .into()
    });
    let background = t.seg;
    container(row(buttons).spacing(2))
        .padding(3)
        .style(move |_| container::Style {
            background: Some(background.into()),
            border: Border::default().rounded(10.0),
            ..container::Style::default()
        })
        .into()
}
