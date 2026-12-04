//! `Wheel`: a scrollable's wheel step and touchpad momentum as GTK's.
//!
//! A notch: iced moves 60 px whatever the pane's height, which reads slow
//! in a tall reader (opening.md, section 6.4.1). GTK 4's scrolled windows,
//! the rest of the desktop, move `page ^ (2/3)` (`get_wheel_detent_scroll_step`
//! in gtkscrolledwindow.c): 79 px in a 700 px pane, 100 in a 1000 px one,
//! about what a browser's three lines of text are. A notch here is turned
//! into that many pixels before the scrollable sees it.
//!
//! A touchpad (#185): its pixels pass as they come, as in GTK, and when
//! the fingers lift the pane carries on, slowing down, as GTK's kinetic
//! scrolling does; iced's scrollable stops at the last motion. iced's
//! `WheelScrolled` carries no touch phase, so the lift is a short silence
//! after the pixels, or the empty delta winit sends on Wayland's
//! `axis_stop`. A new touch, a notch, a key or a click stops the carry;
//! the desktop's reduced motion has none.

use std::collections::VecDeque;
use std::time::{Duration, Instant};

use iced::advanced::layout::{self, Layout};
use iced::advanced::widget::{self, Tree, Widget};
use iced::advanced::{Clipboard, Shell, overlay, renderer};
use iced::window::RedrawRequest;
use iced::{
    Element, Event, Length, Point, Rectangle, Size, Vector, keyboard, mouse, touch, window,
};

use crate::ui::motion::Pace;

/// What a notch moves in a pane `height` tall, in logical pixels.
pub fn step(height: f32) -> f32 {
    height.max(1.0).powf(2.0 / 3.0)
}

/// How fast a carry slows down, as GTK 4's kinetic scrolling: its speed
/// falls e-fold every quarter of a second, so a flick carries the pane a
/// quarter of its speed in pixels (2000 px/s, 500 px).
const FRICTION: f32 = 4.0;
/// The silence after a touchpad's pixels taken as the fingers' lift:
/// longer than the gap between two of its events (8 to 16 ms), short
/// enough not to show.
const LIFT: Duration = Duration::from_millis(50);
/// The last moves of the fingers their speed is measured over, as GTK.
const SPAN: Duration = Duration::from_millis(150);
/// Below this speed, in pixels a second, the pane rests: less than a
/// pixel a frame at 60 Hz.
const REST: f32 = 20.0;
/// No faster: two events a millisecond apart do not throw the pane.
const FASTEST: f32 = 10_000.0;

/// `content` (a scrollable), its wheel's notches stepping as GTK's and a
/// touchpad's flick carrying on.
pub fn wheel<'a, Message, Theme, Renderer>(
    content: impl Into<Element<'a, Message, Theme, Renderer>>,
) -> Wheel<'a, Message, Theme, Renderer> {
    Wheel {
        content: content.into(),
        still: false,
        pace: Pace::system(),
    }
}

pub struct Wheel<'a, Message, Theme, Renderer> {
    content: Element<'a, Message, Theme, Renderer>,
    /// The desktop's reduced motion: no carry.
    still: bool,
    pace: Pace,
}

impl<Message, Theme, Renderer> Wheel<'_, Message, Theme, Renderer> {
    /// The desktop's reduced motion: the pane stops with the fingers.
    pub fn still(mut self, still: bool) -> Self {
        self.still = still;
        self
    }

    /// The clock the carry runs on: a test's, moved by hand.
    pub fn pace(mut self, pace: Pace) -> Self {
        self.pace = pace;
        self
    }
}

/// Where a touchpad's scroll stands.
#[derive(Debug, Default)]
enum Kinetic {
    #[default]
    Rest,
    /// Fingers on the touchpad: their last moves, oldest first, and where
    /// the pointer was.
    Touching {
        moves: VecDeque<(Instant, Vector)>,
        at: Point,
    },
    /// Fingers lifted: the pane carries on from `since` at `speed`,
    /// slowing down; `gone` is how far it went already.
    Carrying {
        since: Instant,
        speed: Vector,
        gone: Vector,
        at: Point,
    },
}

impl Kinetic {
    fn touch(&mut self, now: Instant, delta: Vector, at: Point) {
        match self {
            Kinetic::Touching { moves, at: was } => {
                moves.push_back((now, delta));
                while moves
                    .front()
                    .is_some_and(|(then, _)| now.saturating_duration_since(*then) > SPAN)
                {
                    moves.pop_front();
                }
                *was = at;
            }
            _ => {
                *self = Kinetic::Touching {
                    moves: VecDeque::from([(now, delta)]),
                    at,
                };
            }
        }
    }

