//! A text editor grown with its text inside a scrollable, whose text is
//! drawn for the lines on screen only (#188).
//!
//! An editor of `height(Shrink)` in a scrollable lays its buffer out at an
//! unbounded height, so every line is a layout run, and iced 0.14's
//! tiny-skia renderer draws every glyph of every run, off screen too: it
//! has no culling, and tiny-skia builds a raster pipeline for each glyph
//! before it finds the glyph clipped out. On 2,000 lines that was about
//! 120 ms a keystroke. Here the editor is given a renderer of ours that
//! passes everything through to iced's, but for the editor's text: that
//! one is drawn from a buffer holding only the lines that meet the
//! viewport, clones of the editor's own lines with their shaping and
//! layout, scrolled so that each glyph lands where the editor would have
//! put it. The editor keeps its events, its state, its cursor and its
//! selection.

use std::cell::{Cell, RefCell};
use std::sync::Arc;

use cosmic_text::{Buffer, Scroll};
use iced::advanced::layout::{self, Layout};
use iced::advanced::renderer;
use iced::advanced::text;
use iced::advanced::widget::{Operation, Tree, tree};
use iced::advanced::{Clipboard, Shell, Widget, image, mouse, overlay};
use iced::{
    Background, Color, Element, Event, Font, Length, Pixels, Point, Rectangle, Size, Theme,
};
use iced::{Transformation, Vector};
use iced_graphics::text::{Raw, Renderer as _, font_system};
use ref_cast::RefCast;

/// iced's renderer, but for an editor's text (see the module).
#[derive(RefCast)]
#[repr(transparent)]
pub struct Renderer(iced::Renderer);

/// The text of an editor drawn with [`Renderer`].
pub type Content = iced::widget::text_editor::Content<Renderer>;

thread_local! {
    /// The viewport of the [`Grown`] being drawn, for the editor's text.
    static VIEWPORT: Cell<Option<Rectangle>> = const { Cell::new(None) };
    /// The buffer that text was drawn from: the renderer keeps a weak
    /// reference to it until the frame is shown, so the [`Grown`] keeps it.
    static DRAWN: RefCell<Option<Arc<Buffer>>> = const { RefCell::new(None) };
}

impl renderer::Renderer for Renderer {
    fn start_layer(&mut self, bounds: Rectangle) {
        self.0.start_layer(bounds);
    }

    fn end_layer(&mut self) {
        self.0.end_layer();
    }

    fn start_transformation(&mut self, transformation: Transformation) {
        self.0.start_transformation(transformation);
    }

    fn end_transformation(&mut self) {
        self.0.end_transformation();
    }

    fn fill_quad(&mut self, quad: renderer::Quad, background: impl Into<Background>) {
        self.0.fill_quad(quad, background);
    }

    fn reset(&mut self, new_bounds: Rectangle) {
        self.0.reset(new_bounds);
    }

    fn allocate_image(
        &mut self,
        handle: &image::Handle,
        callback: impl FnOnce(Result<image::Allocation, image::Error>) + Send + 'static,
    ) {
        self.0.allocate_image(handle, callback);
    }
}

impl text::Renderer for Renderer {
    type Font = Font;
    type Paragraph = <iced::Renderer as text::Renderer>::Paragraph;
    type Editor = <iced::Renderer as text::Renderer>::Editor;

    const ICON_FONT: Font = <iced::Renderer as text::Renderer>::ICON_FONT;
    const CHECKMARK_ICON: char = <iced::Renderer as text::Renderer>::CHECKMARK_ICON;
    const ARROW_DOWN_ICON: char = <iced::Renderer as text::Renderer>::ARROW_DOWN_ICON;
    const SCROLL_UP_ICON: char = <iced::Renderer as text::Renderer>::SCROLL_UP_ICON;
    const SCROLL_DOWN_ICON: char = <iced::Renderer as text::Renderer>::SCROLL_DOWN_ICON;
    const SCROLL_LEFT_ICON: char = <iced::Renderer as text::Renderer>::SCROLL_LEFT_ICON;
    const SCROLL_RIGHT_ICON: char = <iced::Renderer as text::Renderer>::SCROLL_RIGHT_ICON;
    const ICED_LOGO: char = <iced::Renderer as text::Renderer>::ICED_LOGO;

    fn default_font(&self) -> Font {
        self.0.default_font()
    }

    fn default_size(&self) -> Pixels {
        self.0.default_size()
    }

    fn fill_paragraph(
        &mut self,
        paragraph: &Self::Paragraph,
        position: Point,
        color: Color,
        clip_bounds: Rectangle,
    ) {
        self.0
            .fill_paragraph(paragraph, position, color, clip_bounds);
    }

    fn fill_editor(
        &mut self,
        editor: &Self::Editor,
        position: Point,
        color: Color,
        clip_bounds: Rectangle,
    ) {
        let on_screen = VIEWPORT
            .get()
            .and_then(|viewport| viewport.intersection(&clip_bounds))
            .and_then(|seen| on_screen(editor.buffer(), seen.y - position.y, seen.height));
        match on_screen {
            Some(buffer) => {
                let buffer = Arc::new(buffer);
                self.0.fill_raw(Raw {
                    buffer: Arc::downgrade(&buffer),
                    position,
                    color,
                    clip_bounds,
                });
                DRAWN.set(Some(buffer));
            }
            None => self.0.fill_editor(editor, position, color, clip_bounds),
        }
    }

    fn fill_text(
        &mut self,
        text: text::Text<String, Font>,
        position: Point,
        color: Color,
        clip_bounds: Rectangle,
    ) {
        self.0.fill_text(text, position, color, clip_bounds);
    }
}

