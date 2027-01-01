//! A mail's page in the conversation (window-reading.md, section 6): the
//! reader's tiles drawn at their place, asked for as they come on screen
//! (512 px each); the pointer passed on in the page's coordinates, for
//! links and selection; a page wider than the pane scrolled sideways
//! (CONT-60). Nothing here draws the mail: its pixels are the reader's.

use std::collections::{BTreeMap, HashSet};
use std::time::{Duration, Instant};

use iced::advanced::image::{self as image_api, Renderer as _};
use iced::advanced::layout::{self, Layout};
use iced::advanced::renderer::{self, Renderer as _};
use iced::advanced::widget::tree::{self, Tree};
use iced::advanced::widget::{self, Widget};
use iced::advanced::{Clipboard, Shell, mouse};
use iced::{Border, Color, Element, Event, Length, Rectangle, Size, keyboard, window};
use owl_reader::PointerKind;
use owl_reader::protocol::TILE_HEIGHT;

/// A tile the reader painted, ready to draw.
#[derive(Debug, Clone)]
pub struct Tile {
    pub handle: image_api::Handle,
    /// Its device pixels.
    pub w: u32,
    pub h: u32,
}

/// What the page asks of the window.
#[derive(Debug, Clone, PartialEq)]
pub enum PageEvent {
    /// The tiles covering `y..y + height` are on screen and missing.
    Paint {
        y: f32,
        height: f32,
    },
    Pointer {
        x: f32,
        y: f32,
        kind: PointerKind,
    },
    /// The page's width now: the mail is laid out again when it changed.
    Width(f32),
    /// Scroll the conversation by this much, for a focused link.
    Reveal(f32),
}

/// A page of `width` × `height` logical pixels, its tiles by their top.
pub struct Page<'a, Message> {
    width: f32,
    height: f32,
    scale: f32,
    tiles: &'a BTreeMap<u32, Tile>,
    asked: &'a HashSet<u32>,
    /// The width it was laid out at.
    laid_at: f32,
    /// A link is under the pointer.
    on_link: bool,
    /// A focused link's box to bring on screen.
    reveal: Option<owl_reader::Rect>,
    /// The box to reveal is centred when it is off screen (the find's).
    centre: bool,
    rim: Color,
    /// The desktop's double-click time.
    double_click: Duration,
    on: Box<dyn Fn(PageEvent) -> Message + 'a>,
}

/// GTK's `gtk-double-click-distance`, in pixels: GNOME has no setting
/// for it.
const DOUBLE_CLICK_DISTANCE: f32 = 5.0;

/// A press of the main button, and how many it made in a row.
#[derive(Debug, Clone, Copy)]
struct Press {
    at: Instant,
    x: f32,
    y: f32,
    clicks: u8,
}

/// How many presses in a row one at `x, y` makes: one more than the last
/// when it came within the desktop's double-click time and distance, up
/// to three (a triple click; a fourth still selects the block).
fn clicks(last: Option<Press>, at: Instant, x: f32, y: f32, time: Duration) -> u8 {
    match last {
        Some(p)
            if at.saturating_duration_since(p.at) <= time
                && (x - p.x).abs() <= DOUBLE_CLICK_DISTANCE
                && (y - p.y).abs() <= DOUBLE_CLICK_DISTANCE =>
        {
            (p.clicks + 1).min(3)
        }
        _ => 1,
    }
}

#[allow(clippy::too_many_arguments)]
pub fn page<'a, Message>(
    width: f32,
    height: f32,
    scale: f32,
    laid_at: f32,
    tiles: &'a BTreeMap<u32, Tile>,
    asked: &'a HashSet<u32>,
    on: impl Fn(PageEvent) -> Message + 'a,
) -> Page<'a, Message> {
    Page {
        width,
        height,
        scale,
        tiles,
        asked,
        laid_at,
        on_link: false,
        reveal: None,
        centre: false,
        rim: Color::TRANSPARENT,
        double_click: super::DOUBLE_CLICK,
        on: Box::new(on),
    }
}

