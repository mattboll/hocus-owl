//! A list's line and its marks (opening.md, section 6.4.2): every line
//! of a list (a row, a fold's head, a fold's mail) lies edge to edge on a
//! hairline. The unread is the account's rail flush left, unbroken down a
//! run of unread lines, its colour fading across the line from it; the
//! open line is a band of the account's colour edged above and below,
//! the reader's paper entering it as a notch; a checked line is a ring.

use iced::advanced::mouse;
use iced::gradient::Linear;
use iced::widget::canvas::{self, Frame, Geometry, Path};
use iced::widget::{Space, button, canvas as draw, container, stack};
use iced::{
    Alignment, Background, Border, Color, Degrees, Element, Gradient, Length, Point, Rectangle,
    Renderer, Theme,
};

use crate::theme::Look;

/// The unread's rail.
pub const RAIL: f32 = 4.0;
/// The open band's edges, above and below.
const BRIM: f32 = 1.5;
/// The checked ring.
const RING: f32 = 2.0;
/// The notch: the reader's paper entering the open band, 12 px deep and
/// 26 px tall.
const NOTCH: (f32, f32) = (12.0, 26.0);
/// Where the unread's fade is gone, of the line's width.
const FADE: f32 = 0.6;

/// What a line shows of its state.
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq)]
pub struct Marks {
    pub unread: bool,
    pub open: bool,
    pub checked: bool,
    /// Its hairline below: an open fold's head and mails have none, the
    /// fold's end draws it.
    pub rule: bool,
}

/// A line's button ground: the keys' cursor, else the pointer's over it.
/// The marks are under it, so either shows over them.
pub fn ground(look: Look, cursor: bool, status: button::Status) -> Option<Background> {
    if cursor {
        Some(look.t.sel.into())
    } else if matches!(status, button::Status::Hovered | button::Status::Pressed) {
        Some(look.t.hover.into())
    } else {
        None
    }
}

/// `body` (the line's button) on its marks.
pub fn marked<'a, Message: 'a>(
    look: Look,
    marks: Marks,
    body: impl Into<Element<'a, Message>>,
) -> Element<'a, Message> {
    let m = look.marks();
    let under: Option<Background> = if marks.open {
        Some(m.band.into())
    } else if marks.unread {
        let clear = Color { a: 0.0, ..m.wash };
        Some(
            Gradient::Linear(
                Linear::new(Degrees(90.0))
                    .add_stop(0.0, m.wash)
                    .add_stop(FADE, clear),
            )
            .into(),
        )
    } else {
        None
    };
    let fill = || Space::new().width(Length::Fill).height(Length::Fill);
    let bar = |width: Length, height: Length, colour: Color| {
        container(Space::new().width(width).height(height)).style(move |_| container::Style {
            background: Some(colour.into()),
            ..container::Style::default()
        })
    };
    let mut layers = stack![
        container(fill()).style(move |_| container::Style {
            background: under,
            ..container::Style::default()
        }),
        body.into(),
    ]
    .width(Length::Fill)
    .height(Length::Fill);
    if marks.open {
        layers = layers
            .push(bar(Length::Fill, Length::Fixed(BRIM), m.brim))
            .push(
                container(bar(Length::Fill, Length::Fixed(BRIM), m.brim))
                    .height(Length::Fill)
                    .align_y(Alignment::End),
            )
            .push(
                container(draw(Notch(look.t.paper)).width(NOTCH.0).height(NOTCH.1))
                    .width(Length::Fill)
                    .height(Length::Fill)
                    .align_x(Alignment::End)
                    .align_y(Alignment::Center),
            );
    } else {
        if marks.rule {
            layers = layers.push(
                container(bar(Length::Fill, Length::Fixed(1.0), look.t.div))
                    .height(Length::Fill)
                    .align_y(Alignment::End),
            );
        }
        if marks.unread {
            layers = layers.push(bar(Length::Fixed(RAIL), Length::Fill, m.edge));
        }
    }
    if marks.checked {
        let ring = m.ring;
        layers = layers.push(container(fill()).style(move |_| container::Style {
            border: Border::default().width(RING).color(ring),
            ..container::Style::default()
        }));
    }
    layers.into()
}

/// The reader's paper entering the open band: a triangle pointing left.
struct Notch(Color);

impl<Message> canvas::Program<Message> for Notch {
    type State = ();

    fn draw(
        &self,
        _state: &(),
        renderer: &Renderer,
        _theme: &Theme,
        bounds: Rectangle,
        _cursor: mouse::Cursor,
    ) -> Vec<Geometry> {
        let mut frame = Frame::new(renderer, bounds.size());
        let (w, h) = (bounds.width, bounds.height);
        let notch = Path::new(|p| {
            p.move_to(Point::new(w, 0.0));
            p.line_to(Point::new(0.0, h / 2.0));
            p.line_to(Point::new(w, h));
            p.close();
        });
        frame.fill(&notch, self.0);
        vec![frame.into_geometry()]
    }
}
