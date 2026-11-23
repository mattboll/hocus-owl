//! `Field`: a labelled input (the mockup's `.fld`), plain or for a
//! password, as iced's text input in the mockup's frame; a hint under it
//! when there is a fact to say ("trouvé depuis l'adresse").

use iced::widget::{Id, column, row, text, text_input};
use iced::{Alignment, Border, Element, Length};

use crate::fonts;
use crate::theme::Look;

pub struct Field<'a, Message> {
    look: Look,
    label: String,
    value: &'a str,
    placeholder: String,
    password: bool,
    id: Option<Id>,
    hint: Option<String>,
    /// No label: the input alone, in a row of its own (`.sendr input`).
    bare: bool,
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
        id: None,
        hint: None,
        bare: false,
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

    /// Its widget's id: what focuses it, what a test types into.
    pub fn id(mut self, id: impl Into<Id>) -> Self {
        self.id = Some(id.into());
        self
    }

    /// A line under the input, in small words.
    pub fn hint(mut self, hint: impl Into<String>) -> Self {
        self.hint = Some(hint.into());
        self
    }

    /// The input alone, without its label, as wide as its row gives.
    pub fn bare(mut self) -> Self {
        self.bare = true;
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
        if let Some(id) = f.id {
            input = input.id(id);
        }
        if let Some(on_input) = f.on_input {
            input = input.on_input(on_input);
        }
        if let Some(message) = f.on_submit {
            input = input.on_submit(message);
        }
        if f.bare {
            return input.into();
        }
        let label = text(f.label)
            .size(12.5)
            .font(fonts::MANROPE_SEMIBOLD)
            .color(t.dim)
            .width(110);
        match f.hint {
            None => row![label, input]
                .spacing(10)
                .align_y(Alignment::Center)
                .into(),
            // The label stays across from the input, the hint under it.
            Some(hint) => row![
                column![label.height(34).align_y(Alignment::Center)],
                column![
                    input,
                    text(hint)
                        .size(12.0)
                        .line_height(1.45)
                        .font(fonts::MANROPE)
                        .color(t.faint),
                ]
                .spacing(4)
                .width(Length::Fill),
            ]
            .spacing(10)
            .into(),
        }
    }
}