impl<Message> Page<'_, Message> {
    pub fn on_link(mut self, on_link: bool) -> Self {
        self.on_link = on_link;
        self
    }

    pub fn reveal(mut self, reveal: Option<owl_reader::Rect>) -> Self {
        self.reveal = reveal;
        self
    }

    pub fn centre(mut self, centre: bool) -> Self {
        self.centre = centre;
        self
    }

    /// The sideways scroll bar's colour.
    pub fn rim(mut self, rim: Color) -> Self {
        self.rim = rim;
        self
    }

    /// The desktop's double-click time, which counts the clicks.
    pub fn double_click(mut self, time: Duration) -> Self {
        self.double_click = time;
        self
    }
}

#[derive(Debug, Default)]
struct State {
    /// How far the page is scrolled sideways.
    x: f32,
    inside: bool,
    pressed: bool,
    /// The last press, to count a double or triple click.
    last_press: Option<Press>,
    shift: bool,
    /// The last range asked, not asked again until the tiles change.
    asked: Option<(u32, u32)>,
    /// The last focused box brought on screen.
    revealed: Option<(u32, u32)>,
}

const TILE: f32 = TILE_HEIGHT as f32;

impl<Message> Page<'_, Message> {
    fn overflow(&self, bounds: Rectangle) -> f32 {
        (self.width - bounds.width).max(0.0)
    }

    /// The tiles on screen (and the next) that are neither here nor
    /// asked: their range, as tile tops.
    fn missing(&self, bounds: Rectangle, viewport: &Rectangle) -> Option<(u32, u32)> {
        let seen = bounds.intersection(viewport)?;
        let top = (seen.y - bounds.y).max(0.0);
        let bottom = (top + seen.height + TILE).min(self.height);
        let first = (top / TILE).floor() as u32;
        let last = ((bottom - 1.0).max(0.0) / TILE).floor() as u32;
        let wanted: Vec<u32> = (first..=last)
            .map(|n| n * TILE_HEIGHT)
            .filter(|y| !self.tiles.contains_key(y) && !self.asked.contains(y))
            .collect();
        Some((*wanted.first()?, *wanted.last()?))
    }
}

