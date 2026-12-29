//! The window's description beside its view (#261): every control the
//! view shows is in the tree screen readers get, and every control the
//! tree offers is shown; as many fields in both.
//!
//! A control is known by what a click on it gives: the view is laid out
//! headless, the pointer brought to the centre of each of its widgets
//! and clicked there, and the messages that come back are the ones the
//! tree's clicks give ([`owl_window::a11y::Acts`]). What shows only under
//! the pointer (a room's gear) is clicked with the pointer's messages
//! given to the window first. With a modal dialog open (a sheet, the
//! Plus tard picker), only what the dialog describes is shown. The
//! accessible tests call [`same_controls`] at each view they reach.

use std::collections::{BTreeMap, BTreeSet};
use std::time::{Duration, Instant};

use iced::{Point, Rectangle};
use iced_test::core::{clipboard, mouse, widget};
use iced_test::runtime::UserInterface;
use iced_test::runtime::user_interface::Cache;
use iced_test::selector::{Candidate, Selector};
use owl_window::a11y::{Node, Role};
use owl_window::{Message, Window, fonts, list, reader, search, triage};

use crate::common::update;

/// The window's size, as the tests' simulator has it.
const SIZE: (f32, f32) = (1280.0, 800.0);

/// What the view gives that is no control for a screen reader, by the
/// start of its message, and why.
const VIEW_ONLY: &[(&str, &str)] = &[
    // The header's empty space moves the window: the desktop's gesture,
    // which its keys do for a screen reader's user.
    ("Drag", "the window moved by its frame"),
    // A scrollable telling where it stands, at any event.
    ("List(Scrolled", "the list's place"),
    ("Reader(Settled", "the reader's place"),
    // The mail's body, drawn by the reader process, which describes it:
    // its subtree is grafted whole (`Node::graft`), its links in it.
    ("Reader(Page(", "the mail's body"),
];

/// Outside the window: where the pointer leaves everything.
const OUT: Point = Point::new(-1.0, -1.0);

/// The window's top left corner: the header's empty space, or beside a
/// dialog.
const CORNER: Point = Point::new(1.0, 1.0);

/// A place, to the pixel.
type Place = (i32, i32);

fn place(point: Point) -> Place {
    (point.x.round() as i32, point.y.round() as i32)
}

/// A widget shown, by its visible bounds.
struct Shown {
    bounds: Rectangle,
    /// Where it is laid out, inside what scrolls: the same wherever a
    /// scrollable stands.
    laid: Place,
    kind: Kind,
}

#[derive(PartialEq)]
enum Kind {
    /// What takes the keyboard's focus: a field or an editor.
    Focusable,
    /// A one-line field (it is focusable too, at the same bounds).
    Input,
    Scrollable,
    Other,
}

/// The view, laid out once, under a pointer of ours.
struct Pointer<'w> {
    renderer: iced::Renderer,
    ui: UserInterface<'w, Message, iced::Theme, iced::Renderer>,
    /// The fields met, scrolled to or not, by where they are laid out.
    fields: BTreeSet<Place>,
}

/// What the pointer at one place gives.
struct Spot {
    point: Point,
    /// Coming there from outside.
    moved: Vec<Message>,
    clicked: Vec<Message>,
}

impl<'w> Pointer<'w> {
    fn new(window: &'w Window) -> Pointer<'w> {
        use iced_test::core::renderer::Headless;
        for font in fonts::all() {
            iced_test::renderer::graphics::text::font_system()
                .write()
                .expect("the font system")
                .load_font(font);
        }
        let mut renderer = iced::futures::executor::block_on(iced::Renderer::new(
            fonts::MANROPE,
            iced::Pixels(14.0),
            None,
        ))
        .expect("a headless renderer");
        let size = iced::Size::new(SIZE.0, SIZE.1);
        let ui = UserInterface::build(window.view(), size, Cache::default(), &mut renderer);
        let mut pointer = Pointer {
            renderer,
            ui,
            fields: BTreeSet::new(),
        };
        // A first frame: a scrollable takes the place the window keeps for
        // it (the list's, after a key moved it) before its widgets are
        // found where they are clicked.
        let _ = pointer.events(
            OUT,
            &[iced::Event::Window(iced::window::Event::RedrawRequested(
                iced::time::Instant::now(),
            ))],
        );
        pointer
    }

    fn shown(&mut self) -> Vec<Shown> {
        let mut shown = Vec::new();
        let mut all = (|candidate: Candidate<'_>| {
            if let Some(bounds) = candidate.visible_bounds() {
                let kind = match candidate {
                    Candidate::Focusable { .. } => Kind::Focusable,
                    Candidate::TextInput { .. } => Kind::Input,
                    Candidate::Scrollable { .. } => Kind::Scrollable,
                    _ => Kind::Other,
                };
                let laid = place(candidate.bounds().center());
                shown.push(Shown { bounds, laid, kind });
            }
            None::<()>
        })
        .find_all();
        self.ui
            .operate(&self.renderer, &mut widget::operation::black_box(&mut all));
        drop(all);
        shown
    }