    /// The fingers lifted at `now`: the pane carries on at their speed.
    fn lift(&mut self, now: Instant) {
        let Kinetic::Touching { moves, at } = self else {
            return;
        };
        let speed = speed(moves);
        *self = if length(speed) > REST {
            Kinetic::Carrying {
                since: now,
                speed,
                gone: Vector::ZERO,
                at: *at,
            }
        } else {
            Kinetic::Rest
        };
    }

    fn stop(&mut self) {
        *self = Kinetic::Rest;
    }

    /// A frame at `now`: how far the pane moves, while it carries on.
    fn frame(&mut self, now: Instant) -> Option<Vector> {
        if let Kinetic::Touching { moves, .. } = self
            && moves
                .back()
                .is_some_and(|(last, _)| now.saturating_duration_since(*last) >= LIFT)
        {
            self.lift(now);
        }
        let Kinetic::Carrying {
            since, speed, gone, ..
        } = self
        else {
            return None;
        };
        let decay = (-FRICTION * now.saturating_duration_since(*since).as_secs_f32()).exp();
        let went = *speed * ((1.0 - decay) / FRICTION);
        let by = went - *gone;
        *gone = went;
        if length(*speed) * decay < REST {
            self.stop();
        }
        Some(by)
    }

    /// When the next frame is needed: the lift's silence, or the carry's
    /// next step.
    fn next(&self) -> Option<RedrawRequest> {
        match self {
            Kinetic::Rest => None,
            Kinetic::Touching { moves, .. } => moves
                .back()
                .map(|(last, _)| RedrawRequest::At(*last + LIFT)),
            Kinetic::Carrying { .. } => Some(RedrawRequest::NextFrame),
        }
    }

    fn at(&self) -> Option<Point> {
        match self {
            Kinetic::Rest => None,
            Kinetic::Touching { at, .. } | Kinetic::Carrying { at, .. } => Some(*at),
        }
    }
}

/// The fingers' speed over their last moves, in pixels a second. Each
/// delta is what moved since the one before, so the first one's own
/// travel lies before the span measured.
fn speed(moves: &VecDeque<(Instant, Vector)>) -> Vector {
    let (Some((first, _)), Some((last, _))) = (moves.front(), moves.back()) else {
        return Vector::ZERO;
    };
    let span = last.saturating_duration_since(*first).as_secs_f32();
    if span <= 0.0 {
        return Vector::ZERO;
    }
    let moved = moves
        .iter()
        .skip(1)
        .fold(Vector::ZERO, |sum, (_, delta)| sum + *delta);
    let speed = moved * (1.0 / span);
    let fast = length(speed);
    if fast > FASTEST {
        speed * (FASTEST / fast)
    } else {
        speed
    }
}

fn length(v: Vector) -> f32 {
    v.x.hypot(v.y)
}

impl<Message, Theme, Renderer> Widget<Message, Theme, Renderer>
    for Wheel<'_, Message, Theme, Renderer>
