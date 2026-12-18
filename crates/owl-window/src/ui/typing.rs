//! `Typing`: the window's root, through which every key reaches the
//! fields. With Ctrl held, a key is another key (window-reading.md,
//! section 12): xkb still gives `,` `;` `1` `é` their character under Ctrl
//! (only a letter's becomes a control character), and iced's
//! `text_input` and `text_editor` insert whatever printable text a press
//! carries. So a press with Ctrl held reaches them without its text.
//!
//! Only the text goes: the fields' own Ctrl keys read the key and its
//! place (Ctrl+A, C, V, X) or a named key (Ctrl+arrows, Ctrl+Backspace,
//! Ctrl+Enter), never the text. AltGr is no Ctrl on Linux: winit's xkb
//! state names Ctrl, Alt, Shift and Super only, so `@`, `#` or `€` typed
//! with AltGr keep their text. A field that has the focus still takes the
//! press, as it took it when it typed it: the window's own keys stay
//! quiet while a field has the keyboard (Ctrl+`,` opens no settings).
//!
//! iced gives an overlay (a popover's field, the Plus tard chooser's) the
//! events before the page: overlays come through here too.

use iced::advanced::layout::{self, Layout};
use iced::advanced::widget::{self, Operation, Tree, Widget, operation};
use iced::advanced::{Clipboard, Shell, overlay, renderer};
use iced::keyboard;
use iced::{Element, Event, Length, Rectangle, Size, Vector, mouse};

pub struct Typing<'a, Message, Theme = iced::Theme, Renderer = iced::Renderer> {
    content: Element<'a, Message, Theme, Renderer>,
}

/// `content`, whose fields get no text from a key pressed with Ctrl.
pub fn typing<'a, Message, Theme, Renderer>(
    content: impl Into<Element<'a, Message, Theme, Renderer>>,
) -> Typing<'a, Message, Theme, Renderer> {
    Typing {
        content: content.into(),
    }
}

/// `event` without its text, when it is a key pressed with Ctrl held whose
/// text a field would insert (one character at least that is no control
/// character).
fn without_text(event: &Event) -> Option<Event> {
    let Event::Keyboard(keyboard::Event::KeyPressed {
        key,
        modified_key,
        physical_key,
        location,
        modifiers,
        text: Some(text),
        repeat,
    }) = event
    else {
        return None;
    };
    if !modifiers.control() || text.chars().all(char::is_control) {
        return None;
    }
    Some(Event::Keyboard(keyboard::Event::KeyPressed {
        key: key.clone(),
        modified_key: modified_key.clone(),
        physical_key: *physical_key,
        location: *location,
        modifiers: *modifiers,
        text: None,
        repeat: *repeat,
    }))
}

/// Whether a field has the focus, as an operation finds it.
#[derive(Default)]
struct Focused(bool);

impl Operation for Focused {
    fn traverse(&mut self, operate: &mut dyn FnMut(&mut dyn Operation)) {
        operate(self);
    }

    fn focusable(
        &mut self,
        _id: Option<&widget::Id>,
        _bounds: Rectangle,
        state: &mut dyn operation::Focusable,
    ) {
        self.0 |= state.is_focused();
    }
}

impl<Message, Theme, Renderer> Widget<Message, Theme, Renderer>
    for Typing<'_, Message, Theme, Renderer>