    fn events(&mut self, at: Point, events: &[iced::Event]) -> Vec<Message> {
        let mut messages = Vec::new();
        let _ = self.ui.update(
            events,
            mouse::Cursor::Available(at),
            &mut self.renderer,
            &mut clipboard::Null,
            &mut messages,
        );
        messages
    }

    fn moved(&mut self, to: Point) -> Vec<Message> {
        self.events(
            to,
            &[iced::Event::Mouse(mouse::Event::CursorMoved {
                position: to,
            })],
        )
    }

    fn clicked(&mut self, at: Point) -> Vec<Message> {
        self.events(
            at,
            &[
                iced::Event::Mouse(mouse::Event::ButtonPressed(mouse::Button::Left)),
                iced::Event::Mouse(mouse::Event::ButtonReleased(mouse::Button::Left)),
            ],
        )
    }

    /// The pointer brought from outside to the centre of each widget
    /// shown but those `done`, and clicked there; each one clicked is
    /// done. A click in an editor (the composer's text, a signature)
    /// places its caret: the field's, which is counted as a field. A
    /// click that moved a scrollable has what is left found again where
    /// it now is.
    fn scan(&mut self, done: &mut BTreeSet<Place>) -> Vec<Spot> {
        let mut spots = Vec::new();
        'found: loop {
            let shown = self.shown();
            self.fields.extend(
                shown
                    .iter()
                    .filter(|s| s.kind == Kind::Focusable)
                    .map(|s| s.laid),
            );
            let inputs: Vec<Rectangle> = shown
                .iter()
                .filter(|s| s.kind == Kind::Input)
                .map(|s| s.bounds)
                .collect();
            let editors: Vec<Rectangle> = shown
                .iter()
                .filter(|s| s.kind == Kind::Focusable && !inputs.contains(&s.bounds))
                .map(|s| s.bounds)
                .collect();
            for s in &shown {
                let point = s.bounds.center();
                if editors.iter().any(|e| e.contains(point)) || !done.insert(s.laid) {
                    continue;
                }
                let _ = self.moved(OUT);
                let moved = self.moved(point);
                let clicked = self.clicked(point);
                let scrolled = clicked.iter().any(|m| said(m).contains("Scrolled {"));
                spots.push(Spot {
                    point,
                    moved,
                    clicked,
                });
                if scrolled {
                    continue 'found;
                }
            }
            return spots;
        }
    }

    /// The wheel turned over `at` by `by` pixels, down when positive.
    fn wheel(&mut self, at: Point, by: f32) {
        let _ = self.moved(at);
        let _ = self.events(
            at,
            &[iced::Event::Mouse(mouse::Event::WheelScrolled {
                delta: mouse::ScrollDelta::Pixels { x: 0.0, y: -by },
            })],
        );
    }

    /// [`Pointer::scan`], then each scrollable paged up, then down, from
    /// where it stands, as long as a page brings in something new: what
    /// it holds out of sight (a list's row beyond each edge, a sheet's
    /// lower part) is described too.
    fn scan_all(&mut self, done: &mut BTreeSet<Place>) -> Vec<Spot> {
        let mut spots = self.scan(done);
        let panes: Vec<Rectangle> = self
            .shown()
            .into_iter()
            .filter(|s| s.kind == Kind::Scrollable)
            .map(|s| s.bounds)
            .collect();
        for pane in panes {
            let page = (pane.height * 0.8).max(1.0);
            for way in [-1.0, 1.0] {
                let mut turned = 0;
                while turned < 50 {
                    self.wheel(pane.center(), way * page);
                    turned += 1;
                    let more = self.scan(done);
                    if more.is_empty() {
                        break;
                    }
                    spots.extend(more);
                }
                // Back where it stood.
                self.wheel(pane.center(), -way * page * turned as f32);
            }
        }
        spots
    }
}

/// `message` as the window takes it: the Plus tard picker's, from the
/// list, the reader or the search, are triage's (`Window::update`).
fn routed(message: Message) -> Message {
    match message {
        Message::List(list::Message::Later(msg))
        | Message::Reader(reader::Msg::Later(msg))
        | Message::Search(search::Msg::Later(msg)) => Message::Triage(triage::Msg::Later(msg)),
        other => other,
    }
}

fn said(message: &Message) -> String {
    format!("{:?}", routed(message.clone()))
}

/// What `window`'s view gives, clicked at each place but `skip`.
#[derive(Default)]
struct Clicks {
    /// By message, with a place that gives it.
    given: BTreeMap<String, Point>,
    /// The places clicked, and those skipped.
    places: BTreeSet<Place>,
    /// The fields, by where they are laid out.
    fields: BTreeSet<Place>,
    /// What the pointer coming on a place gives, once each, with it.
    pointed: Vec<(Point, Vec<Message>)>,
}

