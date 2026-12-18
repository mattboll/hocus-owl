//! `Pinned`: three parts one under the other, the middle one given the
//! height the two others leave. A sheet's head and foot stay on the
//! screen and what is between them scrolls when the window is too short
//! (window-reading.md, section 9). iced's column lays its children out in
//! their order: a scrollable above a foot takes the whole height first and
//! pushes the foot out of the window.

use iced::advanced::layout::{self, Layout};
use iced::advanced::widget::{self, Tree, Widget};
use iced::advanced::{Clipboard, Shell, overlay, renderer};
use iced::{Element, Event, Length, Point, Rectangle, Size, Vector, mouse};

pub struct Pinned<'a, Message, Theme = iced::Theme, Renderer = iced::Renderer> {
    /// What is above, what is between and what is below.
    parts: [Element<'a, Message, Theme, Renderer>; 3],
    spacing: f32,
}

/// `above` and `below` at their own height, `between` (a scrollable) in
/// what is left of the height given, `spacing` between two of them.
pub fn pinned<'a, Message, Theme, Renderer>(
    above: impl Into<Element<'a, Message, Theme, Renderer>>,
    between: impl Into<Element<'a, Message, Theme, Renderer>>,
    below: impl Into<Element<'a, Message, Theme, Renderer>>,
    spacing: f32,
) -> Pinned<'a, Message, Theme, Renderer> {
    Pinned {
        parts: [above.into(), between.into(), below.into()],
        spacing,
    }
}

impl<Message, Theme, Renderer> Widget<Message, Theme, Renderer>
    for Pinned<'_, Message, Theme, Renderer>
where
    Renderer: iced::advanced::Renderer,
{
    fn children(&self) -> Vec<Tree> {
        self.parts.iter().map(Tree::new).collect()
    }

    fn diff(&self, tree: &mut Tree) {
        tree.diff_children(&self.parts);
    }

    fn size(&self) -> Size<Length> {
        Size::new(Length::Fill, Length::Shrink)
    }

    fn layout(
        &mut self,
        tree: &mut Tree,
        renderer: &Renderer,
        limits: &layout::Limits,
    ) -> layout::Node {
        let [above, between, below] = &mut self.parts;
        let [above_tree, between_tree, below_tree] = &mut tree.children[..] else {
            return layout::Node::default();
        };
        // The two that never scroll first: the one that does gets the rest.
        let above = above.as_widget_mut().layout(above_tree, renderer, limits);
        let below = below.as_widget_mut().layout(below_tree, renderer, limits);
        let taken = above.size().height + below.size().height + 2.0 * self.spacing;
        let between = between.as_widget_mut().layout(
            between_tree,
            renderer,
            &limits.shrink(Size::new(0.0, taken)),
        );
        let under_above = above.size().height + self.spacing;
        let under_between = under_above + between.size().height + self.spacing;
        let width = above
            .size()
            .width
            .max(between.size().width)
            .max(below.size().width);
        layout::Node::with_children(
            Size::new(width, under_between + below.size().height),
            vec![
                above,
                between.move_to(Point::new(0.0, under_above)),
                below.move_to(Point::new(0.0, under_between)),
            ],
        )
    }

    fn operate(
        &mut self,
        tree: &mut Tree,
        layout: Layout<'_>,
        renderer: &Renderer,
        operation: &mut dyn widget::Operation,
    ) {
        operation.container(None, layout.bounds());
        operation.traverse(&mut |operation| {
            self.parts
                .iter_mut()
                .zip(&mut tree.children)
                .zip(layout.children())
                .for_each(|((part, tree), layout)| {
                    part.as_widget_mut()
                        .operate(tree, layout, renderer, operation);
                });
        });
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
        for ((part, tree), layout) in self
            .parts
            .iter_mut()
            .zip(&mut tree.children)
            .zip(layout.children())
        {
            part.as_widget_mut().update(
                tree, event, layout, cursor, renderer, clipboard, shell, viewport,
            );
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
        self.parts
            .iter()
            .zip(&tree.children)
            .zip(layout.children())
            .map(|((part, tree), layout)| {
                part.as_widget()
                    .mouse_interaction(tree, layout, cursor, viewport, renderer)
            })
            .max()
            .unwrap_or_default()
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
        for ((part, tree), layout) in self.parts.iter().zip(&tree.children).zip(layout.children()) {
            part.as_widget()
                .draw(tree, renderer, theme, style, layout, cursor, viewport);
        }
    }

    fn overlay<'b>(
        &'b mut self,
        tree: &'b mut Tree,
        layout: Layout<'b>,
        renderer: &Renderer,
        viewport: &Rectangle,
        translation: Vector,
    ) -> Option<overlay::Element<'b, Message, Theme, Renderer>> {
        overlay::from_children(
            &mut self.parts,
            tree,
            layout,
            renderer,
            viewport,
            translation,
        )
    }
}

impl<'a, Message, Theme, Renderer> From<Pinned<'a, Message, Theme, Renderer>>
    for Element<'a, Message, Theme, Renderer>
where
    Message: 'a,
    Theme: 'a,
    Renderer: iced::advanced::Renderer + 'a,
{
    fn from(pinned: Pinned<'a, Message, Theme, Renderer>) -> Self {
        Element::new(pinned)
    }
}
