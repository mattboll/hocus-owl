//! `Place`: a line of the sidebar that shows a list or does a thing (the
//! mockup's `.place`): its icon, its name, its count; the list shown in
//! the account's wash.

use iced::widget::{button as stock, row, text};
use iced::{Alignment, Border, Color, Element, Length};

use crate::fonts;
use crate::theme::Look;
use crate::ui::icon::{Icon, icon};
use crate::ui::text as cut;

/// How a place's count reads.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Count {
    Plain,
    /// An important mail unread: red.
    Important,
    /// Something waits that the user should see (Boîte d'envoi): the
    /// warning's colour.
    Warning,
}

pub struct Place<Message> {
    look: Look,
    icon: Icon,
    icon_size: f32,
    name: String,
    count: Option<(String, Count)>,
    current: bool,
    on_press: Option<Message>,
}

pub fn place<Message>(look: Look, icon: Icon, name: impl Into<String>) -> Place<Message> {
    Place {
        look,
        icon,
        icon_size: 17.0,
        name: name.into(),
        count: None,
        current: false,
        on_press: None,
    }
}

impl<Message> Place<Message> {
    /// Its count, as the language writes it (`48 213`).
    pub fn count(mut self, n: impl Into<String>, tone: Count) -> Self {
        self.count = Some((n.into(), tone));
        self
    }

    /// The list shown.
    pub fn current(mut self, current: bool) -> Self {
        self.current = current;
        self
    }

    /// An action rather than a list ("Régler", "+"): the mockup's 16 px
    /// icon.
    pub fn action(mut self) -> Self {
        self.icon_size = 16.0;
        self
    }

    pub fn on_press(mut self, message: Message) -> Self {
        self.on_press = Some(message);
        self
    }
}

impl<'a, Message: Clone + 'a> From<Place<Message>> for Element<'a, Message> {
    fn from(p: Place<Message>) -> Self {
        let look = p.look;
        let t = look.t;
        let (ink, mark, font) = if p.current {
            (t.text, look.accent.text, fonts::MANROPE_BOLD)
        } else {
            (t.text2, t.text2, fonts::MANROPE)
        };
        let mut body = row![
            icon(p.icon, p.icon_size, mark),
            cut::text(p.name)
                .size(13.5)
                .line_height(1.2)
                .font(font)
                .color(ink)
                .width(Length::Fill),
        ]
        .spacing(9)
        .height(Length::Fill)
        .align_y(Alignment::Center);
        if let Some((n, tone)) = p.count {
            let (colour, font) = match tone {
                Count::Plain => (t.faint, fonts::MANROPE),
                Count::Important => (t.important, fonts::MANROPE_BOLD),
                Count::Warning => (t.stuck_t, fonts::MANROPE_BOLD),
            };
            body = body.push(text(n).size(12.0).font(font).color(colour));
        }
        let current = p.current;
        let wash = look.accent.bg;
        stock(body)
            .height(32)
            .padding([0, 8])
            .width(Length::Fill)
            .on_press_maybe(p.on_press)
            .style(move |_, status| {
                let background = match (current, status) {
                    (true, _) => wash,
                    (_, stock::Status::Hovered | stock::Status::Pressed) => t.hover,
                    _ => Color::TRANSPARENT,
                };
                stock::Style {
                    background: Some(background.into()),
                    text_color: ink,
                    border: Border::default().rounded(8.0),
                    ..stock::Style::default()
                }
            })
            .into()
    }
}
