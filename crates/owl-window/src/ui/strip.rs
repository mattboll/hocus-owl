//! `Strip`: a framed line of a sheet, its title and its words at the left,
//! its button at the right (the mockup's `.kill` and `.danger`): the
//! agents' switch, removing an account.

use iced::widget::{column, container, row, text};
use iced::{Alignment, Border, Color, Element, Length};

use crate::fonts;
use crate::theme::Look;

/// How a strip reads.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Tone {
    /// Framed by the rim: "Les agents, dans tous les comptes".
    Plain,
    /// Tinted with the warning, no frame: the agents cut off (`.kill.cut`).
    Cut,
    /// Framed in the warning's colour: removing (`.danger`).
    Danger,
}

pub struct Strip<'a, Message> {
    look: Look,
    tone: Tone,
    title: String,
    line: Option<String>,
    action: Option<Element<'a, Message>>,
}

pub fn strip<'a, Message>(look: Look, tone: Tone, title: impl Into<String>) -> Strip<'a, Message> {
    Strip {
        look,
        tone,
        title: title.into(),
        line: None,
        action: None,
    }
}

impl<'a, Message> Strip<'a, Message> {
    /// Its words under the title.
    pub fn line(mut self, line: impl Into<String>) -> Self {
        self.line = Some(line.into());
        self
    }

    /// The button at the right.
    pub fn action(mut self, action: impl Into<Element<'a, Message>>) -> Self {
        self.action = Some(action.into());
        self
    }
}

impl<'a, Message: 'a> From<Strip<'a, Message>> for Element<'a, Message> {
    fn from(s: Strip<'a, Message>) -> Self {
        let t = s.look.t;
        let mut words = column![
            text(s.title)
                .size(13.5)
                .line_height(1.4)
                .font(fonts::MANROPE_BOLD)
                .color(t.text)
        ]
        .spacing(2)
        .width(Length::Fill);
        if let Some(line) = s.line {
            words = words.push(
                text(line)
                    .size(13.0)
                    .line_height(1.45)
                    .font(fonts::MANROPE)
                    .color(t.text2),
            );
        }
        let mut inside = row![words].spacing(12).align_y(Alignment::Center);
        if let Some(action) = s.action {
            inside = inside.push(action);
        }
        let (background, rim) = match s.tone {
            Tone::Plain => (None, t.rim),
            Tone::Cut => (Some(t.stuck_bg), Color::TRANSPARENT),
            Tone::Danger => (None, t.stuck_t),
        };
        container(inside)
            .width(Length::Fill)
            .padding([11, 14])
            .style(move |_| container::Style {
                background: background.map(Into::into),
                border: Border::default().rounded(12.0).color(rim).width(1.0),
                ..container::Style::default()
            })
            .into()
    }
}
