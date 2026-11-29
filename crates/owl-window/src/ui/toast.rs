//! `Toast`: what a gesture did, at the window's foot (the mockup's
//! `.toast`): its words, a line under them, "Annuler" (its key `z` in its
//! tip, opening.md section 6.4.1), ✕, and
//! the countdown's line along its bottom. Its colours are the toast's in
//! both schemes, as the mockup draws it; a faded look fades them all, as
//! it rises (opening.md, section 6.1).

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
/// Its widest (`.wfoot`).
pub const WIDTH: f32 = 560.0;

pub struct Toast<Message> {
    look: Look,
    words: String,
    line: Option<String>,
    undo: Option<(String, Message)>,
    /// A plain action before Annuler: "Ouvrir".
    action: Option<(String, Message)>,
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
        action: None,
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

    /// An action before Annuler, in these words: "Ouvrir".
    pub fn action(mut self, words: impl Into<String>, on_press: Message) -> Self {
        self.action = Some((words.into(), on_press));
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
        let look = toast.look;
        let ink = look.t.toast_text;
        let (green, quiet) = (look.ink(GREEN), look.ink(QUIET));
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
            said = said.push(text(line).size(12.0).line_height(1.45).color(quiet));
        }
        let mut content = row![said].spacing(12).align_y(Alignment::Center);
        if let Some((words, on_press)) = toast.action {
            let inside = text(words)
                .size(13.0)
                .font(fonts::MANROPE_EXTRABOLD)
                .color(ink);
            content = content.push(pressable(look, inside.into(), on_press));
        }
        if let Some((words, on_press)) = toast.undo {
            let inside = row![
                icon(Icon::Undo, 14.0, green),
                text(words)
                    .size(13.0)
                    .font(fonts::MANROPE_EXTRABOLD)
                    .color(green),
            ]
            .spacing(6)
            .align_y(Alignment::Center);
            content = content.push(undoing(look, inside.into(), on_press));
        }
        if let Some((words, on_press)) = toast.close {
            content = content.push(crate::ui::tip(
                look,
                pressable(look, icon(Icon::X, 12.0, quiet), on_press),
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
        dark_card(look, stack![card, countdown(green, toast.left)].into())
    }
}

/// A countdown along a card's bottom (`.toast i.cd`): 2 px of `colour`,
/// `left` of its width (from 1 to 0), shrinking to the left.
pub(crate) fn countdown<'a, Message: 'a>(colour: Color, left: f32) -> Element<'a, Message> {
    let kept = (left.clamp(0.0, 1.0) * 1000.0).round() as u16;
    let gone = 1000 - kept.min(1000);
    let mut bar = row![].height(2);
    if kept > 0 {
        bar = bar.push(
            container(Space::new().width(Length::Fill).height(2))
                .width(Length::FillPortion(kept))
                .style(move |_| container::Style {
                    background: Some(colour.into()),
                    ..container::Style::default()
                }),
        );
    }
    if gone > 0 {
        bar = bar.push(Space::new().width(Length::FillPortion(gone)).height(2));
    }
    column![Space::new().height(Length::Fill), bar]
        .height(Length::Fill)
        .into()
}

/// A button on the toast's ground (`.toast button`, `.outb button`): green
/// words, a light wash on hover.
pub(crate) fn pressable<'a, Message: Clone + 'a>(
    look: Look,
    inside: Element<'a, Message>,
    on_press: Message,
) -> Element<'a, Message> {
    let (wash, green) = (
        look.ink(Color::from_rgba(1.0, 1.0, 1.0, 0.08)),
        look.ink(GREEN),
    );
    button(inside)
        .padding([4, 8])
        .on_press(on_press)
        .style(move |_, status| button::Style {
            background: matches!(status, button::Status::Hovered | button::Status::Pressed)
                .then(|| wash.into()),
            text_color: green,
            border: Border::default().rounded(6.0),
            ..button::Style::default()
        })
        .into()
}

/// An action of the toast's or the outbox's, its key `z` said in its
/// tip.
pub(crate) fn undoing<'a, Message: Clone + 'a>(
    look: Look,
    inside: Element<'a, Message>,
    on_press: Message,
) -> Element<'a, Message> {
    crate::ui::hinted(
        look,
        pressable(look, inside, on_press),
        crate::ui::Hint::key_only(UNDO_KEY),
    )
}

/// Annuler's key, the toast's and the outbox's.
pub(crate) const UNDO_KEY: &str = "z";

/// The toast's dark card (`.toast`, `.outb`): its ground in both schemes,
/// rounded, its shadow.
pub(crate) fn dark_card<'a, Message: 'a>(
    look: Look,
    content: Element<'a, Message>,
) -> Element<'a, Message> {
    let background = look.t.toast;
    let shadow = look.ink(Color::from_rgba(0.0, 0.0, 0.0, 0.35));
    container(content)
        .width(Length::Fill)
        .clip(true)
        .style(move |_| container::Style {
            background: Some(background.into()),
            border: Border::default().rounded(12.0),
            shadow: Shadow {
                color: shadow,
                offset: Vector::new(0.0, 14.0),
                blur_radius: 40.0,
            },
            ..container::Style::default()
        })
        .into()
}
