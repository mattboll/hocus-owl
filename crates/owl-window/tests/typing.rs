//! With Ctrl held, a key is another key, in a field too (window-reading.md,
//! section 12; #284), on a French and a US keyboard: Ctrl+`,` and Ctrl+`;`
//! insert nothing in the search's field nor in the composer's subject and
//! text, and the field keeps the press; the comma, the semicolon and what
//! AltGr types are typed; the fields' own Ctrl keys (select all, copy,
//! paste) do their work.

use std::time::Duration;

use iced::advanced::clipboard::{Clipboard, Kind};
use iced::event::Status;
use iced::keyboard::{Event, Modifiers};
use owl_window::composer::{self, Msg};
use owl_window::{Message, Window, search};

use crate::common::{Bench, Screen, id, update};
use crate::composer::{Pump, apply};
use crate::keyboard::{LAYOUTS, Layout};

/// A clipboard of the test's own: never the session's.
#[derive(Default)]
struct Memory(Option<String>);

impl Clipboard for Memory {
    fn read(&self, kind: Kind) -> Option<String> {
        (kind == Kind::Standard).then(|| self.0.clone()).flatten()
    }

    fn write(&mut self, kind: Kind, contents: String) {
        if kind == Kind::Standard {
            self.0 = Some(contents);
        }
    }
}

fn key(event: Event) -> iced::Event {
    iced::Event::Keyboard(event)
}

fn ctrl_held(held: bool) -> iced::Event {
    let held = if held {
        Modifiers::CTRL
    } else {
        Modifiers::empty()
    };
    key(Event::ModifiersChanged(held))
}

/// Ctrl+`,` and Ctrl+`;` (the second and third events), then `,` `;` and
/// what the layout types with AltGr (French) or Shift (US) alone: the
/// events, and the text they type.
fn typing(layout: Layout) -> (Vec<iced::Event>, String) {
    let more = match layout {
        Layout::French => "@#{[|\\€",
        Layout::Us => "@#{[|\\:",
    };
    let mut events = vec![
        ctrl_held(true),
        key(layout.holding(Modifiers::CTRL, ",")),
        key(layout.holding(Modifiers::CTRL, ";")),
        ctrl_held(false),
        key(layout.typing(",")),
        key(layout.typing(";")),
    ];
    for c in more.chars() {
        events.push(key(layout.typing(&c.to_string())));
    }
    (events, format!(",;{more}"))
}

/// Ctrl held, then `keys` pressed with it.
fn with_ctrl(layout: Layout, keys: &[&str]) -> Vec<iced::Event> {
    let mut events = vec![ctrl_held(true)];
    events.extend(keys.iter().map(|c| key(layout.holding(Modifiers::CTRL, c))));
    events.push(ctrl_held(false));
    events
}

fn ctrl_kept(statuses: &[Status], layout: Layout) {
    assert_eq!(
        statuses[1..3],
        [Status::Captured, Status::Captured],
        "{layout:?}: the field keeps Ctrl's keys"
    );
}

#[tokio::test]
async fn ctrl_types_nothing_in_the_search_field() {
    let bench = Bench::new();
    let (mut window, _fake, _link, _clock) = crate::go::world(&bench, false).await;
    let field = search::field_id();
    for layout in LAYOUTS {
        update(
            &mut window,
            Message::Search(search::Msg::Input(String::new())),
        )
        .await;
        let mut screen = Screen::new((1280.0, 800.0));
        let (events, wanted) = typing(layout);
        let (statuses, messages) =
            screen.keys(&window, field.clone(), &events, &mut Memory::default());
        ctrl_kept(&statuses, layout);
        for message in messages {
            update(&mut window, message).await;
        }
        assert_eq!(window.search().draft(), wanted, "{layout:?}");

        // Ctrl+A then Ctrl+C copies the field; Ctrl+A then Ctrl+V puts
        // the clipboard in its place.
        let mut clipboard = Memory::default();
        let (_, messages) = screen.keys(
            &window,
            field.clone(),
            &with_ctrl(layout, &["a", "c"]),
            &mut clipboard,
        );
        assert!(messages.is_empty(), "{messages:?}");
        assert_eq!(clipboard.0.as_deref(), Some(wanted.as_str()), "{layout:?}");
        clipboard.0 = Some("collé".to_owned());
        let (_, messages) = screen.keys(
            &window,
            field.clone(),
            &with_ctrl(layout, &["a", "v"]),
            &mut clipboard,
        );
        for message in messages {
            update(&mut window, message).await;
        }
        assert_eq!(window.search().draft(), "collé", "{layout:?}");
    }
}

