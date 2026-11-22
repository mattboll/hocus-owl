//! `Attachment`: an attachment's card (the mockup's `.af`): a badge of
//! its type, its display name cut in the middle (CONT-23), its size and
//! what became of its text, and its actions, "Ouvrir" (never for a
//! program) and "Enregistrer…".

use iced::gradient::Linear;
use iced::widget::{column, container, row};
use iced::{Alignment, Background, Border, Element, Length, Padding};

use crate::fonts;
use crate::theme::Look;
use crate::ui::link::link;
use crate::ui::text::text;

/// How what became of its text reads.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Said {
    /// Read here, searchable: green.
    Read,
    Plain,
    /// Its name only: the warning's colour.
    Not,
}

pub struct Attachment<Message> {
    look: Look,
    badge: String,
    image: bool,
    name: String,
    size: String,
    status: (String, Said),
    open: Option<(String, Message)>,
    save: Option<(String, Message)>,
}

/// A card: `badge` (`PDF`, `IMG`), the display name, its size.
pub fn attachment<Message>(
    look: Look,
    badge: impl Into<String>,
    name: impl Into<String>,
    size: impl Into<String>,
) -> Attachment<Message> {
    Attachment {
        look,
        badge: badge.into(),
        image: false,
        name: name.into(),
        size: size.into(),
        status: (String::new(), Said::Plain),
        open: None,
        save: None,
    }
}

impl<Message> Attachment<Message> {
    /// An image: its badge in the account's colour.
    pub fn image(mut self, image: bool) -> Self {
        self.image = image;
        self
    }

    /// What became of its text.
    pub fn status(mut self, words: impl Into<String>, said: Said) -> Self {
        self.status = (words.into(), said);
        self
    }

    pub fn open(mut self, label: impl Into<String>, message: Message) -> Self {
        self.open = Some((label.into(), message));
        self
    }

    pub fn save(mut self, label: impl Into<String>, message: Message) -> Self {
        self.save = Some((label.into(), message));
        self
    }
}

impl<'a, Message: Clone + 'a> From<Attachment<Message>> for Element<'a, Message> {
    fn from(a: Attachment<Message>) -> Self {
        let t = a.look.t;
        let badge_ink = if a.image {
            a.look.accent.text
        } else {
            t.stuck_t
        };
        let fade = Linear::new(iced::Degrees(180.0))
            .add_stop(0.0, t.sel)
            .add_stop(1.0, t.soft);
        let rim = t.rim;
        let badge = container(
            text(a.badge)
                .size(8.5)
                .line_height(1.0)
                .font(fonts::MANROPE_EXTRABOLD)
                .color(badge_ink),
        )
        .width(34)
        .height(40)
        .align_x(Alignment::Center)
        .align_y(Alignment::End)
        .padding(Padding::default().bottom(4.0))
        .style(move |_| container::Style {
            background: Some(Background::Gradient(fade.into())),
            border: Border::default().rounded(5.0).color(rim).width(1.0),
            ..container::Style::default()
        });
        let said = match a.status.1 {
            Said::Read => t.back_t,
            Said::Plain => t.faint,
            Said::Not => t.stuck_t,
        };
        let mut facts = row![text(a.size).size(11.5).color(t.faint)]
            .spacing(4)
            .align_y(Alignment::Center);
        if !a.status.0.is_empty() {
            facts = facts
                .push(text("·").size(11.5).color(t.faint))
                .push(text(a.status.0).size(11.5).color(said));
        }
        let mut actions = row![].spacing(10).align_y(Alignment::Center);
        for (label, message) in [a.open, a.save].into_iter().flatten() {
            actions = actions.push(link(a.look, label).size(12.0).on_press(message));
        }
        let card = row![
            badge,
            column![
                text(a.name)
                    .size(12.5)
                    .font(fonts::MANROPE_BOLD)
                    .color(t.text)
                    .middle(),
                facts,
                actions,
            ]
            .spacing(2),
        ]
        .spacing(9)
        .align_y(Alignment::Center);
        let (card_bg, rim) = (t.card, t.rim);
        container(card)
            .max_width(320)
            .width(Length::Shrink)
            .padding(Padding {
                top: 7.0,
                right: 12.0,
                bottom: 7.0,
                left: 8.0,
            })
            .style(move |_| container::Style {
                background: Some(card_bg.into()),
                border: Border::default().rounded(10.0).color(rim).width(1.0),
                ..container::Style::default()
            })
            .into()
    }
}