impl<Message> Widget<Message, iced::Theme, iced::Renderer> for Page<'_, Message> {
    fn tag(&self) -> tree::Tag {
        tree::Tag::of::<State>()
    }

    fn state(&self) -> tree::State {
        tree::State::new(State::default())
    }

    fn size(&self) -> Size<Length> {
        Size::new(Length::Fill, Length::Fixed(self.height))
    }

    fn layout(
        &mut self,
        _tree: &mut Tree,
        _renderer: &iced::Renderer,
        limits: &layout::Limits,
    ) -> layout::Node {
        let width = limits.max().width.min(self.width.max(1.0));
        let width = if limits.max().width.is_finite() {
            limits.max().width
        } else {
            width
        };
        layout::Node::new(Size::new(width, self.height))
    }

    fn update(
        &mut self,
        tree: &mut Tree,
        event: &Event,
        layout: Layout<'_>,
        cursor: mouse::Cursor,
        _renderer: &iced::Renderer,
        _clipboard: &mut dyn Clipboard,
        shell: &mut Shell<'_, Message>,
        viewport: &Rectangle,
    ) {
        let state = tree.state.downcast_mut::<State>();
        let bounds = layout.bounds();
        let overflow = self.overflow(bounds);
        state.x = state.x.clamp(0.0, overflow);
        let at = |p: iced::Point, x: f32| (p.x - bounds.x + x, p.y - bounds.y);
        match event {
            Event::Window(window::Event::RedrawRequested(_)) => {
                if (bounds.width - self.laid_at).abs() > 1.0 {
                    shell.publish((self.on)(PageEvent::Width(bounds.width)));
                }
                match self.missing(bounds, viewport) {
                    Some(range) if state.asked != Some(range) => {
                        state.asked = Some(range);
                        shell.publish((self.on)(PageEvent::Paint {
                            y: range.0 as f32,
                            height: (range.1 - range.0) as f32 + TILE,
                        }));
                    }
                    Some(_) => {}
                    None => state.asked = None,
                }
                if let Some(rect) = self.reveal {
                    let key = (rect.y as u32, rect.h as u32);
                    if state.revealed != Some(key) {
                        state.revealed = Some(key);
                        let top = bounds.y + rect.y;
                        let bottom = top + rect.h;
                        let margin = 48.0;
                        let off = bottom < viewport.y || top > viewport.y + viewport.height;
                        let delta = if self.centre && off {
                            (top + bottom - viewport.height) / 2.0 - viewport.y
                        } else if top < viewport.y + margin {
                            top - viewport.y - margin
                        } else if bottom > viewport.y + viewport.height - margin {
                            bottom - (viewport.y + viewport.height) + margin
                        } else {
                            0.0
                        };
                        if delta.abs() > 0.5 {
                            shell.publish((self.on)(PageEvent::Reveal(delta)));
                        }
                    }
                } else {
                    // The same box again, later, is brought on screen again.
                    state.revealed = None;
                }
            }
            Event::Keyboard(keyboard::Event::ModifiersChanged(modifiers)) => {
                state.shift = modifiers.shift();
            }
            Event::Mouse(mouse::Event::CursorMoved { .. }) => {
                let position =
                    cursor.position_over(bounds.intersection(viewport).unwrap_or(bounds));
                match (position, state.pressed) {
                    (Some(p), _) => {
                        state.inside = true;
                        let (x, y) = at(p, state.x);
                        shell.publish((self.on)(PageEvent::Pointer {
                            x,
                            y,
                            kind: PointerKind::Move,
                        }));
                    }
                    // A drag goes on outside the page.
                    (None, true) => {
                        if let Some(p) = cursor.position() {
                            let (x, y) = at(p, state.x);
                            shell.publish((self.on)(PageEvent::Pointer {
                                x,
                                y,
                                kind: PointerKind::Move,
                            }));
                        }
                    }
                    (None, false) if state.inside => {
                        state.inside = false;
                        shell.publish((self.on)(PageEvent::Pointer {
                            x: 0.0,
                            y: 0.0,
                            kind: PointerKind::Leave,
                        }));
                    }
                    (None, false) => {}
                }
            }
            Event::Mouse(mouse::Event::ButtonPressed(mouse::Button::Left)) => {
                let over = bounds.intersection(viewport).unwrap_or(bounds);
                if let Some(p) = cursor.position_over(over) {
                    state.pressed = true;
                    let (x, y) = at(p, state.x);
                    let now = Instant::now();
                    let n = clicks(state.last_press, now, x, y, self.double_click);
                    state.last_press = Some(Press {
                        at: now,
                        x,
                        y,
                        clicks: n,
                    });
                    shell.publish((self.on)(PageEvent::Pointer {
                        x,
                        y,
                        kind: PointerKind::Down {
                            clicks: n,
                            extend: state.shift,
                        },
                    }));
                    shell.capture_event();
                }
            }
            Event::Mouse(mouse::Event::ButtonReleased(mouse::Button::Left)) if state.pressed => {
                state.pressed = false;
                let (x, y) = cursor
                    .position()
                    .map(|p| at(p, state.x))
                    .unwrap_or((0.0, 0.0));
                shell.publish((self.on)(PageEvent::Pointer {
                    x,
                    y,
                    kind: PointerKind::Up,
                }));
                shell.capture_event();
            }
            Event::Mouse(mouse::Event::WheelScrolled { delta }) if overflow > 0.0 => {
                if cursor.position_over(bounds).is_none() {
                    return;
                }
                let (dx, dy) = match *delta {
                    mouse::ScrollDelta::Lines { x, y } => (x * 40.0, y * 40.0),
                    mouse::ScrollDelta::Pixels { x, y } => (x, y),
                };
                let dx = if state.shift && dx == 0.0 { dy } else { dx };
                if dx != 0.0 {
                    state.x = (state.x - dx).clamp(0.0, overflow);
                    shell.request_redraw();
                    shell.capture_event();
                }
            }
            _ => {}
        }
    }

    fn draw(
        &self,
        tree: &Tree,
        renderer: &mut iced::Renderer,
        _theme: &iced::Theme,
        _style: &renderer::Style,
        layout: Layout<'_>,
        _cursor: mouse::Cursor,
        viewport: &Rectangle,
    ) {
        let state = tree.state.downcast_ref::<State>();
        let bounds = layout.bounds();
        let Some(seen) = bounds.intersection(viewport) else {
            return;
        };
        let x = state.x.clamp(0.0, self.overflow(bounds));
        for (top, tile) in self.tiles.range(..) {
            let top = *top as f32;
            let height = tile.h as f32 / self.scale;
            let place = Rectangle {
                x: bounds.x - x,
                y: bounds.y + top,
                width: tile.w as f32 / self.scale,
                height,
            };
            if place.intersection(&seen).is_none() {
                continue;
            }
            renderer.draw_image(
                image_api::Image::new(tile.handle.clone())
                    .filter_method(image_api::FilterMethod::Linear)
                    .snap(true),
                place,
                seen,
            );
        }
        let overflow = self.overflow(bounds);
        if overflow > 0.0 {
            // A thin bar at the bottom of what shows of the page.
            let bottom = seen.y + seen.height - 6.0;
            let length = bounds.width * bounds.width / self.width;
            let at = bounds.x + (bounds.width - length) * (x / overflow);
            renderer.fill_quad(
                renderer::Quad {
                    bounds: Rectangle {
                        x: at,
                        y: bottom,
                        width: length,
                        height: 4.0,
                    },
                    border: Border::default().rounded(2.0),
                    ..renderer::Quad::default()
                },
                self.rim,
            );
        }
    }

    fn mouse_interaction(
        &self,
        _tree: &Tree,
        layout: Layout<'_>,
        cursor: mouse::Cursor,
        _viewport: &Rectangle,
        _renderer: &iced::Renderer,
    ) -> mouse::Interaction {
        if cursor.is_over(layout.bounds()) {
            if self.on_link {
                mouse::Interaction::Pointer
            } else {
                mouse::Interaction::Text
            }
        } else {
            mouse::Interaction::None
        }
    }

    fn operate(
        &mut self,
        _tree: &mut Tree,
        _layout: Layout<'_>,
        _renderer: &iced::Renderer,
        _operation: &mut dyn widget::Operation,
    ) {
    }
}

