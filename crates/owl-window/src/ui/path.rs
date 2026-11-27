//! `Path`: a name a machine keeps, set apart in the words around it (the
//! mockup's `.path`): a server's host, a folder's path. Bold, on the soft
//! tint, never cut.

use iced::widget::{container, text};
use iced::{Border, Element};

use crate::fonts;
use crate::theme::Look;

pub fn path<'a, Message: 'a>(look: Look, name: impl Into<String>) -> Element<'a, Message> {
    let t = look.t;
    let soft = t.soft;
    container(
        text(name.into())
            .size(13.0)
            .font(fonts::MANROPE_BOLD)
            .color(t.text),
    )
    .padding([0, 5])
    .style(move |_| container::Style {
        background: Some(soft.into()),
        border: Border::default().rounded(4.0),
        ..container::Style::default()
    })
    .into()
}
