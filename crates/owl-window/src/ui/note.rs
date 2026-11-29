//! `Note`: a line in a box, inside a sheet: what happened, in a tint
//! (the mockup's `.okline`, `.errline`, `.survey` and `.waitbox`): signed
//! in, refused, being looked at, waited for. It states; it does not
//! reassure.

use iced::widget::{container, row, text};
use iced::{Alignment, Border, Element, Length, Padding};

use crate::fonts;
use crate::theme::Look;
use crate::ui::icon::{Icon, icon};
use crate::ui::spinner::spinner;

/// What a note says.
#[derive(Debug, Clone, Copy, PartialEq)]
pub enum Kind {
    /// Done, in green: "Connecté à …" (`.okline`).
    Done,
    /// Refused, in the warning's colours, under the fields (`.errline`).
    Refused,
    /// A fact found, on a soft tint (`.survey`, done).
    Found,
    /// Under way, at the spinner's phase, on a soft tint (`.survey`).
    Busy(Option<f32>),
    /// Waited for, outside hocus-owl (`.waitbox`), at the spinner's
    /// phase.
    Waiting(Option<f32>),
    /// A fact counted, on a soft tint, no mark (`.apartn`).
    Plain,
}

pub struct Note<'a, Message> {
    look: Look,
    kind: Kind,
    words: Element<'a, Message>,
}

pub fn note<'a, Message: 'a>(
    look: Look,
    kind: Kind,
    words: impl Into<String>,
) -> Note<'a, Message> {
    let t = look.t;
    let (size, ink) = match kind {
        Kind::Found | Kind::Busy(_) | Kind::Plain => (12.5, t.text2),
        Kind::Refused => (13.0, t.text),
        Kind::Done => (13.0, t.text2),
        Kind::Waiting(_) => (13.5, t.text2),
    };
    Note {
        look,
        kind,
        words: text(words.into())
            .size(size)
            .line_height(1.45)
            .font(fonts::MANROPE)
            .color(ink)
            .into(),
    }
}

impl<'a, Message: 'a> Note<'a, Message> {
    /// Words of its own: a part in bold.
    pub fn words(mut self, words: impl Into<Element<'a, Message>>) -> Self {
        self.words = words.into();
        self
    }
}

impl<'a, Message: 'a> From<Note<'a, Message>> for Element<'a, Message> {
    fn from(n: Note<'a, Message>) -> Self {
        let t = n.look.t;
        let look = n.look;
        let (mark, background, rim, padding, radius, gap): (
            Option<Element<'a, Message>>,
            _,
            _,
            _,
            _,
            _,
        ) = match n.kind {
            Kind::Done => (
                Some(icon(Icon::Check, 16.0, t.back_t)),
                Some(t.back_bg),
                None,
                Padding::from([9, 12]),
                10.0,
                8,
            ),
            Kind::Refused => (
                Some(icon(Icon::Warn, 16.0, t.stuck_t)),
                Some(t.stuck_bg),
                None,
                Padding::from([10, 12]),
                10.0,
                10,
            ),
            Kind::Found => (
                Some(icon(Icon::Check, 15.0, t.back_t)),
                Some(t.soft),
                None,
                Padding::from([9, 12]),
                10.0,
                10,
            ),
            Kind::Busy(phase) => (
                Some(spinner(look, phase)),
                Some(t.soft),
                None,
                Padding::from([9, 12]),
                10.0,
                10,
            ),
            // The mockup's rim is dashed; iced draws it solid.
            Kind::Waiting(phase) => (
                Some(spinner(look, phase)),
                None,
                Some(t.ctlrim),
                Padding::from(14),
                12.0,
                12,
            ),
            Kind::Plain => (None, Some(t.soft), None, Padding::from([10, 12]), 10.0, 0),
        };
        let align = if n.kind == Kind::Refused {
            Alignment::Start
        } else {
            Alignment::Center
        };
        let mut line = row![].spacing(gap).align_y(align);
        if let Some(mark) = mark {
            line =
                line.push(container(mark).padding(
                    Padding::default().top(if n.kind == Kind::Refused { 1.0 } else { 0.0 }),
                ));
        }
        container(line.push(container(n.words).width(Length::Fill)))
            .width(Length::Fill)
            .padding(padding)
            .style(move |_| container::Style {
                background: background.map(Into::into),
                border: match rim {
                    Some(rim) => Border::default().rounded(radius).color(rim).width(1.0),
                    None => Border::default().rounded(radius),
                },
                ..container::Style::default()
            })
            .into()
    }
}
