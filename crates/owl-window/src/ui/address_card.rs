//! `AddressCard`: one of an account's addresses in its settings (the
//! mockup's `.w10ad`): its name, the address, one line of what is known
//! of it; pressed, the address whose name and signature the sheet shows,
//! ringed in the account's colour; what it does on the right.

use iced::widget::{Space, button, column, container, row, text};
use iced::{Alignment, Border, Element, Length};

use crate::fonts;
use crate::theme::Look;

pub struct AddressCard<'a, Message> {
    look: Look,
    name: String,
    address: String,
    line: String,
    picked: bool,
    on_pick: Option<Message>,
    trailing: Vec<Element<'a, Message>>,
}

pub fn address_card<'a, Message>(
    look: Look,
    name: impl Into<String>,
    address: impl Into<String>,
    line: impl Into<String>,
) -> AddressCard<'a, Message> {
    AddressCard {
        look,
        name: name.into(),
        address: address.into(),
        line: line.into(),
        picked: false,
        on_pick: None,
        trailing: Vec::new(),
    }
}

impl<'a, Message> AddressCard<'a, Message> {
    /// The address the sheet shows.
    pub fn picked(mut self, picked: bool) -> Self {
        self.picked = picked;
        self
    }

    /// Without it the card cannot be picked.
    pub fn on_pick(mut self, message: Message) -> Self {
        self.on_pick = Some(message);
        self
    }

    /// On the right: a tag, a switch.
    pub fn push(mut self, element: impl Into<Element<'a, Message>>) -> Self {
        self.trailing.push(element.into());
        self
    }
}

/// "par défaut", in the account's colour.
pub fn tag<'a, Message: 'a>(look: Look, words: impl Into<String>) -> Element<'a, Message> {
    text(words.into())
        .size(11.5)
        .font(fonts::MANROPE_EXTRABOLD)
        .color(look.accent.text)
        .into()
}

impl<'a, Message: Clone + 'a> From<AddressCard<'a, Message>> for Element<'a, Message> {
    fn from(c: AddressCard<'a, Message>) -> Self {
        let t = c.look.t;
        let accent = c.look.accent;
        let picked = c.picked;
        let head = row![
            text(c.name)
                .size(13.5)
                .font(fonts::MANROPE_BOLD)
                .color(t.text),
            text(c.address)
                .size(13.0)
                .font(fonts::MANROPE)
                .color(t.text2),
        ]
        .spacing(10)
        .align_y(Alignment::Center);
        let said = column![
            head,
            text(c.line).size(12.0).font(fonts::MANROPE).color(t.faint),
        ]
        .spacing(1);
        let mut pick = button(said)
            .padding([9, 12])
            .width(Length::Fill)
            .style(move |_, _| button::Style {
                background: None,
                text_color: t.text,
                ..button::Style::default()
            });
        if let Some(message) = c.on_pick {
            pick = pick.on_press(message);
        }
        let mut right = row![].spacing(10).align_y(Alignment::Center);
        for element in c.trailing {
            right = right.push(element);
        }
        container(
            row![pick, right, Space::new().width(10)]
                .spacing(10)
                .align_y(Alignment::Center),
        )
        .padding(2)
        .width(Length::Fill)
        .style(move |_| container::Style {
            background: Some(if picked { accent.bg } else { t.ctl }.into()),
            border: Border::default()
                .rounded(11.0)
                .width(if picked { 1.5 } else { 1.0 })
                .color(if picked { accent.acc } else { t.ctlrim }),
            ..container::Style::default()
        })
        .into()
    }
}
