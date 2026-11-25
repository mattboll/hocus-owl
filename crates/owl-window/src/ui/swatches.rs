//! `Swatches`: an account's colour, one of the mockup's six (its `.sw`):
//! 26 px squares, the chosen one ringed.

use iced::widget::{Space, button, container, row};
use iced::{Border, Color, Element};

use crate::theme::Look;

/// The colours, each with its words said over it and what choosing it
/// gives; `chosen` ringed.
pub fn swatches<'a, Message: Clone + 'a>(
    look: Look,
    colours: impl IntoIterator<Item = (Color, String, Message)>,
    chosen: Option<Color>,
) -> Element<'a, Message> {
    let t = look.t;
    let cells = colours.into_iter().map(|(colour, words, message)| {
        let on = chosen == Some(colour);
        let square = button(Space::new().width(26).height(26))
            .padding(0)
            .on_press(message)
            .style(move |_, _| button::Style {
                background: Some(colour.into()),
                border: Border::default().rounded(8.0),
                ..button::Style::default()
            });
        let square = crate::ui::tip(look, square, words);
        // The mockup's two shadows: the window's colour, then a ring.
        container(square)
            .padding(4)
            .style(move |_| container::Style {
                border: Border::default()
                    .rounded(12.0)
                    .color(if on { t.text2 } else { Color::TRANSPARENT })
                    .width(2.0),
                ..container::Style::default()
            })
            .into()
    });
    row(cells).into()
}
