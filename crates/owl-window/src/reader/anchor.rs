//! The page held still (smoothness.md, section 5.2). A conversation opens
//! with the mail to read at the pane's top, in the first frame drawn: the
//! place is set while the page is laid out, before anything is drawn, so
//! there is no scroll to see and nothing for reduced motion to change.
//! While the page settles (a body laid out, a card, an image) the mail
//! keeps that place, until he scrolls, clicks or types, or [`SETTLE`]
//! after it was first reached. From then on the mail at the view's top
//! keeps its place when what is above it grows or shrinks, as a browser's
//! scroll anchoring does: what he reads never moves under him.

use std::collections::HashMap;
use std::time::{Duration, Instant};

use iced::advanced::layout::{self, Layout};
use iced::advanced::widget::{self, Operation, Tree, Widget, operation};
use iced::advanced::{Clipboard, Shell, mouse, overlay, renderer};
use iced::widget::Id;
use iced::widget::scrollable::AbsoluteOffset;
use iced::{Element, Event, Length, Rectangle, Size, Vector, keyboard, touch};
use owl_types::LocalId;

/// How long the page holds the mail to read once it reached it.
pub const SETTLE: Duration = Duration::from_secs(2);

/// Room left above the mail to read: its divider shows, as in the
/// mockup's S47.
pub const ABOVE: f32 = 8.0;

/// A mail's place in the conversation's column.
pub fn mail_id(message: LocalId) -> Id {
    Id::from(format!("reader:mail:{}", message.0))
}

/// `content`, the conversation's scrollable, held on `opening` while the
/// page opens on it; `on_settled` once the page is his; `on_touched` at
/// each press or turn of the wheel in it, when asked for.
pub struct Anchor<'a, Message, Theme, Renderer> {
    content: Element<'a, Message, Theme, Renderer>,
    scrollable: Id,
    /// The conversation shown: a new one starts afresh.
    generation: u64,
    opening: Option<LocalId>,
    mails: HashMap<Id, LocalId>,
    on_settled: Message,
    on_touched: Option<Message>,
}

pub fn anchor<'a, Message, Theme, Renderer>(
    content: impl Into<Element<'a, Message, Theme, Renderer>>,
    scrollable: Id,
    generation: u64,
    mails: impl IntoIterator<Item = LocalId>,
    on_settled: Message,
) -> Anchor<'a, Message, Theme, Renderer> {
    Anchor {
        content: content.into(),
        scrollable,
        generation,
        opening: None,
        mails: mails.into_iter().map(|m| (mail_id(m), m)).collect(),
        on_settled,
        on_touched: None,
    }
}

impl<Message, Theme, Renderer> Anchor<'_, Message, Theme, Renderer> {
    /// The mail the page opens on, while it does.
    pub fn opening(mut self, opening: Option<LocalId>) -> Self {
        self.opening = opening;
        self
    }

    /// What to say when he presses or scrolls in the conversation: asked
    /// for while the window opened it by itself (triage.md, section 2).
    pub fn on_touched(mut self, on_touched: Option<Message>) -> Self {
        self.on_touched = on_touched;
        self
    }
}

#[derive(Debug, Clone, Copy, PartialEq)]
enum Phase {
    /// On the mail to read: since when it is at its place, unclamped.
    Opening { reached: Option<Instant> },
    /// The mail at the view's top, and its top's place in the view, kept
    /// while the offset stays the one seen last; another offset is his.
    Keeping {
        held: Option<(LocalId, f32)>,
        offset: Option<f32>,
    },
}

const KEEPING: Phase = Phase::Keeping {
    held: None,
    offset: None,
};

#[derive(Debug)]
struct State {
    generation: u64,
    /// The mail the page opened on, once it did.
    serving: Option<LocalId>,
    phase: Phase,
    /// The opening ended in a layout: said at the next event.
    tell: bool,
}

/// What a layout shows of the scrollable: its bounds, its content's, its
/// offset, and each mail's box, in the column's order.
#[derive(Default)]
struct Seen {
    pane: Option<(Rectangle, Rectangle, Vector)>,
    tops: Vec<(LocalId, Rectangle)>,
}

