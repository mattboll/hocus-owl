//! `OutboxBar`: a message on its way, at the window's foot (the mockup's
//! `.outb`, writing.md section 6): its state's dot, what happens to it and
//! to whom, and what the user may do now ("Annuler `z`", "Renvoyer", "Le
//! garder en brouillon"…). On the toast's dark card, in both schemes; a
//! held one's countdown along its bottom, an uncertain one's dot
//! breathing while it is checked (opening.md, section 6.1).

use iced::widget::{Space, column, container, row, stack, text};
use iced::{Alignment, Border, Color, Element, Length, Padding};

use crate::fonts;
use crate::theme::Look;
use crate::ui::toast::{GREEN, QUIET, countdown, dark_card, pressable, z_key};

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
    /// Held: what is left of its hold, from 1 to 0.
    left: Option<f32>,
    /// How opaque its dot is: below 1 while it breathes.
    dot: f32,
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
        left: None,
        dot: 1.0,
    }
}

impl<Message> OutboxBar<Message> {
    /// A button at its right, `z` after its words when `z` does the same.
    pub fn action(mut self, words: impl Into<String>, z: bool, on_press: Message) -> Self {
        self.actions.push((words.into(), z, on_press));
        self
    }

    /// Held: `left` of its hold to go, the countdown's length.
    pub fn countdown(mut self, left: f32) -> Self {
        self.left = Some(left);
        self
    }

    /// Its dot at `opacity`, as it breathes.
    pub fn dot(mut self, opacity: f32) -> Self {
        self.dot = opacity;
        self
    }
}

impl<'a, Message: Clone + 'a> From<OutboxBar<Message>> for Element<'a, Message> {
    fn from(bar: OutboxBar<Message>) -> Self {
        let look = bar.look;
        let ink = look.t.toast_text;
        let green = look.ink(GREEN);
        let dot_colour = look
            .ink(match bar.tone {
                Tone::Going => AMBER,
                Tone::Unsure => ORANGE,
                Tone::Sent => GREEN,
            })
            .scale_alpha(bar.dot);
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
            text(bar.line)
                .size(12.0)
                .line_height(1.45)
                .color(look.ink(QUIET)),
        ]
        .spacing(1)
        .width(Length::Fill);
        let mut buttons = row![].spacing(2).align_y(Alignment::Center);
        for (words, z, on_press) in bar.actions {
            let mut inside = row![
                text(words)
                    .size(13.0)
                    .font(fonts::MANROPE_EXTRABOLD)
                    .color(green)
            ]
            .spacing(6)
            .align_y(Alignment::Center);
            if z {
                inside = inside.push(z_key(look));
            }
            buttons = buttons.push(pressable(look, inside.into(), on_press));
        }
        let content = row![dot, said, buttons]
            .spacing(12)
            .align_y(Alignment::Center);
        let card = container(content)
            .padding(Padding {
                top: 10.0,
                right: 12.0,
                bottom: 12.0,
                left: 12.0,
            })
            .width(Length::Fill);
        match bar.left {
            Some(left) => dark_card(look, stack![card, countdown(green, left)].into()),
            None => dark_card(look, card.into()),
        }
    }
}