/// A buffer of the editor's lines that meet the band `top..top + height`
/// (in the buffer's coordinates), scrolled so that its runs fall where the
/// editor's would: the editor's buffer is not laid out again, its lines
/// are cloned with their shaping and layout. `None` when the buffer cannot
/// be built (a line height of zero, iced's font system poisoned): the
/// editor is then drawn whole.
fn on_screen(editor: &Buffer, top: f32, height: f32) -> Option<Buffer> {
    let metrics = editor.metrics();
    if metrics.line_height == 0.0 {
        return None;
    }
    let scroll = editor.scroll();
    // As cosmic-text's layout runs count it: the line tops add up from the
    // scrolled line, one wrapped row at a time.
    let (mut y, mut first, mut skipped, mut end) = (0.0_f32, None, 0.0, scroll.line);
    for (i, line) in editor.lines.iter().enumerate().skip(scroll.line) {
        let Some(rows) = line.layout_opt() else {
            break;
        };
        let start = y;
        if start - scroll.vertical > top + height {
            break;
        }
        for row in rows {
            y += row.line_height_opt.unwrap_or(metrics.line_height);
        }
        if y - scroll.vertical < top {
            continue;
        }
        if first.is_none() {
            first = Some(i);
            skipped = start;
        }
        end = i + 1;
    }
    let mut buffer = Buffer::new_empty(metrics);
    let (width, tall) = editor.size();
    // An empty buffer: nothing to lay out again.
    buffer.set_size(font_system().write().ok()?.raw(), width, tall);
    if let Some(first) = first {
        buffer.lines = editor.lines[first..end].to_vec();
    }
    // Negative when lines were left out above: the runs start that much
    // lower, where the editor's own would.
    buffer.set_scroll(Scroll {
        line: 0,
        vertical: scroll.vertical - skipped,
        horizontal: scroll.horizontal,
    });
    Some(buffer)
}

/// Kept between two draws (see [`DRAWN`]).
#[derive(Default)]
struct State {
    drawn: RefCell<Option<Arc<Buffer>>>,
}

/// An editor drawn with [`Renderer`], as an element of iced's.
pub struct Grown<'a, Message> {
    editor: Element<'a, Message, Theme, Renderer>,
}

/// The editor `editor`, its text drawn for the lines on screen only.
pub fn grown<'a, Message: 'a>(
    editor: impl Into<Element<'a, Message, Theme, Renderer>>,
) -> Grown<'a, Message> {
    Grown {
        editor: editor.into(),
    }
}

impl<Message> Widget<Message, Theme, iced::Renderer> for Grown<'_, Message> {
    fn size(&self) -> Size<Length> {
        self.editor.as_widget().size()
    }

    fn size_hint(&self) -> Size<Length> {
        self.editor.as_widget().size_hint()
    }

    fn tag(&self) -> tree::Tag {
        tree::Tag::of::<State>()
    }

    fn state(&self) -> tree::State {
        tree::State::new(State::default())
    }

    fn children(&self) -> Vec<Tree> {
        vec![Tree::new(&self.editor)]
    }

    fn diff(&self, tree: &mut Tree) {
        tree.diff_children(std::slice::from_ref(&self.editor));
    }

    fn layout(
        &mut self,
        tree: &mut Tree,
        renderer: &iced::Renderer,
        limits: &layout::Limits,
    ) -> layout::Node {
        self.editor.as_widget_mut().layout(
            &mut tree.children[0],
            Renderer::ref_cast(renderer),
            limits,
        )
    }

    fn draw(
        &self,
        tree: &Tree,
        renderer: &mut iced::Renderer,
        theme: &Theme,
        style: &renderer::Style,
        layout: Layout<'_>,
        cursor: mouse::Cursor,
        viewport: &Rectangle,
    ) {
        VIEWPORT.set(Some(*viewport));
        self.editor.as_widget().draw(
            &tree.children[0],
            Renderer::ref_cast_mut(renderer),
            theme,
            style,
            layout,
            cursor,
            viewport,
        );
        VIEWPORT.set(None);
        if let Some(drawn) = DRAWN.take() {
            *tree.state.downcast_ref::<State>().drawn.borrow_mut() = Some(drawn);
        }
    }

    fn operate(
        &mut self,
        tree: &mut Tree,
        layout: Layout<'_>,
        renderer: &iced::Renderer,
        operation: &mut dyn Operation,
    ) {
        self.editor.as_widget_mut().operate(
            &mut tree.children[0],
            layout,
            Renderer::ref_cast(renderer),
            operation,
        );
    }

    fn update(
        &mut self,
        tree: &mut Tree,
        event: &Event,
        layout: Layout<'_>,
        cursor: mouse::Cursor,
        renderer: &iced::Renderer,
        clipboard: &mut dyn Clipboard,
        shell: &mut Shell<'_, Message>,
        viewport: &Rectangle,
    ) {
        self.editor.as_widget_mut().update(
            &mut tree.children[0],
            event,
            layout,
            cursor,
            Renderer::ref_cast(renderer),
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
        renderer: &iced::Renderer,
    ) -> mouse::Interaction {
        self.editor.as_widget().mouse_interaction(
            &tree.children[0],
            layout,
            cursor,
            viewport,
            Renderer::ref_cast(renderer),
        )
    }

    // A text editor opens no overlay.
    fn overlay<'b>(
        &'b mut self,
        _tree: &'b mut Tree,
        _layout: Layout<'b>,
        _renderer: &iced::Renderer,
        _viewport: &Rectangle,
        _translation: Vector,
    ) -> Option<overlay::Element<'b, Message, Theme, iced::Renderer>> {
        None
    }
}

impl<'a, Message: 'a> From<Grown<'a, Message>> for Element<'a, Message, Theme, iced::Renderer> {
    fn from(grown: Grown<'a, Message>) -> Self {
        Element::new(grown)
    }
}
