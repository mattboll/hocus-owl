//! `Field`: a labelled input (the mockup's `.fld`), plain or for a
//! password, as iced's text input in the mockup's frame; a hint under it
//! when there is a fact to say ("trouvé depuis l'adresse"). `Area`: the
//! same, several lines high (a signature).

use iced::widget::{Id, column, row, text, text_editor, text_input};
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
    /// No label, this wide, its few characters centred and bold (`.hin`:
    /// an hour).
    short: Option<f32>,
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
        short: None,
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

    /// The input alone, `width` wide, for a few characters: an hour.
    pub fn short(mut self, width: f32) -> Self {
        self.short = Some(width);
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
        let short = f.short.is_some();
        let mut input = text_input(&f.placeholder, f.value)
            .secure(f.password)
            .size(if short { 13.0 } else { 13.5 })
            .font(if short {
                fonts::MANROPE_BOLD
            } else {
                fonts::MANROPE
            })
            .padding(if short { [5, 8] } else { [7, 9] })
            .width(f.short.map_or(Length::Fill, Length::Fixed))
            .align_x(if short {
                Alignment::Center
            } else {
                Alignment::Start
            })
            .style(move |_, status| {
                let (rim, width) = match status {
                    // `.hin{border:1.5px solid var(--acc)}`.
                    text_input::Status::Focused { .. } if short => (accent.acc, 1.5),
                    text_input::Status::Focused { .. } => (accent.acc, 1.0),
                    text_input::Status::Hovered => (accent.line, 1.0),
                    _ => (t.ctlrim, 1.0),
                };
                text_input::Style {
                    background: t.ctl.into(),
                    border: Border::default()
                        .rounded(if short { 7.0 } else { 9.0 })
                        .color(rim)
                        .width(width),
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
        if f.bare || short {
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

/// What a field's label stands across from when it is no input: words and
/// a link ("Serveurs : imap… · smtp… Modifier"), a hint under them.
pub struct Labelled<'a, Message> {
    look: Look,
    label: String,
    value: Element<'a, Message>,
    hint: Option<String>,
}

/// `value` across from `label`, where a field's input would be.
pub fn labelled<'a, Message>(
    look: Look,
    label: impl Into<String>,
    value: impl Into<Element<'a, Message>>,
) -> Labelled<'a, Message> {
    Labelled {
        look,
        label: label.into(),
        value: value.into(),
        hint: None,
    }
}

impl<Message> Labelled<'_, Message> {
    /// A line under the value, in small words.
    pub fn hint(mut self, hint: impl Into<String>) -> Self {
        self.hint = Some(hint.into());
        self
    }
}

impl<'a, Message: 'a> From<Labelled<'a, Message>> for Element<'a, Message> {
    fn from(l: Labelled<'a, Message>) -> Self {
        let t = l.look.t;
        let mut value = column![l.value].spacing(4).width(Length::Fill);
        if let Some(hint) = l.hint {
            value = value.push(
                text(hint)
                    .size(12.0)
                    .line_height(1.45)
                    .font(fonts::MANROPE)
                    .color(t.faint),
            );
        }
        row![
            text(l.label)
                .size(12.5)
                .font(fonts::MANROPE_SEMIBOLD)
                .color(t.dim)
                .width(110),
            value,
        ]
        .spacing(10)
        .into()
    }
}

/// A field of several lines (a signature): a [`Field`]'s label and frame
/// around iced's text editor, a hint under it.
pub struct Area<'a, Message> {
    look: Look,
    label: String,
    content: &'a text_editor::Content,
    id: Option<Id>,
    hint: Option<String>,
    on_action: Option<Box<dyn Fn(text_editor::Action) -> Message + 'a>>,
}

/// A field of several lines showing `content`; without
/// [`Area::on_action`] it is read-only.
pub fn area<'a, Message>(
    look: Look,
    label: impl Into<String>,
    content: &'a text_editor::Content,
) -> Area<'a, Message> {
    Area {
        look,
        label: label.into(),
        content,
        id: None,
        hint: None,
        on_action: None,
    }
}

impl<'a, Message> Area<'a, Message> {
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

    pub fn on_action(mut self, on_action: impl Fn(text_editor::Action) -> Message + 'a) -> Self {
        self.on_action = Some(Box::new(on_action));
        self
    }
}

impl<'a, Message: Clone + 'a> From<Area<'a, Message>> for Element<'a, Message> {
    fn from(a: Area<'a, Message>) -> Self {
        let t = a.look.t;
        let accent = a.look.accent;
        let mut input = text_editor(a.content)
            .size(13.5)
            .font(fonts::MANROPE)
            .padding([7, 9])
            .min_height(72.0)
            .height(Length::Shrink)
            .style(move |_, status| {
                // The same frame as a one-line field's.
                let rim = match status {
                    text_editor::Status::Focused { .. } => accent.acc,
                    text_editor::Status::Hovered => accent.line,
                    _ => t.ctlrim,
                };
                text_editor::Style {
                    background: t.ctl.into(),
                    border: Border::default().rounded(9.0).color(rim).width(1.0),
                    placeholder: t.faint,
                    value: t.text,
                    selection: accent.bg,
                }
            });
        if let Some(id) = a.id {
            input = input.id(id);
        }
        if let Some(on_action) = a.on_action {
            input = input.on_action(on_action);
        }
        let mut value = column![input].spacing(4).width(Length::Fill);
        if let Some(hint) = a.hint {
            value = value.push(
                text(hint)
                    .size(12.0)
                    .line_height(1.45)
                    .font(fonts::MANROPE)
                    .color(t.faint),
            );
        }
        row![
            column![
                text(a.label)
                    .size(12.5)
                    .font(fonts::MANROPE_SEMIBOLD)
                    .color(t.dim)
                    .width(110)
                    .height(34)
                    .align_y(Alignment::Center)
            ],
            value,
        ]
        .spacing(10)
        .into()
    }
}
