//! `Suspect`: the box above a suspicious mail's body (the mockup's
//! `.susp`, S31): both checks failed, each fact on its line, the domains
//! set as code. One check alone is a [`Line`](crate::ui::line), never
//! this box (choice 8).

use iced::widget::text::Span;
use iced::widget::{column, container, rich_text, row, span};
use iced::{Alignment, Border, Element, Length};

use crate::fonts;
use crate::theme::Look;
use crate::ui::icon::{Icon, icon};

/// What marks the code in a fact's words: `"mène à \u{1}x.example\u{1}."`.
pub const CODE: char = '\u{1}';

pub struct Suspect {
    look: Look,
    title: String,
    facts: Vec<String>,
}

pub fn suspect(look: Look, title: impl Into<String>) -> Suspect {
    Suspect {
        look,
        title: title.into(),
        facts: Vec::new(),
    }
}

impl Suspect {
    /// A fact, its code between two [`CODE`]s.
    pub fn fact(mut self, words: impl Into<String>) -> Self {
        self.facts.push(words.into());
        self
    }
}

/// `words`' spans: what lies between two [`CODE`]s as code.
pub fn spans<'a>(look: Look, words: &str, size: f32) -> Vec<Span<'a, (), iced::Font>> {
    let t = look.t;
    words
        .split(CODE)
        .enumerate()
        .filter(|(_, piece)| !piece.is_empty())
        .map(|(n, piece)| {
            let piece = span(piece.to_owned()).size(size);
            if n % 2 == 1 {
                piece
                    .font(fonts::MANROPE_BOLD)
                    .color(t.text)
                    .background(t.soft)
                    .border(Border::default().rounded(4.0))
            } else {
                piece.font(fonts::MANROPE).color(t.text2)
            }
        })
        .collect()
}

impl<'a, Message: 'a> From<Suspect> for Element<'a, Message> {
    fn from(s: Suspect) -> Self {
        let t = s.look.t;
        let mut facts = column![
            iced::widget::text(s.title)
                .size(14.0)
                .font(fonts::MANROPE_BOLD)
                .color(t.stuck_t)
        ]
        .spacing(3);
        for fact in &s.facts {
            facts = facts.push(
                row![
                    iced::widget::text("•").size(13.0).color(t.text2),
                    rich_text(spans(s.look, fact, 13.0))
                        .line_height(1.45)
                        .width(Length::Fill),
                ]
                .spacing(8),
            );
        }
        let background = t.stuck_bg;
        container(
            row![
                icon(Icon::Shield, 20.0, t.stuck_t),
                facts.width(Length::Fill)
            ]
            .spacing(12)
            .align_y(Alignment::Start),
        )
        .width(Length::Fill)
        .padding([12, 14])
        .style(move |_| container::Style {
            background: Some(background.into()),
            border: Border::default().rounded(12.0),
            ..container::Style::default()
        })
        .into()
    }
}