/// The composer's text.
fn text(window: &Window) -> String {
    window.composer().draft().expect("a draft").text()
}

#[tokio::test]
async fn ctrl_types_nothing_in_the_composer_s_fields() {
    let bench = Bench::new();
    let (mut window, _fake, _link, _clock) = crate::go::world(&bench, false).await;
    let mut pump = Pump::new();
    pump.send(
        &mut window,
        Message::Composer(Msg::Open(composer::Open::new(id("travail")))),
    );
    pump.settle(&mut window, Duration::from_millis(300)).await;
    assert_eq!(text(&window), "", "the composer opened, empty");

    let mut body = String::new();
    for layout in LAYOUTS {
        let (events, wanted) = typing(layout);

        // The subject.
        apply(
            &mut pump,
            &mut window,
            vec![Message::Composer(Msg::Subject(String::new()))],
        )
        .await;
        let mut screen = Screen::new((1280.0, 800.0));
        let (statuses, messages) = screen.keys(
            &window,
            composer::subject_id(),
            &events,
            &mut Memory::default(),
        );
        ctrl_kept(&statuses, layout);
        apply(&mut pump, &mut window, messages).await;
        let subject = &window.composer().draft().expect("a draft").subject;
        assert_eq!(subject, &wanted, "{layout:?}");

        // The text, which goes on after the last layout's.
        let mut screen = Screen::new((1280.0, 800.0));
        let (statuses, messages) = screen.keys(
            &window,
            composer::text_id(),
            &events,
            &mut Memory::default(),
        );
        ctrl_kept(&statuses, layout);
        apply(&mut pump, &mut window, messages).await;
        body.push_str(&wanted);
        assert_eq!(text(&window), body, "{layout:?}");
    }

    // In the text, Ctrl+A selects it all, Ctrl+C copies it, Ctrl+V asks
    // for the clipboard's HTML, and Ctrl+Shift+V pastes its plain text.
    let mut screen = Screen::new((1280.0, 800.0));
    let mut clipboard = Memory::default();
    let field = composer::text_id();
    let (_, selected) = screen.keys(
        &window,
        field.clone(),
        &with_ctrl(Layout::French, &["a"]),
        &mut clipboard,
    );
    apply(&mut pump, &mut window, selected).await;
    let (_, messages) = screen.keys(
        &window,
        field.clone(),
        &with_ctrl(Layout::French, &["c", "v"]),
        &mut clipboard,
    );
    assert_eq!(clipboard.0.as_deref(), Some(body.as_str()));
    assert!(
        matches!(messages[..], [Message::Composer(Msg::Paste)]),
        "{messages:?}"
    );
    clipboard.0 = Some("collé".to_owned());
    let (_, messages) = screen.keys(
        &window,
        field,
        &[
            key(Event::ModifiersChanged(Modifiers::CTRL | Modifiers::SHIFT)),
            key(Layout::French.holding(Modifiers::CTRL | Modifiers::SHIFT, "v")),
        ],
        &mut clipboard,
    );
    apply(&mut pump, &mut window, messages).await;
    assert_eq!(text(&window), "collé");
}

/// The Plus tard chooser's field, in a popover that iced gives the keys
/// before the page: Ctrl's keys type nothing there either.
#[tokio::test]
async fn ctrl_types_nothing_in_the_chooser_s_field() {
    use owl_window::clock::Clock;
    use owl_window::later;

    use crate::later::{open_chooser, paris, world_at};

    let bench = Bench::new();
    let clock = Clock::Fixed(paris(2026, 11, 26, 8, 52));
    let (mut window, _fake, _link) = world_at(&bench, clock).await;
    open_chooser(&mut window).await;
    for layout in LAYOUTS {
        let events = [
            ctrl_held(true),
            key(layout.holding(Modifiers::CTRL, ",")),
            key(layout.holding(Modifiers::CTRL, ";")),
            ctrl_held(false),
            key(layout.typing("9")),
        ];
        let mut screen = Screen::new((1280.0, 800.0));
        let (statuses, messages) = screen.keys(
            &window,
            later::hour_field(),
            &events,
            &mut Memory::default(),
        );
        ctrl_kept(&statuses, layout);
        assert_eq!(messages.len(), 1, "{layout:?}: {messages:?}");
        for message in messages {
            update(&mut window, message).await;
        }
        let picker = window.picker().expect("the picker");
        let chooser = picker.chooser.as_ref().expect("the chooser");
        assert_eq!(chooser.hour, "9", "{layout:?}");
        update(
            &mut window,
            Message::Triage(owl_window::triage::Msg::Later(later::Msg::Hour(
                String::new(),
            ))),
        )
        .await;
    }
}
