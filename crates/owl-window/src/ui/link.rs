//! `Link`: words that do something, in the account's colour, without a
//! frame (the mockup's `.lk`): "Le créer", "L'ajouter aux comptes en
//! ligne"; an icon before them when they open something outside.

use iced::widget::{button, row, text};
use iced::{Alignment, Element};

use crate::fonts;
use crate::theme::Look;
use crate::ui::icon::{Icon, icon};

pub struct Link<Message> {
    look: Look,
    label: String,
    icon: Option<Icon>,
    size: f32,
    on_press: Option<Message>,
}

pub fn link<Message>(look: Look, label: impl Into<String>) -> Link<Message> {
    Link {
        look,
        label: label.into(),
        icon: None,
        size: 13.0,
        on_press: None,
    }
}

impl<Message> Link<Message> {
    pub fn icon(mut self, icon: Icon) -> Self {
        self.icon = Some(icon);
        self
    }

    pub fn size(mut self, size: f32) -> Self {
        self.size = size;
        self
    }

    pub fn on_press(mut self, message: Message) -> Self {
        self.on_press = Some(message);
        self
    }

    pub fn on_press_maybe(mut self, message: Option<Message>) -> Self {
        self.on_press = message;
        self
    }
}

impl<'a, Message: Clone + 'a> From<Link<Message>> for Element<'a, Message> {
    fn from(l: Link<Message>) -> Self {
        let ink = l.look.accent.text;
        let mut content = row![].spacing(5).align_y(Alignment::Center);
        if let Some(i) = l.icon {
            content = content.push(icon(i, l.size, ink));
        }
        content = content.push(
            text(l.label)
                .size(l.size)
                .font(fonts::MANROPE_BOLD)
                .color(ink),
        );
        button(content)
            .padding(0)
            .on_press_maybe(l.on_press)
            .style(|_, _| button::Style::default())
            .into()
    }
}