/// Looks for what [`Seen`] holds.
struct Looking<'m> {
    scrollable: &'m Id,
    mails: &'m HashMap<Id, LocalId>,
    seen: Seen,
}

impl Operation for Looking<'_> {
    fn traverse(&mut self, operate: &mut dyn FnMut(&mut dyn Operation)) {
        operate(self);
    }

    fn container(&mut self, id: Option<&widget::Id>, bounds: Rectangle) {
        if self.seen.pane.is_some()
            && let Some(mail) = id.and_then(|id| self.mails.get(id))
        {
            self.seen.tops.push((*mail, bounds));
        }
    }

    fn scrollable(
        &mut self,
        id: Option<&widget::Id>,
        bounds: Rectangle,
        content_bounds: Rectangle,
        translation: Vector,
        _state: &mut dyn operation::Scrollable,
    ) {
        if self.seen.pane.is_none() && id == Some(self.scrollable) {
            self.seen.pane = Some((bounds, content_bounds, translation));
        }
    }
}

impl Seen {
    /// `mail`'s top in the content.
    fn top(&self, mail: LocalId) -> Option<f32> {
        let (_, content, _) = self.pane?;
        self.tops
            .iter()
            .find(|(m, _)| *m == mail)
            .map(|(_, r)| r.y - content.y)
    }

    /// The offset's furthest.
    fn most(&self) -> f32 {
        self.pane
            .map_or(0.0, |(b, c, _)| (c.height - b.height).max(0.0))
    }

    fn offset(&self) -> Option<f32> {
        self.pane.map(|(_, _, t)| t.y)
    }

    /// The first mail whose bottom is below `offset`, and its top's place
    /// in the view.
    fn at(&self, offset: f32) -> Option<(LocalId, f32)> {
        let (_, content, _) = self.pane?;
        self.tops
            .iter()
            .find(|(_, r)| r.y + r.height - content.y > offset)
            .map(|(m, r)| (*m, r.y - content.y - offset))
    }
}

/// Sets the scrollable's offset.
struct ScrollTo<'i> {
    scrollable: &'i Id,
    y: f32,
}

impl Operation for ScrollTo<'_> {
    fn traverse(&mut self, operate: &mut dyn FnMut(&mut dyn Operation)) {
        operate(self);
    }

    fn scrollable(
        &mut self,
        id: Option<&widget::Id>,
        _bounds: Rectangle,
        _content_bounds: Rectangle,
        _translation: Vector,
        state: &mut dyn operation::Scrollable,
    ) {
        if id == Some(self.scrollable) {
            state.scroll_to(AbsoluteOffset {
                x: None,
                y: Some(self.y),
            });
        }
    }
}

impl<Message, Theme, Renderer> Anchor<'_, Message, Theme, Renderer>
where
    Renderer: iced::advanced::Renderer,
{
    fn seen(&mut self, tree: &mut Tree, layout: Layout<'_>, renderer: &Renderer) -> Seen {
        let mut looking = Looking {
            scrollable: &self.scrollable,
            mails: &self.mails,
            seen: Seen::default(),
        };
        self.content
            .as_widget_mut()
            .operate(&mut tree.children[0], layout, renderer, &mut looking);
        looking.seen
    }

    fn scroll_to(&mut self, tree: &mut Tree, layout: Layout<'_>, renderer: &Renderer, y: f32) {
        let mut to = ScrollTo {
            scrollable: &self.scrollable,
            y,
        };
        self.content
            .as_widget_mut()
            .operate(&mut tree.children[0], layout, renderer, &mut to);
    }

    /// The opening ended: the offset brought within the page (an offset
    /// past its end, left while the page was short, would carry it on as
    /// it grows), and the mail at the top kept from now on.
    fn keep(&mut self, tree: &mut Tree, layout: Layout<'_>, renderer: &Renderer) {
        let seen = self.seen(tree, layout, renderer);
        let offset = seen.offset();
        let held = offset.and_then(|o| seen.at(o));
        if let Some(y) = offset {
            self.scroll_to(tree, layout, renderer, y);
        }
        tree.state.downcast_mut::<State>().phase = Phase::Keeping { held, offset };
    }
}

impl<Message, Theme, Renderer> Widget<Message, Theme, Renderer>
    for Anchor<'_, Message, Theme, Renderer>