where
    Renderer: iced::advanced::Renderer,
{
    fn tag(&self) -> widget::tree::Tag {
        widget::tree::Tag::of::<Kinetic>()
    }

    fn state(&self) -> widget::tree::State {
        widget::tree::State::new(Kinetic::default())
    }

    fn children(&self) -> Vec<Tree> {
        vec![Tree::new(&self.content)]
    }

    fn diff(&self, tree: &mut Tree) {
        tree.diff_children(std::slice::from_ref(&self.content));
    }

    fn size(&self) -> Size<Length> {
        self.content.as_widget().size()
    }

    fn size_hint(&self) -> Size<Length> {
        self.content.as_widget().size_hint()
    }

    fn layout(
        &mut self,
        tree: &mut Tree,
        renderer: &Renderer,
        limits: &layout::Limits,
    ) -> layout::Node {
        self.content
            .as_widget_mut()
            .layout(&mut tree.children[0], renderer, limits)
    }

    fn operate(
        &mut self,
        tree: &mut Tree,
        layout: Layout<'_>,
        renderer: &Renderer,
        operation: &mut dyn widget::Operation,
    ) {
        self.content
            .as_widget_mut()
            .operate(&mut tree.children[0], layout, renderer, operation);
    }

    fn update(
        &mut self,
        tree: &mut Tree,
        event: &Event,
        layout: Layout<'_>,
        cursor: mouse::Cursor,
        renderer: &Renderer,
        clipboard: &mut dyn Clipboard,
        shell: &mut Shell<'_, Message>,
        viewport: &Rectangle,
    ) {
        let kinetic = tree.state.downcast_mut::<Kinetic>();
        let now = self.pace.now();
        let bounds = layout.bounds();
        let stepped;
        let event = match event {
            Event::Mouse(mouse::Event::WheelScrolled {
                delta: mouse::ScrollDelta::Lines { x, y },
            }) => {
                kinetic.stop();
                let step = step(bounds.height);
                stepped = Event::Mouse(mouse::Event::WheelScrolled {
                    delta: mouse::ScrollDelta::Pixels {
                        x: x * step,
                        y: y * step,
                    },
                });
                &stepped
            }
            Event::Mouse(mouse::Event::WheelScrolled {
                delta: mouse::ScrollDelta::Pixels { x, y },
            }) => {
                if self.still {
                    kinetic.stop();
                } else if let Some(at) = cursor.position_over(bounds) {
                    // winit's lift on Wayland (`axis_stop`): nothing moved.
                    if *x == 0.0 && *y == 0.0 {
                        kinetic.lift(now);
                    } else {
                        kinetic.touch(now, Vector::new(*x, *y), at);
                    }
                }
                event
            }
            Event::Mouse(mouse::Event::ButtonPressed(_))
            | Event::Keyboard(keyboard::Event::KeyPressed { .. })
            | Event::Touch(touch::Event::FingerPressed { .. }) => {
                kinetic.stop();
                event
            }
            Event::Window(window::Event::RedrawRequested(_)) => {
                if self.still {
                    kinetic.stop();
                }
                if let Some(by) = kinetic.frame(now) {
                    let at = kinetic
                        .at()
                        .filter(|at| bounds.contains(*at))
                        .unwrap_or_else(|| bounds.center());
                    carry(
                        &mut self.content,
                        &mut tree.children[0],
                        by,
                        at,
                        layout,
                        renderer,
                        clipboard,
                        shell,
                        viewport,
                    );
                }
                event
            }
            event => event,
        };
        let next = tree.state.downcast_ref::<Kinetic>().next();
        self.content.as_widget_mut().update(
            &mut tree.children[0],
            event,
            layout,
            cursor,
            renderer,
            clipboard,
            shell,
            viewport,
        );
        if let Some(next) = next {
            shell.request_redraw_at(next);
        }
    }

    fn mouse_interaction(
        &self,
        tree: &Tree,
        layout: Layout<'_>,
        cursor: mouse::Cursor,
        viewport: &Rectangle,
        renderer: &Renderer,
    ) -> mouse::Interaction {
        self.content.as_widget().mouse_interaction(
            &tree.children[0],
            layout,
            cursor,
            viewport,
            renderer,
        )
    }

    fn draw(
        &self,
        tree: &Tree,
        renderer: &mut Renderer,
        theme: &Theme,
        style: &renderer::Style,
        layout: Layout<'_>,
        cursor: mouse::Cursor,
        viewport: &Rectangle,
    ) {
        self.content.as_widget().draw(
            &tree.children[0],
            renderer,
            theme,
            style,
            layout,
            cursor,
            viewport,
        );
    }

    fn overlay<'b>(
        &'b mut self,
        tree: &'b mut Tree,
        layout: Layout<'b>,
        renderer: &Renderer,
        viewport: &Rectangle,
        translation: Vector,
    ) -> Option<overlay::Element<'b, Message, Theme, Renderer>> {
        self.content.as_widget_mut().overlay(
            &mut tree.children[0],
            layout,
            renderer,
            viewport,
            translation,
        )
    }
}

/// One step of a carry, given to the scrollable as the touchpad's pixels
/// at `at`. Its own shell: the scrollable taking these pixels must not
/// capture the frame's event, which the window's other parts still need.
#[allow(clippy::too_many_arguments)]
fn carry<Message, Theme, Renderer>(
    content: &mut Element<'_, Message, Theme, Renderer>,
    tree: &mut Tree,
    by: Vector,
    at: Point,
    layout: Layout<'_>,
    renderer: &Renderer,
    clipboard: &mut dyn Clipboard,
    shell: &mut Shell<'_, Message>,
    viewport: &Rectangle,
) where
    Renderer: iced::advanced::Renderer,
{
    let event = Event::Mouse(mouse::Event::WheelScrolled {
        delta: mouse::ScrollDelta::Pixels { x: by.x, y: by.y },
    });
    let mut messages = Vec::new();
    let mut own = Shell::new(&mut messages);
    content.as_widget_mut().update(
        tree,
        &event,
        layout,
        mouse::Cursor::Available(at),
        renderer,
        clipboard,
        &mut own,
        viewport,
    );
    let layout_invalid = own.is_layout_invalid();
    let widgets_invalid = own.are_widgets_invalid();
    let redraw = own.redraw_request();
    drop(own);
    for message in messages {
        shell.publish(message);
    }
    if layout_invalid {
        shell.invalidate_layout();
    }
    if widgets_invalid {
        shell.invalidate_widgets();
    }
    shell.request_redraw_at(redraw);
}

