//! `Toast`: what a gesture did, at the window's foot (the mockup's
//! `.toast`): its words, a line under them, "Annuler" with its key, ✕, and
//! the countdown's line along its bottom. Its colours are the toast's in
//! both schemes, as the mockup draws it.

use iced::widget::{Space, button, column, container, row, stack, text};
use iced::{Alignment, Border, Color, Element, Length, Padding, Shadow, Vector};

use crate::fonts;
use crate::theme::Look;
use crate::ui::icon::{Icon, icon};

/// The undo's green, its key's and the countdown's (the mockup's).
pub(crate) const GREEN: Color = Color::from_rgb(
    0x7E as f32 / 255.0,
    0xE0 as f32 / 255.0,
    0xA0 as f32 / 255.0,
);
/// The line under the words, and ✕.
pub(crate) const QUIET: Color = Color::from_rgb(
    0xA9 as f32 / 255.0,
    0xB2 as f32 / 255.0,
    0xC2 as f32 / 255.0,
);
pub(crate) const KEY: Color = Color::from_rgb(
    0xD5 as f32 / 255.0,
    0xDB as f32 / 255.0,
    0xE5 as f32 / 255.0,
);

/// Its widest (`.wfoot`).
pub const WIDTH: f32 = 560.0;

pub struct Toast<Message> {
    look: Look,
    words: String,
    line: Option<String>,
    undo: Option<(String, Message)>,
    close: Option<(String, Message)>,
    /// What is left of its time, from 1 to 0.
    left: f32,
}

pub fn toast<Message>(look: Look, words: impl Into<String>) -> Toast<Message> {
    Toast {
        look,
        words: words.into(),
        line: None,
        undo: None,
        close: None,
        left: 1.0,
    }
}

impl<Message> Toast<Message> {
    /// The line under the words: why it is here only, for now.
    pub fn line(mut self, line: Option<String>) -> Self {
        self.line = line;
        self
    }

    /// "Annuler", in these words.
    pub fn undo(mut self, words: impl Into<String>, on_press: Message) -> Self {
        self.undo = Some((words.into(), on_press));
        self
    }

    /// Its ✕, `words` said over it ("Fermer").
    pub fn on_close(mut self, words: impl Into<String>, on_press: Message) -> Self {
        self.close = Some((words.into(), on_press));
        self
    }

    /// What is left of its time, from 1 to 0: the countdown's length.
    pub fn left(mut self, left: f32) -> Self {
        self.left = left.clamp(0.0, 1.0);
        self
    }
}

impl<'a, Message: Clone + 'a> From<Toast<Message>> for Element<'a, Message> {
    fn from(toast: Toast<Message>) -> Self {
        let ink = toast.look.t.toast_text;
        let mut said = column![
            text(toast.words)
                .size(13.0)
                .line_height(1.45)
                .font(fonts::MANROPE_BOLD)
                .color(ink)
        ]
        .spacing(1)
        .width(Length::Fill);
        if let Some(line) = toast.line {
            said = said.push(text(line).size(12.0).line_height(1.45).color(QUIET));
        }
        let mut content = row![said].spacing(12).align_y(Alignment::Center);
        if let Some((words, on_press)) = toast.undo {
            let inside = row![
                icon(Icon::Undo, 14.0, GREEN),
                text(words)
                    .size(13.0)
                    .font(fonts::MANROPE_EXTRABOLD)
                    .color(GREEN),
                z_key(),
            ]
            .spacing(6)
            .align_y(Alignment::Center);
            content = content.push(pressable(inside.into(), on_press));
        }
        if let Some((words, on_press)) = toast.close {
            content = content.push(crate::ui::tip(
                toast.look,
                pressable(icon(Icon::X, 12.0, QUIET), on_press),
                words,
            ));
        }
        let card = container(content)
            .padding(Padding {
                top: 10.0,
                right: 12.0,
                bottom: 12.0,
                left: 12.0,
            })
            .width(Length::Fill);
        // The countdown: 2 px along the bottom, shrinking to the left.
        let kept = (toast.left * 1000.0).round() as u16;
        let gone = 1000 - kept.min(1000);
        let mut bar = row![].height(2);
        if kept > 0 {
            bar = bar.push(
                container(Space::new().width(Length::Fill).height(2))
                    .width(Length::FillPortion(kept))
                    .style(|_| container::Style {
                        background: Some(GREEN.into()),
                        ..container::Style::default()
                    }),
            );
        }
        if gone > 0 {
            bar = bar.push(Space::new().width(Length::FillPortion(gone)).height(2));
        }
        let countdown = column![Space::new().height(Length::Fill), bar].height(Length::Fill);
        dark_card(toast.look, stack![card, countdown].into())
    }
}

/// A button on the toast's ground (`.toast button`, `.outb button`): green
/// words, a light wash on hover.
pub(crate) fn pressable<'a, Message: Clone + 'a>(
    inside: Element<'a, Message>,
    on_press: Message,
) -> Element<'a, Message> {
    button(inside)
        .padding([4, 8])
        .on_press(on_press)
        .style(|_, status| button::Style {
            background: matches!(status, button::Status::Hovered | button::Status::Pressed)
                .then(|| Color::from_rgba(1.0, 1.0, 1.0, 0.08).into()),
            text_color: GREEN,
            border: Border::default().rounded(6.0),
            ..button::Style::default()
        })
        .into()
}

/// `z`, as the toast's buttons show their key.
pub(crate) fn z_key<'a, Message: 'a>() -> Element<'a, Message> {
    container(
        text("z")
            .size(10.5)
            .line_height(1.0)
            .font(fonts::MANROPE_BOLD)
            .color(KEY),
    )
    .padding([2, 4])
    .style(|_| container::Style {
        background: Some(Color::from_rgba(1.0, 1.0, 1.0, 0.08).into()),
        border: Border::default()
            .rounded(5.0)
            .width(1.0)
            .color(Color::from_rgba(1.0, 1.0, 1.0, 0.2)),
        ..container::Style::default()
    })
    .into()
}

/// The toast's dark card (`.toast`, `.outb`): its ground in both schemes,
/// rounded, its shadow.
pub(crate) fn dark_card<'a, Message: 'a>(
    look: Look,
    content: Element<'a, Message>,
) -> Element<'a, Message> {
    let background = look.t.toast;
    container(content)
        .width(Length::Fill)
        .clip(true)
        .style(move |_| container::Style {
            background: Some(background.into()),
            border: Border::default().rounded(12.0),
            shadow: Shadow {
                color: Color::from_rgba(0.0, 0.0, 0.0, 0.35),
                offset: Vector::new(0.0, 14.0),
                blur_radius: 40.0,
            },
            ..container::Style::default()
        })
        .into()
}
