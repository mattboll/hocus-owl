//! `OutboxBar`: a message on its way, at the window's foot (the mockup's
//! `.outb`, writing.md section 6): its state's dot, what happens to it and
//! to whom, and what the user may do now ("Annuler `z`", "Renvoyer", "Le
//! garder en brouillon"…). On the toast's dark card, in both schemes.

use iced::widget::{Space, column, container, row, text};
use iced::{Alignment, Border, Color, Element, Length, Padding};

use crate::fonts;
use crate::theme::Look;
use crate::ui::toast::{GREEN, QUIET, dark_card, pressable, z_key};

/// What the dot says (`.outb .sd`).
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Tone {
    /// Held, going, waiting: amber.
    Going,
    /// Uncertain, not found, refused: orange.
    Unsure,
    /// Sent: green.
    Sent,
}

const AMBER: Color = Color::from_rgb(
    0xF5 as f32 / 255.0,
    0xB4 as f32 / 255.0,
    0x4A as f32 / 255.0,
);
const ORANGE: Color = Color::from_rgb(
    0xF2 as f32 / 255.0,
    0x94 as f32 / 255.0,
    0x5B as f32 / 255.0,
);

pub struct OutboxBar<Message> {
    look: Look,
    tone: Tone,
    words: String,
    line: String,
    actions: Vec<(String, bool, Message)>,
}

pub fn outbox_bar<Message>(
    look: Look,
    tone: Tone,
    words: impl Into<String>,
    line: impl Into<String>,
) -> OutboxBar<Message> {
    OutboxBar {
        look,
        tone,
        words: words.into(),
        line: line.into(),
        actions: Vec::new(),
    }
}

impl<Message> OutboxBar<Message> {
    /// A button at its right, `z` after its words when `z` does the same.
    pub fn action(mut self, words: impl Into<String>, z: bool, on_press: Message) -> Self {
        self.actions.push((words.into(), z, on_press));
        self
    }
}

impl<'a, Message: Clone + 'a> From<OutboxBar<Message>> for Element<'a, Message> {
    fn from(bar: OutboxBar<Message>) -> Self {
        let ink = bar.look.t.toast_text;
        let dot_colour = match bar.tone {
            Tone::Going => AMBER,
            Tone::Unsure => ORANGE,
            Tone::Sent => GREEN,
        };
        let dot = container(Space::new().width(10).height(10)).style(move |_| container::Style {
            background: Some(dot_colour.into()),
            border: Border::default().rounded(5.0),
            ..container::Style::default()
        });
        let said = column![
            text(bar.words)
                .size(13.0)
                .line_height(1.45)
                .font(fonts::MANROPE_BOLD)
                .color(ink),
            text(bar.line).size(12.0).line_height(1.45).color(QUIET),
        ]
        .spacing(1)
        .width(Length::Fill);
        let mut buttons = row![].spacing(2).align_y(Alignment::Center);
        for (words, z, on_press) in bar.actions {
            let mut inside = row![
                text(words)
                    .size(13.0)
                    .font(fonts::MANROPE_EXTRABOLD)
                    .color(GREEN)
            ]
            .spacing(6)
            .align_y(Alignment::Center);
            if z {
                inside = inside.push(z_key());
            }
            buttons = buttons.push(pressable(inside.into(), on_press));
        }
        let content = row![dot, said, buttons]
            .spacing(12)
            .align_y(Alignment::Center);
        dark_card(
            bar.look,
            container(content)
                .padding(Padding {
                    top: 10.0,
                    right: 12.0,
                    bottom: 12.0,
                    left: 12.0,
                })
                .width(Length::Fill)
                .into(),
        )
    }
}
