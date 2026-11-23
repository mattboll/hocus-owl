//! `Anchored`: a popover hanging under what opened it (the mockup's
//! `anchorPos`): 6 px below its anchor, 8 px left of its left edge, kept
//! inside the window, above the anchor when the window's foot is too
//! near. Open, it takes the pointer: a press outside it closes it, as the
//! mockup's click anywhere else does. Only placement is ours; the card is
//! the kit's ([`super::popover`]).

use iced::advanced::layout::{self, Layout};
use iced::advanced::widget::{self, Tree, Widget};
use iced::advanced::{Clipboard, Shell, overlay, renderer};
use iced::widget::Space;
use iced::{Element, Event, Length, Point, Rectangle, Size, Vector, mouse};

/// Below the anchor, and from the window's edges.
const GAP: f32 = 6.0;
const LEFT: f32 = 8.0;
const EDGE: f32 = 12.0;

pub struct Anchored<'a, Message, Theme = iced::Theme, Renderer = iced::Renderer> {
    anchor: Element<'a, Message, Theme, Renderer>,
    /// Always a child, so the tree keeps its shape open or closed.
    popover: Element<'a, Message, Theme, Renderer>,
    open: bool,
    on_outside: Option<Message>,
}

/// `anchor`, with `popover` hanging under it when there is one; a press
/// outside the popover gives `on_outside`.
pub fn anchored<'a, Message, Theme, Renderer>(
    anchor: impl Into<Element<'a, Message, Theme, Renderer>>,
    popover: Option<Element<'a, Message, Theme, Renderer>>,
    on_outside: Message,
) -> Anchored<'a, Message, Theme, Renderer>
where
    Message: 'a,
    Theme: 'a,
    Renderer: iced::advanced::Renderer + 'a,
{
    let open = popover.is_some();
    Anchored {
        anchor: anchor.into(),
        popover: popover.unwrap_or_else(|| Space::new().into()),
        open,
        on_outside: Some(on_outside),
    }
}

impl<Message, Theme, Renderer> Widget<Message, Theme, Renderer>
    for Anchored<'_, Message, Theme, Renderer>
where
    Message: Clone,
    Renderer: iced::advanced::Renderer,
{
    fn children(&self) -> Vec<Tree> {
        vec![Tree::new(&self.anchor), Tree::new(&self.popover)]
    }

    fn diff(&self, tree: &mut Tree) {
        tree.diff_children(&[self.anchor.as_widget(), self.popover.as_widget()]);
    }

    fn size(&self) -> Size<Length> {
        self.anchor.as_widget().size()
    }

    fn size_hint(&self) -> Size<Length> {
        self.anchor.as_widget().size_hint()
    }

    fn layout(
        &mut self,
        tree: &mut Tree,
        renderer: &Renderer,
        limits: &layout::Limits,
    ) -> layout::Node {
        self.anchor
            .as_widget_mut()
            .layout(&mut tree.children[0], renderer, limits)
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
        self.anchor.as_widget().draw(
            &tree.children[0],
            renderer,
            theme,
            style,
            layout,
            cursor,
            viewport,
        );
    }

    fn operate(
        &mut self,
        tree: &mut Tree,
        layout: Layout<'_>,
        renderer: &Renderer,
        operation: &mut dyn widget::Operation,
    ) {
        self.anchor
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
        self.anchor.as_widget_mut().update(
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
        self.anchor.as_widget().mouse_interaction(
            &tree.children[0],
            layout,
            cursor,
            viewport,
            renderer,
        )
    }

    fn overlay<'b>(
        &'b mut self,
        tree: &'b mut Tree,
        layout: Layout<'b>,
        renderer: &Renderer,
        viewport: &Rectangle,
        translation: Vector,
    ) -> Option<overlay::Element<'b, Message, Theme, Renderer>> {
        let (anchor_tree, popover_tree) = tree.children.split_at_mut(1);
        let inner = self.anchor.as_widget_mut().overlay(
            &mut anchor_tree[0],
            layout,
            renderer,
            viewport,
            translation,
        );
        let ours = self.open.then(|| {
            overlay::Element::new(Box::new(Hanging {
                anchor: layout.bounds() + translation,
                popover: &mut self.popover,
                tree: &mut popover_tree[0],
                on_outside: self.on_outside.clone(),
            }))
        });
        match (inner, ours) {
            (None, None) => None,
            (inner, ours) => Some(
                overlay::Group::with_children(inner.into_iter().chain(ours).collect()).overlay(),
            ),
        }
    }
}

