//! `Line`: a one-line fact (the reader's `.rwhy`, `.unr`, `.impm`,
//! `.rcline`): "Important : Gérard t'écrit directement", "Non lu", "Pas
//! pour les agents : …" with "Régler", "Images à distance bloquées (6) —
//! Afficher pour ce mail · toujours pour …". A dot or an icon, the words,
//! links.

use iced::widget::{Space, container, row, text};
use iced::{Alignment, Border, Color, Element};

use crate::fonts;
use crate::theme::Look;
use crate::ui::icon::{Icon, icon};
use crate::ui::link::link;

/// What leads the line.
#[derive(Debug, Clone, Copy, PartialEq)]
pub enum Mark {
    None,
    /// The red dot of an important mail; the words in the text's colour.
    Important,
    /// The account's dot: unread on the server.
    Unread,
    Icon(Icon),
}

pub struct Line<Message> {
    look: Look,
    mark: Mark,
    words: String,
    /// After a dash, the words' colour faint (`.rcline`).
    dash: bool,
    links: Vec<(String, Option<Message>)>,
}

pub fn line<Message>(look: Look, words: impl Into<String>) -> Line<Message> {
    Line {
        look,
        mark: Mark::None,
        words: words.into(),
        dash: false,
        links: Vec::new(),
    }
}

impl<Message> Line<Message> {
    pub fn mark(mut self, mark: Mark) -> Self {
        self.mark = mark;
        self
    }

    /// A link after the words: "Régler", "Ouvrir dans Gmail"; another
    /// after a dot.
    pub fn link(mut self, label: impl Into<String>, on_press: Option<Message>) -> Self {
        self.links.push((label.into(), on_press));
        self
    }

    /// Its links after a dash, its words faint: a line about the mail
    /// rather than a fact of it (`.rcline`).
    pub fn dash(mut self) -> Self {
        self.dash = true;
        self
    }
}

fn dot<'a, Message: 'a>(colour: Color, size: f32) -> Element<'a, Message> {
    container(Space::new().width(size).height(size))
        .style(move |_| container::Style {
            background: Some(colour.into()),
            border: Border::default().rounded(size / 2.0),
            ..container::Style::default()
        })
        .into()
}

impl<'a, Message: Clone + 'a> From<Line<Message>> for Element<'a, Message> {
    fn from(l: Line<Message>) -> Self {
        let t = l.look.t;
        let (size, font, ink) = match l.mark {
            Mark::Important => (13.0, fonts::MANROPE_SEMIBOLD, t.text),
            Mark::Unread => (12.5, fonts::MANROPE, t.faint),
            _ if l.dash => (12.5, fonts::MANROPE, t.faint),
            Mark::None | Mark::Icon(_) => (13.0, fonts::MANROPE, t.text2),
        };
        let mut content = row![].spacing(7).align_y(Alignment::Center);
        match l.mark {
            Mark::None => {}
            Mark::Important => content = content.push(dot(t.important, 8.0)),
            Mark::Unread => content = content.push(dot(l.look.accent.acc, 7.0)),
            Mark::Icon(i) => {
                content = content.push(icon(i, if l.dash { 14.0 } else { 15.0 }, t.faint))
            }
        }
        content = content.push(
            text(l.words)
                .size(size)
                .line_height(1.45)
                .font(font)
                .color(ink),
        );
        let dash = l.dash;
        for (n, (label, on_press)) in l.links.into_iter().enumerate() {
            let between = match (n, l.dash) {
                (0, true) => Some("—"),
                (0, false) => None,
                _ => Some("·"),
            };
            if let Some(between) = between {
                content = content.push(text(between).size(size).color(ink));
            }
            content = content.push(link(l.look, label).size(12.5).on_press_maybe(on_press));
        }
        if dash {
            content.wrap().vertical_spacing(2).into()
        } else {
            content.into()
        }
    }
}