impl<'a, Message: 'a> From<Page<'a, Message>> for Element<'a, Message> {
    fn from(page: Page<'a, Message>) -> Self {
        Element::new(page)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn clicks_count_by_the_desktops_time_and_distance() {
        let time = Duration::from_millis(400);
        let t0 = Instant::now();
        let press = |at, x, clicks| {
            Some(Press {
                at,
                x,
                y: 10.0,
                clicks,
            })
        };
        assert_eq!(clicks(None, t0, 10.0, 10.0, time), 1);
        let soon = t0 + Duration::from_millis(300);
        assert_eq!(clicks(press(t0, 10.0, 1), soon, 12.0, 10.0, time), 2);
        assert_eq!(clicks(press(t0, 10.0, 2), soon, 10.0, 10.0, time), 3);
        assert_eq!(clicks(press(t0, 10.0, 3), soon, 10.0, 10.0, time), 3);
        // Too late, or too far.
        let late = t0 + Duration::from_millis(500);
        assert_eq!(clicks(press(t0, 10.0, 1), late, 10.0, 10.0, time), 1);
        assert_eq!(clicks(press(t0, 10.0, 1), soon, 20.0, 10.0, time), 1);
        // A slower desktop setting makes it a double click.
        let slow = Duration::from_millis(600);
        assert_eq!(clicks(press(t0, 10.0, 1), late, 10.0, 10.0, slow), 2);
    }
}