impl<'a, Message, Theme, Renderer> From<Wheel<'a, Message, Theme, Renderer>>
    for Element<'a, Message, Theme, Renderer>
where
    Message: 'a,
    Theme: 'a,
    Renderer: iced::advanced::Renderer + 'a,
{
    fn from(wheel: Wheel<'a, Message, Theme, Renderer>) -> Self {
        Element::new(wheel)
    }
}

#[cfg(test)]
mod tests {
    use std::cell::Cell;
    use std::rc::Rc;

    use iced::widget::{Space, scrollable};

    use super::*;

    #[test]
    fn a_notch_steps_as_gtk_s() {
        assert_eq!(step(1000.0).round(), 100.0);
        assert_eq!(step(700.0).round(), 79.0);
        // More than iced's own 60 px in any pane over 465 px.
        assert!(step(470.0) > 60.0 && step(460.0) < 60.0);
    }

    /// Where the pane's offset was told, and at which frame.
    type Told = (u32, f32);

    /// A tall pane in a wheel, on a clock moved by hand: five touchpad
    /// moves of 20 px, 10 ms apart (2000 px/s), then `frames` frames 16 ms
    /// apart, `stop`'s event given at its frame. Each offset the pane tells, with
    /// the frame it was told in (0 for the fingers').
    fn flick(still: bool, frames: u32, stop: Option<(u32, Event)>) -> Vec<Told> {
        let pace = Pace::manual();
        let frame = Rc::new(Cell::new(0));
        let told = frame.clone();
        let pane = scrollable(Space::new().width(Length::Fill).height(20_000.0))
            .height(Length::Fill)
            .on_scroll(move |viewport| (told.get(), viewport.absolute_offset().y));
        let wheel = wheel(pane).still(still).pace(pace.clone());
        let mut ui = iced_test::Simulator::with_size(
            iced::Settings::default(),
            (400.0, 400.0),
            Element::<'_, Told>::from(wheel),
        );
        ui.point_at(Point::new(200.0, 200.0));
        for _ in 0..5 {
            ui.simulate([Event::Mouse(mouse::Event::WheelScrolled {
                delta: mouse::ScrollDelta::Pixels { x: 0.0, y: -20.0 },
            })]);
            pace.advance(Duration::from_millis(10));
        }
        for i in 1..=frames {
            frame.set(i);
            pace.advance(Duration::from_millis(16));
            if let Some((_, event)) = stop.as_ref().filter(|(at, _)| *at == i) {
                ui.simulate([event.clone()]);
            }
            ui.simulate([Event::Window(
                window::Event::RedrawRequested(Instant::now()),
            )]);
        }
        ui.into_messages().collect()
    }

    fn last(told: &[Told]) -> Told {
        *told.last().expect("the pane moved")
    }

    #[test]
    fn a_flick_carries_on_then_stops() {
        let told = flick(false, 200, None);
        let (_, touched) = told
            .iter()
            .copied()
            .take_while(|(f, _)| *f == 0)
            .last()
            .expect("the fingers moved it");
        assert_eq!(touched, 100.0);
        assert!(
            told.windows(2).all(|w| w[1].1 > w[0].1),
            "the offset only grows: {told:?}"
        );
        let carried = told.iter().filter(|(f, _)| *f > 0).count();
        assert!(carried > 30, "the pane carried on for {carried} frames");
        // 80 px over the 40 ms between the first and last moves: 2000
        // px/s, a quarter of which is carried, short of the last pixels.
        let (at, offset) = last(&told);
        assert!(
            (offset - touched - 2000.0 / FRICTION).abs() < 10.0,
            "carried {}",
            offset - touched
        );
        assert!(at < 150, "still moving at frame {at}");
    }

    #[test]
    fn a_key_a_click_or_a_notch_stops_the_carry() {
        for stop in [
            iced_test::simulator::press_key(keyboard::key::Named::ArrowDown, None),
            Event::Mouse(mouse::Event::ButtonPressed(mouse::Button::Left)),
            Event::Mouse(mouse::Event::WheelScrolled {
                delta: mouse::ScrollDelta::Lines { x: 0.0, y: 0.0 },
            }),
        ] {
            let told = flick(false, 100, Some((10, stop.clone())));
            let (at, _) = last(&told);
            assert!(at < 10, "{stop:?} left it moving at frame {at}");
        }
    }

    #[test]
    fn no_carry_with_reduced_motion() {
        let told = flick(true, 100, None);
        assert_eq!(last(&told), (0, 100.0));
    }
}
