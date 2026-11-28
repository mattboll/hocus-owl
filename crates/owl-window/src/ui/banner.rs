//! `Banner`: under the header, what happened and what to do about it
//! (the mockup's `.bn`): information, a warning, or done; its title, a
//! line, its actions. No reassurance: a banner states and offers.

use iced::widget::{Space, column, container, row, text};
use iced::{Alignment, Border, Color, Element, Length, Padding};

use crate::fonts;
use crate::theme::Look;
use crate::ui::icon::{Icon, icon};

/// What a banner says.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Tone {
    Info,
    /// Information, the network gone: the sidebar's crossed-out cloud
    /// rather than the "i" (the mockup's offline banner).
    Offline,
    Warning,
    Done,
}

pub struct Banner<'a, Message> {
    look: Look,
    tone: Tone,
    title: String,
    line: Option<String>,
    actions: Vec<Element<'a, Message>>,
}

pub fn banner<'a, Message>(
    look: Look,
    tone: Tone,
    title: impl Into<String>,
) -> Banner<'a, Message> {
    Banner {
        look,
        tone,
        title: title.into(),
        line: None,
        actions: Vec::new(),
    }
}

impl<'a, Message> Banner<'a, Message> {
    /// A line under the title: the case, in plain words.
    pub fn line(mut self, line: impl Into<String>) -> Self {
        self.line = Some(line.into());
        self
    }

    /// An action, a small button (`ui::button(…).small()`).
    pub fn action(mut self, action: impl Into<Element<'a, Message>>) -> Self {
        self.actions.push(action.into());
        self
    }
}

impl<'a, Message: 'a> From<Banner<'a, Message>> for Element<'a, Message> {
    fn from(b: Banner<'a, Message>) -> Self {
        let t = b.look.t;
        let (background, mark, sign) = match b.tone {
            Tone::Info => (t.soft, t.dim, Icon::Info),
            Tone::Offline => (t.soft, t.dim, Icon::CloudOff),
            Tone::Warning => (t.stuck_bg, t.stuck_t, Icon::Warn),
            Tone::Done => (t.back_bg, t.back_t, Icon::Check),
        };
        // Both wrap: a banner's case is said whole.
        let mut words = column![
            text(b.title)
                .size(13.5)
                .line_height(1.45)
                .font(fonts::MANROPE_BOLD)
                .color(t.text)
        ]
        .spacing(2);
        if let Some(line) = b.line {
            words = words.push(
                text(line)
                    .size(13.0)
                    .line_height(1.45)
                    .font(fonts::MANROPE)
                    .color(t.text2),
            );
        }
        let actions = row(b.actions).spacing(6).align_y(Alignment::Center);
        let body = row![
            container(icon(sign, 18.0, mark)).padding(Padding::default().top(1.0)),
            words.width(Length::Fill),
            actions,
        ]
        .spacing(12)
        .align_y(Alignment::Start);
        let divider = t.div;
        column![
            container(body)
                .padding([10, 16])
                .width(Length::Fill)
                .style(move |_| container::Style {
                    background: Some(background.into()),
                    ..container::Style::default()
                }),
            rule(divider),
        ]
        .into()
    }
}

/// A 1 px line across: the mockup's `border-bottom: 1px solid var(--div)`.
pub fn rule<'a, Message: 'a>(colour: Color) -> Element<'a, Message> {
    container(Space::new().width(Length::Fill).height(1))
        .style(move |_| container::Style {
            background: Some(colour.into()),
            border: Border::default(),
            ..container::Style::default()
        })
        .into()
}
