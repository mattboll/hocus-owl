//! `Seg`: a choice of a few, side by side (the mockup's `.seg`): the
//! search's scope; and, across a sheet's width, the sheet's parts
//! (`.seg.parts12`).

use iced::widget::{button, container, row, text};
use iced::{Alignment, Border, Element, Length, Shadow, Vector};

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
    draw(look, Kind::Choice, options, selected, on_select)
}

/// The parts of a sheet, one shown at a time: the sheet's whole width,
/// shared evenly, the part shown in the account's colour.
pub fn parts<'a, T, Message>(
    look: Look,
    options: impl IntoIterator<Item = (String, T)>,
    selected: &T,
    on_select: impl Fn(T) -> Message,
) -> Element<'a, Message>
where
    T: PartialEq + Clone,
    Message: Clone + 'a,
{
    draw(look, Kind::Parts, options, selected, on_select)
}

/// What a `Seg` chooses between.
#[derive(Clone, Copy, PartialEq, Eq)]
enum Kind {
    /// A few values, as wide as their words.
    Choice,
    /// A sheet's parts.
    Parts,
}

fn draw<'a, T, Message>(
    look: Look,
    kind: Kind,
    options: impl IntoIterator<Item = (String, T)>,
    selected: &T,
    on_select: impl Fn(T) -> Message,
) -> Element<'a, Message>
where
    T: PartialEq + Clone,
    Message: Clone + 'a,
{
    let t = look.t;
    let parts = kind == Kind::Parts;
    // The part shown, on the account's colour; a value chosen, raised.
    let (on, on_text) = if parts {
        (look.accent.acc, t.on_acc)
    } else {
        (t.segon, t.text)
    };
    let buttons = options.into_iter().map(|(label, value)| {
        let pressed = &value == selected;
        let mut label = text(label).line_height(1.45);
        label = if parts {
            label
                .size(13.5)
                .font(fonts::MANROPE_BOLD)
                .width(Length::Fill)
                .align_x(Alignment::Center)
        } else {
            label.size(12.5).font(fonts::MANROPE_SEMIBOLD)
        };
        let mut one = button(label)
            .padding(if parts { [9, 12] } else { [3, 11] })
            .on_press(on_select(value))
            .style(move |_, status| {
                let hovered = matches!(status, button::Status::Hovered | button::Status::Pressed);
                button::Style {
                    background: pressed.then(|| on.into()),
                    text_color: if pressed {
                        on_text
                    } else if hovered {
                        t.text
                    } else {
                        t.dim
                    },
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
            });
        if parts {
            one = one.width(Length::Fill);
        }
        one.into()
    });
    let background = t.seg;
    let (gap, inset) = if parts { (4, 4) } else { (2, 3) };
    let mut all = container(row(buttons).spacing(gap)).padding(inset);
    if parts {
        all = all.width(Length::Fill);
    }
    all.style(move |_| container::Style {
        background: Some(background.into()),
        border: Border::default().rounded(10.0),
        ..container::Style::default()
    })
    .into()
}
