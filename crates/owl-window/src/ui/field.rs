//! `Field`: a labelled input (the mockup's `.fld`), plain or for a
//! password, as iced's text input in the mockup's frame.

use iced::widget::{row, text, text_input};
use iced::{Alignment, Border, Element, Length};

use crate::fonts;
use crate::theme::Look;

pub struct Field<'a, Message> {
    look: Look,
    label: String,
    value: &'a str,
    placeholder: String,
    password: bool,
    on_input: Option<Box<dyn Fn(String) -> Message + 'a>>,
    on_submit: Option<Message>,
}

/// A field showing `value`; without [`Field::on_input`] it is read-only.
pub fn field<'a, Message>(
    look: Look,
    label: impl Into<String>,
    value: &'a str,
) -> Field<'a, Message> {
    Field {
        look,
        label: label.into(),
        value,
        placeholder: String::new(),
        password: false,
        on_input: None,
        on_submit: None,
    }
}

impl<'a, Message> Field<'a, Message> {
    pub fn placeholder(mut self, placeholder: impl Into<String>) -> Self {
        self.placeholder = placeholder.into();
        self
    }

    /// Its characters hidden: an app password.
    pub fn password(mut self) -> Self {
        self.password = true;
        self
    }

    pub fn on_input(mut self, on_input: impl Fn(String) -> Message + 'a) -> Self {
        self.on_input = Some(Box::new(on_input));
        self
    }

    pub fn on_submit(mut self, message: Message) -> Self {
        self.on_submit = Some(message);
        self
    }
}

impl<'a, Message: Clone + 'a> From<Field<'a, Message>> for Element<'a, Message> {
    fn from(f: Field<'a, Message>) -> Self {
        let t = f.look.t;
        let accent = f.look.accent;
        let mut input = text_input(&f.placeholder, f.value)
            .secure(f.password)
            .size(13.5)
            .font(fonts::MANROPE)
            .padding([7, 9])
            .width(Length::Fill)
            .style(move |_, status| {
                let rim = match status {
                    text_input::Status::Focused { .. } => accent.acc,
                    text_input::Status::Hovered => accent.line,
                    _ => t.ctlrim,
                };
                text_input::Style {
                    background: t.ctl.into(),
                    border: Border::default().rounded(9.0).color(rim).width(1.0),
                    icon: t.faint,
                    placeholder: t.faint,
                    value: t.text,
                    selection: accent.bg,
                }
            });
        if let Some(on_input) = f.on_input {
            input = input.on_input(on_input);
        }
        if let Some(message) = f.on_submit {
            input = input.on_submit(message);
        }
        row![
            text(f.label)
                .size(12.5)
                .font(fonts::MANROPE_SEMIBOLD)
                .color(t.dim)
                .width(110),
            input,
        ]
        .spacing(10)
        .align_y(Alignment::Center)
        .into()
    }
}