where
    Renderer: iced::advanced::Renderer,
{
    // The content's own tree: the root keeps its shape.
    fn tag(&self) -> widget::tree::Tag {
        self.content.as_widget().tag()
    }

    fn state(&self) -> widget::tree::State {
        self.content.as_widget().state()
    }

    fn children(&self) -> Vec<Tree> {
        self.content.as_widget().children()
    }

    fn diff(&self, tree: &mut Tree) {
        self.content.as_widget().diff(tree);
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
        self.content.as_widget_mut().layout(tree, renderer, limits)
    }

    fn operate(
        &mut self,
        tree: &mut Tree,
        layout: Layout<'_>,
        renderer: &Renderer,
        operation: &mut dyn Operation,
    ) {
        self.content
            .as_widget_mut()
            .operate(tree, layout, renderer, operation);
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
        let Some(bare) = without_text(event) else {
            self.content.as_widget_mut().update(
                tree, event, layout, cursor, renderer, clipboard, shell, viewport,
            );
            return;
        };
        self.content.as_widget_mut().update(
            tree, &bare, layout, cursor, renderer, clipboard, shell, viewport,
        );
        let mut focused = Focused::default();
        self.content
            .as_widget_mut()
            .operate(tree, layout, renderer, &mut focused);
        if focused.0 {
            shell.capture_event();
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
        self.content
            .as_widget()
            .mouse_interaction(tree, layout, cursor, viewport, renderer)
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
        self.content
            .as_widget()
            .draw(tree, renderer, theme, style, layout, cursor, viewport);
    }

    fn overlay<'b>(
        &'b mut self,
        tree: &'b mut Tree,
        layout: Layout<'b>,
        renderer: &Renderer,
        viewport: &Rectangle,
        translation: Vector,
    ) -> Option<overlay::Element<'b, Message, Theme, Renderer>> {
        self.content
            .as_widget_mut()
            .overlay(tree, layout, renderer, viewport, translation)
            .map(|content| overlay::Element::new(Box::new(Over { content })))
    }
}

/// An overlay of the content, through which its keys come the same way.
struct Over<'a, Message, Theme, Renderer> {
    content: overlay::Element<'a, Message, Theme, Renderer>,
}

impl<Message, Theme, Renderer> overlay::Overlay<Message, Theme, Renderer>
    for Over<'_, Message, Theme, Renderer>
where
    Renderer: iced::advanced::Renderer,
{
    fn layout(&mut self, renderer: &Renderer, bounds: Size) -> layout::Node {
        self.content.as_overlay_mut().layout(renderer, bounds)
    }

    fn draw(
        &self,
        renderer: &mut Renderer,
        theme: &Theme,
        style: &renderer::Style,
        layout: Layout<'_>,
        cursor: mouse::Cursor,
    ) {
        self.content
            .as_overlay()
            .draw(renderer, theme, style, layout, cursor);
    }

    fn operate(&mut self, layout: Layout<'_>, renderer: &Renderer, operation: &mut dyn Operation) {
        self.content
            .as_overlay_mut()
            .operate(layout, renderer, operation);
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
        let content = self.content.as_overlay_mut();
        let Some(bare) = without_text(event) else {
            content.update(event, layout, cursor, renderer, clipboard, shell);
            return;
        };
        content.update(&bare, layout, cursor, renderer, clipboard, shell);
        let mut focused = Focused::default();
        content.operate(layout, renderer, &mut focused);
        if focused.0 {
            shell.capture_event();
        }
    }

    fn mouse_interaction(
        &self,
        layout: Layout<'_>,
        cursor: mouse::Cursor,
        renderer: &Renderer,
    ) -> mouse::Interaction {
        self.content
            .as_overlay()
            .mouse_interaction(layout, cursor, renderer)
    }

    fn overlay<'b>(
        &'b mut self,
        layout: Layout<'b>,
        renderer: &Renderer,
    ) -> Option<overlay::Element<'b, Message, Theme, Renderer>> {
        self.content
            .as_overlay_mut()
            .overlay(layout, renderer)
            .map(|content| overlay::Element::new(Box::new(Over { content })))
    }

    fn index(&self) -> f32 {
        self.content.as_overlay().index()
    }
}

impl<'a, Message, Theme, Renderer> From<Typing<'a, Message, Theme, Renderer>>
    for Element<'a, Message, Theme, Renderer>
where
    Message: 'a,
    Theme: 'a,
    Renderer: iced::advanced::Renderer + 'a,
{
    fn from(typing: Typing<'a, Message, Theme, Renderer>) -> Self {
        Element::new(typing)
    }
}
