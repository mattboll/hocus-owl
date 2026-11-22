//! What draws a progress, where the look draws (the mockup's `.ring`,
//! `.spin`, `.prog`): the copy's ring, the connecting spinner on a canvas;
//! the copy panel's bar from containers.

use std::f32::consts::PI;

use iced::advanced::mouse;
use iced::widget::canvas::{self, Frame, Geometry, Path, Stroke, path::Arc};
use iced::widget::{Space, container, stack};
use iced::{Border, Color, Element, Length, Point, Radians, Rectangle, Renderer, Theme};

/// The ring's circle: the mockup's mask keeps 4.5 to 8 px of a 16 px disc.
struct Ring {
    done: f32,
    colour: Color,
    track: Color,
}

impl<Message> canvas::Program<Message> for Ring {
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
        let side = bounds.width.min(bounds.height);
        let center = frame.center();
        let width = side * 3.5 / 16.0;
        let radius = side / 2.0 - width / 2.0;
        frame.stroke(
            &Path::circle(center, radius),
            Stroke::default().with_color(self.track).with_width(width),
        );
        if self.done > 0.0 {
            let start = -PI / 2.0;
            let arc = Path::new(|b| {
                b.arc(Arc {
                    center,
                    radius,
                    start_angle: Radians(start),
                    end_angle: Radians(start + 2.0 * PI * self.done.min(1.0)),
                });
            });
            frame.stroke(
                &arc,
                Stroke::default().with_color(self.colour).with_width(width),
            );
        }
        vec![frame.into_geometry()]
    }
}

/// The copy's ring, `percent` of it in `colour` over `track`.
pub fn ring<'a, Message: 'a>(
    percent: u64,
    size: f32,
    colour: Color,
    track: Color,
) -> Element<'a, Message> {
    canvas::Canvas::new(Ring {
        done: percent.min(100) as f32 / 100.0,
        colour,
        track,
    })
    .width(size)
    .height(size)
    .into()
}

/// The spinner: a 2 px circle, a quarter of it in the colour, turned by
/// `turn` (0 to 1).
struct Spinner {
    turn: f32,
    colour: Color,
    track: Color,
}

impl<Message> canvas::Program<Message> for Spinner {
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
        let side = bounds.width.min(bounds.height);
        let center = Point::new(bounds.width / 2.0, bounds.height / 2.0);
        let radius = side / 2.0 - 1.0;
        let stroke = |colour| Stroke::default().with_color(colour).with_width(2.0);
        frame.stroke(&Path::circle(center, radius), stroke(self.track));
        let start = -3.0 * PI / 4.0 + 2.0 * PI * self.turn;
        let arc = Path::new(|b| {
            b.arc(Arc {
                center,
                radius,
                start_angle: Radians(start),
                end_angle: Radians(start + PI / 2.0),
            });
        });
        frame.stroke(&arc, stroke(self.colour));
        vec![frame.into_geometry()]
    }
}

/// How long the spinner takes to turn once (the mockup's `.8s`).
pub const SPIN_SECONDS: f32 = 0.8;

pub fn spinner<'a, Message: 'a>(
    turn: f32,
    size: f32,
    colour: Color,
    track: Color,
) -> Element<'a, Message> {
    canvas::Canvas::new(Spinner {
        turn,
        colour,
        track,
    })
    .width(size)
    .height(size)
    .into()
}

/// A 4 px bar, `done` (0 to 1) of it in `colour` over `track`.
pub fn bar<'a, Message: 'a>(done: f32, colour: Color, track: Color) -> Element<'a, Message> {
    let done = done.clamp(0.0, 1.0);
    let piece = move |colour: Color| {
        move |_: &Theme| container::Style {
            background: Some(colour.into()),
            border: Border::default().rounded(2.0),
            ..container::Style::default()
        }
    };
    let filled: Element<'a, Message> = if done > 0.0 {
        container(Space::new().width(Length::Fill).height(4))
            .width(Length::FillPortion((done * 1000.0).round().max(1.0) as u16))
            .style(piece(colour))
            .into()
    } else {
        Space::new().width(0).height(4).into()
    };
    let rest = Space::new()
        .width(Length::FillPortion(((1.0 - done) * 1000.0).round() as u16))
        .height(4);
    stack![
        container(Space::new().width(Length::Fill).height(4))
            .width(Length::Fill)
            .style(piece(track)),
        iced::widget::row![filled, rest].width(Length::Fill),
    ]
    .into()
}
