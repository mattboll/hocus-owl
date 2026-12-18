//! `Strip`: a framed line of a sheet, its title and its words at the left,
//! its button at the right (the mockup's `.kill` and `.danger`): the
//! agents' switch, removing an account. [`strips`]: several under one
//! title, in one frame (`.all12`): what holds for every account.

use iced::widget::{Row, Space, column, container, row, text};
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

impl<'a, Message: 'a> Strip<'a, Message> {
    /// Its words and its button, without a frame. Among others
    /// (`grouped`), a strip cut off says so by its title's colour alone
    /// (`.all12 .kill.cut b`).
    fn inside(self, grouped: bool) -> Row<'a, Message> {
        let t = self.look.t;
        let title = if grouped && self.tone == Tone::Cut {
            t.stuck_t
        } else {
            t.text
        };
        let mut words = column![
            text(self.title)
                .size(13.5)
                .line_height(1.4)
                .font(fonts::MANROPE_BOLD)
                .color(title)
        ]
        .spacing(2)
        .width(Length::Fill);
        if let Some(line) = self.line {
            words = words.push(
                text(line)
                    .size(13.0)
                    .line_height(1.45)
                    .font(fonts::MANROPE)
                    .color(t.text2),
            );
        }
        let mut inside = row![words].spacing(12).align_y(Alignment::Center);
        if let Some(action) = self.action {
            inside = inside.push(action);
        }
        inside
    }
}

impl<'a, Message: 'a> From<Strip<'a, Message>> for Element<'a, Message> {
    fn from(s: Strip<'a, Message>) -> Self {
        let t = s.look.t;
        let (background, rim) = match s.tone {
            Tone::Plain => (None, t.rim),
            Tone::Cut => (Some(t.stuck_bg), Color::TRANSPARENT),
            Tone::Danger => (None, t.stuck_t),
        };
        container(s.inside(false))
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

/// `strips` under `title` in one frame, on the sidebar's ground, a rule
/// between two of them: as many as there are.
pub fn strips<'a, Message: 'a>(
    look: Look,
    title: impl Into<String>,
    strips: impl IntoIterator<Item = Strip<'a, Message>>,
) -> Element<'a, Message> {
    let t = look.t;
    let mut all = column![
        container(
            text(title.into())
                .size(12.5)
                .line_height(1.45)
                .font(fonts::MANROPE_BOLD)
                .color(t.dim)
        )
        .padding(iced::Padding::default().top(9.0).bottom(3.0))
    ];
    for (n, strip) in strips.into_iter().enumerate() {
        if n > 0 {
            let rule = t.div;
            all = all.push(container(Space::new().width(Length::Fill).height(1)).style(
                move |_| container::Style {
                    background: Some(rule.into()),
                    ..container::Style::default()
                },
            ));
        }
        all = all.push(container(strip.inside(true)).padding([10, 0]));
    }
    container(all)
        .width(Length::Fill)
        .padding([4, 14])
        .style(move |_| container::Style {
            background: Some(t.side.into()),
            border: Border::default().rounded(12.0).color(t.rim).width(1.0),
            ..container::Style::default()
        })
        .into()
}