/// The popover, over the whole window: its card where it hangs, the rest
/// a press that closes it.
struct Hanging<'a, 'b, Message, Theme, Renderer> {
    anchor: Rectangle,
    popover: &'b mut Element<'a, Message, Theme, Renderer>,
    tree: &'b mut Tree,
    on_outside: Option<Message>,
}

impl<Message, Theme, Renderer> overlay::Overlay<Message, Theme, Renderer>
    for Hanging<'_, '_, Message, Theme, Renderer>
where
    Message: Clone,
    Renderer: iced::advanced::Renderer,
{
    fn layout(&mut self, renderer: &Renderer, bounds: Size) -> layout::Node {
        let card = self.popover.as_widget_mut().layout(
            self.tree,
            renderer,
            &layout::Limits::new(Size::ZERO, bounds),
        );
        let size = card.size();
        let x = (self.anchor.x - LEFT)
            .min(bounds.width - size.width - EDGE)
            .max(LEFT);
        let below = self.anchor.y + self.anchor.height + GAP;
        let y = if below + size.height > bounds.height - LEFT {
            (self.anchor.y - GAP - size.height).max(LEFT)
        } else {
            below
        };
        layout::Node::with_children(bounds, vec![card.move_to(Point::new(x, y))])
    }

    fn draw(
        &self,
        renderer: &mut Renderer,
        theme: &Theme,
        style: &renderer::Style,
        layout: Layout<'_>,
        cursor: mouse::Cursor,
    ) {
        let Some(card) = layout.children().next() else {
            return;
        };
        self.popover.as_widget().draw(
            self.tree,
            renderer,
            theme,
            style,
            card,
            cursor,
            &layout.bounds(),
        );
    }

    fn operate(
        &mut self,
        layout: Layout<'_>,
        renderer: &Renderer,
        operation: &mut dyn widget::Operation,
    ) {
        if let Some(card) = layout.children().next() {
            self.popover
                .as_widget_mut()
                .operate(self.tree, card, renderer, operation);
        }
    }

    fn update(
        &mut self,
        event: &Event,
        layout: Layout<'_>,
        cursor: mouse::Cursor,
        renderer: &Renderer,
        clipboard: &mut dyn Clipboard,
        shell: &mut Shell<'_, Message>,
    ) {
        let Some(card) = layout.children().next() else {
            return;
        };
        let outside = !cursor.is_over(card.bounds());
        if outside
            && let Event::Mouse(mouse::Event::ButtonPressed(_)) = event
            && let Some(message) = self.on_outside.clone()
        {
            shell.publish(message);
            shell.capture_event();
            return;
        }
        self.popover.as_widget_mut().update(
            self.tree,
            event,
            card,
            cursor,
            renderer,
            clipboard,
            shell,
            &layout.bounds(),
        );
        // A press on the card stays the card's, never the row under it.
        if !outside && let Event::Mouse(mouse::Event::ButtonPressed(_)) = event {
            shell.capture_event();
        }
    }

    fn mouse_interaction(
        &self,
        layout: Layout<'_>,
        cursor: mouse::Cursor,
        renderer: &Renderer,
    ) -> mouse::Interaction {
        let Some(card) = layout.children().next() else {
            return mouse::Interaction::None;
        };
        let inside = self.popover.as_widget().mouse_interaction(
            self.tree,
            card,
            cursor,
            &layout.bounds(),
            renderer,
        );
        // Over the card, what is under it does not hover.
        if cursor.is_over(card.bounds()) {
            inside.max(mouse::Interaction::Idle)
        } else {
            inside
        }
    }
}

impl<'a, Message, Theme, Renderer> From<Anchored<'a, Message, Theme, Renderer>>
    for Element<'a, Message, Theme, Renderer>
where
    Message: Clone + 'a,
    Theme: 'a,
    Renderer: iced::advanced::Renderer + 'a,
{
    fn from(anchored: Anchored<'a, Message, Theme, Renderer>) -> Self {
        Element::new(anchored)
    }
}