where
    Message: Clone,
    Renderer: iced::advanced::Renderer,
{
    fn tag(&self) -> widget::tree::Tag {
        widget::tree::Tag::of::<State>()
    }

    fn state(&self) -> widget::tree::State {
        widget::tree::State::new(State {
            generation: self.generation,
            serving: None,
            phase: KEEPING,
            tell: false,
        })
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
        let node = self
            .content
            .as_widget_mut()
            .layout(&mut tree.children[0], renderer, limits);
        let at = Layout::new(&node);
        let state = tree.state.downcast_mut::<State>();
        if state.generation != self.generation {
            *state = State {
                generation: self.generation,
                serving: None,
                phase: KEEPING,
                tell: false,
            };
        }
        match (self.opening, state.phase) {
            (Some(mail), _) if state.serving != Some(mail) => {
                state.serving = Some(mail);
                state.phase = Phase::Opening { reached: None };
            }
            (None, Phase::Opening { .. }) => {
                self.keep(tree, at, renderer);
                return node;
            }
            _ => {}
        }
        let phase = tree.state.downcast_ref::<State>().phase;
        let seen = self.seen(tree, at, renderer);
        let (most, offset) = (seen.most(), seen.offset());
        match phase {
            Phase::Opening { reached } => {
                let Some(top) = self.opening.and_then(|m| seen.top(m)) else {
                    return node;
                };
                // Past the page's end while it is short: drawn as far as
                // it goes, and further as it grows.
                let want = (top - ABOVE).max(0.0);
                self.scroll_to(tree, at, renderer, want);
                let now = Instant::now();
                let reached = reached.or((want <= most + 0.5).then_some(now));
                let state = tree.state.downcast_mut::<State>();
                state.phase = Phase::Opening { reached };
                if reached.is_some_and(|r| now.saturating_duration_since(r) >= SETTLE) {
                    state.tell = true;
                    self.keep(tree, at, renderer);
                }
            }
            Phase::Keeping { held, offset: was } => {
                let Some(mut y) = offset else {
                    return node;
                };
                // The offset he left: what grew or shrank above the mail
                // at the top moves the offset with it.
                if was.is_some_and(|w| (w - y).abs() < 0.5)
                    && let Some((mail, place)) = held
                    && let Some(top) = seen.top(mail)
                {
                    let moved = top - y - place;
                    if moved.abs() >= 0.5 {
                        y = (y + moved).clamp(0.0, most);
                        self.scroll_to(tree, at, renderer, y);
                    }
                }
                let held = seen.at(y);
                tree.state.downcast_mut::<State>().phase = Phase::Keeping {
                    held,
                    offset: Some(y),
                };
            }
        }
        node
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
        let touched = matches!(
            event,
            Event::Mouse(mouse::Event::ButtonPressed(_) | mouse::Event::WheelScrolled { .. })
                | Event::Touch(touch::Event::FingerPressed { .. })
        ) && cursor.is_over(layout.bounds());
        if touched && let Some(on_touched) = &self.on_touched {
            shell.publish(on_touched.clone());
        }
        let his = match event {
            _ if touched => true,
            Event::Keyboard(keyboard::Event::KeyPressed { key, .. }) => !matches!(
                key,
                keyboard::Key::Named(
                    keyboard::key::Named::Shift
                        | keyboard::key::Named::Control
                        | keyboard::key::Named::Alt
                        | keyboard::key::Named::Super
                )
            ),
            _ => false,
        };
        let state = tree.state.downcast_mut::<State>();
        if his && matches!(state.phase, Phase::Opening { .. }) {
            state.tell = true;
            self.keep(tree, layout, renderer);
        }
        let state = tree.state.downcast_mut::<State>();
        if std::mem::take(&mut state.tell) && self.opening.is_some() {
            shell.publish(self.on_settled.clone());
        }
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

impl<'a, Message, Theme, Renderer> From<Anchor<'a, Message, Theme, Renderer>>
    for Element<'a, Message, Theme, Renderer>
where
    Message: Clone + 'a,
    Theme: 'a,
    Renderer: iced::advanced::Renderer + 'a,
{
    fn from(anchor: Anchor<'a, Message, Theme, Renderer>) -> Self {
        Element::new(anchor)
    }
}