fn clicks(window: &Window, skip: &BTreeSet<Place>) -> Clicks {
    let mut clicks = Clicks::default();
    let mut seen = BTreeSet::new();
    let mut done = skip.clone();
    let mut pointer = Pointer::new(window);
    let spots = pointer.scan_all(&mut done);
    clicks.fields = pointer.fields;
    for spot in spots {
        for message in &spot.clicked {
            clicks.given.entry(said(message)).or_insert(spot.point);
        }
        if !spot.moved.is_empty() {
            let key: Vec<String> = spot.moved.iter().map(said).collect();
            if seen.insert(key) {
                clicks.pointed.push((spot.point, spot.moved));
            }
        }
    }
    clicks.places = done;
    clicks
}

/// `window`'s view and description offer the same clicks, and as many
/// fields: what the view gives (under the pointer too) the tree gives,
/// and the reverse. Judged at rest: a row on its way is not where it
/// will be clicked.
pub async fn same_controls(window: &mut Window) {
    // What moves for a while (a row, a sheet) comes to rest; what moves
    // on (a toast's time running out) does not move a control.
    let until = Instant::now() + Duration::from_secs(2);
    while window.moving() && Instant::now() < until {
        tokio::time::sleep(Duration::from_millis(20)).await;
        update(window, Message::Frame(Instant::now())).await;
    }

    let Clicks {
        mut given,
        places,
        pointed,
        fields,
    } = clicks(window, &BTreeSet::new());
    // What shows under the pointer: the pointer's messages given to the
    // window, what came into view clicked, the pointer then taken out as
    // it came.
    for (point, messages) in pointed {
        for message in messages {
            update(window, message).await;
        }
        for (message, at) in clicks(window, &places).given {
            given.entry(message).or_insert(at);
        }
        let left = {
            let mut pointer = Pointer::new(window);
            let _ = pointer.moved(point);
            pointer.moved(OUT)
        };
        for message in left {
            update(window, message).await;
        }
    }

    let outside = {
        let mut pointer = Pointer::new(window);
        let _ = pointer.moved(CORNER);
        pointer.clicked(CORNER)
    };
    let (tree, acts) = window.accessible();
    // A modal dialog takes every click: what is described behind it is
    // not shown, and a click beside it closes it, as Échap does for a
    // screen reader's user.
    let dialogs: Vec<&Node> = tree
        .all()
        .into_iter()
        .filter(|n| n.role == Role::Dialog)
        .collect();
    let beside: Vec<String> = if dialogs.is_empty() {
        Vec::new()
    } else {
        outside.iter().map(said).collect()
    };
    let mut described: BTreeMap<String, String> = BTreeMap::new();
    for (key, message) in &acts.on {
        let Some(node) = tree.find(key) else { continue };
        let behind = !dialogs.is_empty() && !dialogs.iter().any(|d| d.find(key).is_some());
        if !node.disabled && !behind {
            described.insert(said(message), key.clone());
        }
    }

    let mut report = String::new();
    for (message, point) in &given {
        let view_only = VIEW_ONLY
            .iter()
            .any(|(start, _)| message.starts_with(start))
            || beside.contains(message);
        if !view_only && !described.contains_key(message) {
            report.push_str(&format!("shown, not described: {message} at {point:?}\n"));
        }
    }
    for (message, key) in &described {
        if !given.contains_key(message) {
            report.push_str(&format!("described, not shown: {key}: {message}\n"));
        }
    }
    let described_fields: Vec<&str> = tree
        .all()
        .into_iter()
        .filter(|n| matches!(n.role, Role::TextField | Role::PasswordField))
        .map(|n| n.key.as_str())
        .collect();
    if fields.len() != described_fields.len() {
        report.push_str(&format!(
            "{} fields shown at {fields:?}, {} described: {described_fields:?}\n",
            fields.len(),
            described_fields.len()
        ));
    }
    assert!(report.is_empty(), "{report}\n{}", tree.dump());
}

/// The views no accessible test stops at: the search's hits, and the
/// sheet that signs an account in again.
#[tokio::test]
async fn the_search_and_the_reconnect_sheet_describe_what_they_show() {
    use owl_window::sheets;
    use owl_window::theme::Scheme;
    use owl_words::Lang;

    use crate::common::{Bench, id, travail_window};

    let bench = Bench::new();
    bench.seed_search_world();
    let mut window = travail_window(&bench, Lang::French, Scheme::Light).await;
    let _ = window.update(Message::Search(search::Msg::Input("vauquois".to_owned())));
    update(&mut window, Message::Search(search::Msg::Run)).await;
    assert!(window.search().is_shown());
    same_controls(&mut window).await;

    update(&mut window, Message::Search(search::Msg::Clear)).await;
    update(
        &mut window,
        Message::Sheet(sheets::Msg::OpenReconnect(id("travail"))),
    )
    .await;
    assert!(window.sheets().is_open());
    same_controls(&mut window).await;
}
