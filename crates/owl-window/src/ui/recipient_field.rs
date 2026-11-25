//! `RecipientField`: a composer's line of recipients (writing.md, section
//! 2; the mockup's `.c-f .vals`): each recipient a chip (initials on the
//! name's colour, the name, the address on hover, ✕ to take it out), one
//! whose address does not parse in the warning's colours with "adresse
//! incomplète", then the field where the next is typed, and what ends the
//! line ("Cc Cci").

use iced::widget::{Id, button, container, row, text, text_input};
use iced::{Alignment, Border, Color, Element, Length, Padding};

use crate::fonts;
use crate::theme::Look;
use crate::ui::avatar::{colour_of, initials};
use crate::ui::icon::{Icon, icon};
use crate::ui::tip::tip;

/// A recipient's chip.
pub struct Recipient<Message> {
    /// What the chip shows: the name, else the address.
    pub shown: String,
    /// Said on hover: the address, when the name is shown.
    pub address: Option<String>,
    /// `Some(words)` when the address does not parse: "adresse incomplète".
    pub incomplete: Option<String>,
    /// Its ✕'s words, said over it: "Retirer Claire Dumas".
    pub remove: String,
    pub on_remove: Message,
}

/// The field after the chips.
struct Input<'a, Message> {
    id: Id,
    value: &'a str,
    placeholder: String,
    on_input: Box<dyn Fn(String) -> Message + 'a>,
    on_submit: Message,
}

pub struct RecipientField<'a, Message> {
    look: Look,
    recipients: Vec<Recipient<Message>>,
    input: Option<Input<'a, Message>>,
    trailing: Option<Element<'a, Message>>,
}

pub fn recipient_field<'a, Message>(look: Look) -> RecipientField<'a, Message> {
    RecipientField {
        look,
        recipients: Vec::new(),
        input: None,
        trailing: None,
    }
}

impl<'a, Message> RecipientField<'a, Message> {
    pub fn recipient(mut self, recipient: Recipient<Message>) -> Self {
        self.recipients.push(recipient);
        self
    }

    /// The field the next recipient is typed in: Enter (`on_submit`),
    /// `,` and `;` make a chip of it.
    pub fn input(
        mut self,
        id: Id,
        value: &'a str,
        placeholder: impl Into<String>,
        on_input: impl Fn(String) -> Message + 'a,
        on_submit: Message,
    ) -> Self {
        self.input = Some(Input {
            id,
            value,
            placeholder: placeholder.into(),
            on_input: Box::new(on_input),
            on_submit,
        });
        self
    }

    /// What ends the line, at its right.
    pub fn trailing(mut self, trailing: impl Into<Element<'a, Message>>) -> Self {
        self.trailing = Some(trailing.into());
        self
    }
}

impl<'a, Message: Clone + 'a> From<RecipientField<'a, Message>> for Element<'a, Message> {
    fn from(f: RecipientField<'a, Message>) -> Self {
        let look = f.look;
        let mut chips = row![].spacing(5).align_y(Alignment::Center);
        // Alone, the field takes the line; after chips, what a name needs
        // (a wrapping row gives a filling child a line of its own).
        let width = if f.recipients.is_empty() {
            Length::Fill
        } else {
            Length::Fixed(120.0)
        };
        for recipient in f.recipients {
            chips = chips.push(chip(look, recipient));
        }
        if let Some(input) = f.input {
            chips = chips.push(container(field(look, input)).width(width));
        }
        let chips = chips.wrap().vertical_spacing(5);
        match f.trailing {
            None => container(chips).width(Length::Fill).into(),
            Some(trailing) => row![container(chips).width(Length::Fill), trailing]
                .spacing(8)
                .align_y(Alignment::Center)
                .into(),
        }
    }
}

fn field<'a, Message: Clone + 'a>(look: Look, input: Input<'a, Message>) -> Element<'a, Message> {
    let t = look.t;
    let selection = look.accent.bg;
    text_input(&input.placeholder, input.value)
        .id(input.id)
        .on_input(input.on_input)
        .on_submit(input.on_submit)
        .size(14.0)
        .font(fonts::MANROPE)
        .padding(Padding::from([3.0, 0.0]))
        .width(Length::Fill)
        .style(move |_, _| text_input::Style {
            background: Color::TRANSPARENT.into(),
            border: Border::default(),
            icon: t.faint,
            placeholder: t.faint,
            value: t.text,
            selection,
        })
        .into()
}

/// The mockup's `.rc`: initials on the name's colour, the name; with the
/// warning's colours and its words when the address does not parse.
fn chip<'a, Message: Clone + 'a>(look: Look, r: Recipient<Message>) -> Element<'a, Message> {
    let t = look.t;
    let incomplete = r.incomplete.is_some();
    let (ink, background, rim) = if incomplete {
        (t.stuck_t, t.stuck_bg, t.stuck)
    } else {
        (t.text, t.soft, t.rim)
    };
    let mut content = row![].spacing(6).align_y(Alignment::Center);
    if !incomplete {
        let colour = colour_of(&r.shown);
        let on_acc = t.on_acc;
        content = content.push(
            container(
                text(initials(&r.shown))
                    .size(9.0)
                    .line_height(1.0)
                    .font(fonts::MANROPE_EXTRABOLD)
                    .color(on_acc),
            )
            .center(18)
            .style(move |_| container::Style {
                background: Some(colour.into()),
                border: Border::default().rounded(9.0),
                ..container::Style::default()
            }),
        );
    }
    content = content.push(
        text(r.shown)
            .size(12.5)
            .line_height(1.2)
            .font(fonts::MANROPE_SEMIBOLD)
            .color(ink),
    );
    if let Some(words) = r.incomplete {
        content = content.push(
            text(words)
                .size(11.5)
                .line_height(1.2)
                .font(fonts::MANROPE)
                .color(ink),
        );
    }
    // The address said over the name, the ✕'s words over the ✕: one tip
    // at a time.
    let named = tip(look, content, r.address.unwrap_or_default());
    let (faint, hover) = (t.faint, t.hover);
    let remove =
        button(container(icon(Icon::X, 10.0, if incomplete { ink } else { faint })).center(16))
            .padding(0)
            .on_press(r.on_remove)
            .style(move |_, status| button::Style {
                background: matches!(status, button::Status::Hovered).then(|| hover.into()),
                text_color: ink,
                border: Border::default().rounded(8.0),
                ..button::Style::default()
            });
    let content = row![named, tip(look, remove, r.remove)]
        .spacing(6)
        .align_y(Alignment::Center);
    let card = container(content)
        .padding(Padding {
            top: 2.0,
            right: 3.0,
            bottom: 2.0,
            left: if incomplete { 8.0 } else { 3.0 },
        })
        .style(move |_| container::Style {
            background: Some(background.into()),
            border: Border::default().rounded(14.0).color(rim).width(1.0),
            ..container::Style::default()
        });
    card.into()
}
