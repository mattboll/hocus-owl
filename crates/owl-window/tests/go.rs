//! `g`, then a place's key (window-reading.md, section 12; the mockup's
//! S56): each of the seven goes where pressing its place in the sidebar
//! does; `g` is forgotten after its wait and at the next key, which then
//! does what it does alone; nothing from a sheet, the picker, the
//! search's field or the composer's; nothing for a place the account
//! shown does not have. The keys come as the window's subscription reads
//! them, on a clock moved by hand.

use std::time::Duration;

use iced::keyboard::{Event, Modifiers, key};
use owl_link::Request;
use owl_types::{ConversationId, GestureKind};
use owl_window::app::GO_WAIT;
use owl_window::clock::Clock;
use owl_window::link::LinkEvent;
use owl_window::list::{self, Place, Spot};
use owl_window::theme::Scheme;
use owl_window::ui::motion::Pace as Hand;
use owl_window::{Message, Window, sheets};
use owl_words::Lang;

use crate::common::{Bench, FakeDaemon, Linked, id, linked_in, run, simulator, up_to_date};
use crate::keyboard::{LAYOUTS, Layout, keypad, named};

const TRAVAIL: &str = "alex.martin@ondine.example";

/// Travail's world in a window on a clock moved by hand: a Gmail account,
/// its store knowing a Spam mailbox when `spam`.
pub(crate) async fn world(bench: &Bench, spam: bool) -> (Window, FakeDaemon, Linked, Hand) {
    bench.configure_world();
    bench.seed_world("travail", TRAVAIL);
    if spam {
        mailbox(bench, "[Gmail]/Spam", "\\Junk");
    }
    let (mut window, fake, link) = linked_in(
        bench,
        Lang::French,
        Scheme::Light,
        owl_window::desktop::Desktop::none(),
        vec![(id("travail"), up_to_date())],
        Clock::mockup(),
    )
    .await;
    let clock = Hand::manual();
    window.set_pace(clock.clone());
    (window, fake, link, clock)
}

/// Travail's store knows the mailbox `name`, of this special use.
fn mailbox(bench: &Bench, name: &str, special_use: &str) {
    bench
        .sql("travail")
        .execute(
            "INSERT OR IGNORE INTO mailboxes (name, special_use, uidvalidity) VALUES (?1, ?2, 9)",
            [name, special_use],
        )
        .unwrap();
}

pub(crate) async fn update(window: &mut Window, message: Message) {
    let task = window.update(message);
    run(window, task).await;
}

/// A key no field took, as the window's subscription reads it, and what
/// it asks run; false when no one reads it.
pub(crate) async fn pressed(window: &mut Window, event: Event) -> bool {
    let Some(message) = window.key_pressed(event) else {
        return false;
    };
    update(window, message).await;
    true
}

/// The keys that type `keys` on a French keyboard, one after the other.
async fn press(window: &mut Window, keys: &str) {
    press_on(window, Layout::French, keys).await;
}

/// The keys that type `keys` on `layout`, one after the other, each with
/// the Shift or the AltGr it needs there.
async fn press_on(window: &mut Window, layout: Layout, keys: &str) {
    for c in keys.chars() {
        let c = c.to_string();
        assert!(pressed(window, layout.typing(&c)).await, "{c} is read");
    }
}

/// Whether the field `field`, pressed first, takes every key that types
/// `words`: the window's subscription hears only what no field took.
fn taken_by(window: &Window, field: iced::widget::Id, words: &str) -> bool {
    let mut ui = simulator(window, (1280.0, 800.0));
    ui.click(field).expect("the field");
    let events: Vec<iced::Event> = iced_test::simulator::typewrite(words).collect();
    let presses: Vec<bool> = events
        .iter()
        .map(|e| matches!(e, iced::Event::Keyboard(Event::KeyPressed { .. })))
        .collect();
    let statuses = ui.simulate(events);
    statuses
        .iter()
        .zip(presses)
        .filter(|(_, press)| *press)
        .all(|(status, _)| *status == iced::event::Status::Captured)
}

fn place(window: &Window) -> Place {
    window.list().place()
}

/// The gestures the window asked of the background process.
pub(crate) fn asked(fake: &FakeDaemon) -> Vec<(GestureKind, Vec<ConversationId>)> {
    fake.gestures()
        .into_iter()
        .filter_map(|r| match r {
            Request::Gesture { gesture, .. } => Some((gesture.kind, gesture.conversations)),
            _ => None,
        })
        .collect()
}

/// The inbox's first conversation, open in the reader.
pub(crate) async fn open_first(window: &mut Window) -> ConversationId {
    let first = window
        .list()
        .listing()
        .entries
        .iter()
        .find_map(|e| match e.kind {
            owl_store::EntryKind::Conversation { id, .. } => Some(id),
            owl_store::EntryKind::Fold(_) => None,
        })
        .expect("a conversation");
    update(
        window,
        Message::List(list::Message::Press(Spot::Conversation(first))),
    )
    .await;
    first
}

#[tokio::test]
async fn g_then_its_key_goes_to_each_of_the_seven_places() {
    let bench = Bench::new();
    let (mut window, fake, _link, _clock) = world(&bench, true).await;
    open_first(&mut window).await;
    for layout in LAYOUTS {
        for (keys, there) in [
            ("gt", Place::Sent),
            ("gi", Place::Inbox),
            ("gb", Place::Later),
            ("gd", Place::Drafts),
            ("ga", Place::AllMail),
            ("g#", Place::Trash),
            ("g!", Place::Spam),
        ] {
            press_on(&mut window, layout, keys).await;
            assert_eq!(place(&window), there, "{keys} on {layout:?}");
        }
    }
    // Going there is no gesture: no mail moved, no picker, no message
    // begun, as pressing the place in the sidebar.
    assert_eq!(asked(&fake), []);
    assert!(window.picker().is_none() && window.trash_ask().is_none());
    assert!(!window.composer().is_open());
    // `g` again starts its wait again.
    press(&mut window, "ggi").await;
    assert_eq!(place(&window), Place::Inbox);
}

/// A French keyboard types `#` with AltGr and the key that types `"`
/// alone: AltGr on its way is no key, and the place goes by the character
/// typed.
#[tokio::test]
async fn the_place_s_key_goes_by_the_character_typed() {
    let bench = Bench::new();
    let (mut window, fake, _link, _clock) = world(&bench, false).await;
    press(&mut window, "g").await;
    let alt_gr = named(key::Named::AltGraph, Modifiers::empty());
    assert!(!pressed(&mut window, alt_gr).await, "a modifier is no key");
    assert!(pressed(&mut window, Layout::French.typing("#")).await);
    assert_eq!(place(&window), Place::Trash);
    assert_eq!(asked(&fake), []);
}

/// The keys behind Shift, AltGr or a lock, and the ones that go by their
/// place, through the window as a real keyboard gives them: the key iced
/// names first is the place's alone, not the one typed.
#[tokio::test]
async fn a_key_is_read_as_a_real_keyboard_gives_it() {
    let bench = Bench::new();
    let (mut window, fake, _link, _clock) = world(&bench, false).await;
    let none = Modifiers::empty();
    let travail = window.current().cloned();
    let mut trashed = Vec::new();
    for layout in LAYOUTS {
        // `?`: the sheet, which then has the keyboard.
        press_on(&mut window, layout, "?").await;
        assert!(window.sheets().is_open(), "? on {layout:?}");
        update(&mut window, Message::Sheet(sheets::Msg::Close)).await;

        // Caps Lock is not Shift: `g`, then `i`.
        press_on(&mut window, layout, "gt").await;
        assert_eq!(place(&window), Place::Sent);
        assert!(pressed(&mut window, layout.locked(none, "g")).await);
        assert!(pressed(&mut window, layout.locked(none, "i")).await);
        assert_eq!(place(&window), Place::Inbox, "caps lock on {layout:?}");

        // `#` alone: the Trash's gesture on the conversation open.
        trashed.push((GestureKind::Trash, vec![open_first(&mut window).await]));
        press_on(&mut window, layout, "#").await;
        assert_eq!(asked(&fake), trashed, "# on {layout:?}");

        // Alt and the top row's second key, whatever it types: the
        // second account; the keypad's 1, Num Lock on: the first again.
        assert!(pressed(&mut window, layout.at(key::Code::Digit2, Modifiers::ALT)).await);
        assert_ne!(window.current().cloned(), travail, "Alt+2 on {layout:?}");
        assert!(pressed(&mut window, keypad(1, true, Modifiers::ALT)).await);
        assert_eq!(window.current().cloned(), travail);
    }
}

#[tokio::test]
async fn after_its_wait_g_is_forgotten_and_the_key_is_itself_again() {
    let bench = Bench::new();
    let (mut window, fake, _link, clock) = world(&bench, false).await;
    let open = open_first(&mut window).await;
    // Within the wait, to the place.
    press(&mut window, "g").await;
    clock.advance(GO_WAIT - Duration::from_millis(1));
    press(&mut window, "t").await;
    assert_eq!(place(&window), Place::Sent);
    press(&mut window, "gi").await;
    assert_eq!(place(&window), Place::Inbox);
    assert_eq!(asked(&fake), []);

    // Past it, `#` is the Trash's gesture on the conversation open.
    let open_now = open_first(&mut window).await;
    assert_eq!(open_now, open);
    press(&mut window, "g").await;
    clock.advance(GO_WAIT);
    press(&mut window, "#").await;
    assert_eq!(place(&window), Place::Inbox);
    assert_eq!(asked(&fake), [(GestureKind::Trash, vec![open])]);
}

#[tokio::test]
async fn another_key_forgets_g_and_does_what_it_does() {
    let bench = Bench::new();
    let (mut window, fake, _link, _clock) = world(&bench, false).await;
    press(&mut window, "gt").await;
    assert_eq!(place(&window), Place::Sent);
    // A key of no place and no gesture, then a place's.
    press(&mut window, "gqi").await;
    assert_eq!(place(&window), Place::Sent);
    press(&mut window, "gi").await;
    assert_eq!(place(&window), Place::Inbox);

    // `j` after `g` is `j`, at once: the list's cursor moves.
    assert!(window.list().cursor().is_none());
    press(&mut window, "gj").await;
    assert!(window.list().cursor().is_some(), "j moved the cursor");
    // `b` after another key is the picker, not Plus tard.
    open_first(&mut window).await;
    press(&mut window, "gqb").await;
    assert_eq!(place(&window), Place::Inbox);
    assert!(window.picker().is_some(), "b alone: the picker");
    assert_eq!(asked(&fake), []);
}

#[tokio::test]
async fn nothing_from_a_sheet_the_picker_or_a_field() {
    let bench = Bench::new();
    let (mut window, fake, _link, _clock) = world(&bench, false).await;
    let g = || Layout::French.typing("g");

    // A sheet has the keyboard: no one reads the keys.
    update(&mut window, Message::Sheet(sheets::Msg::OpenKeys)).await;
    assert!(!pressed(&mut window, g()).await);
    assert!(!pressed(&mut window, Layout::French.typing("t")).await);
    update(&mut window, Message::Sheet(sheets::Msg::Close)).await;
    assert_eq!(place(&window), Place::Inbox);

    // The search's field takes what is typed in it.
    assert!(taken_by(&window, owl_window::search::field_id(), "gt"));

    // The picker has the keyboard: `g t` is no place under it.
    open_first(&mut window).await;
    press(&mut window, "b").await;
    assert!(window.picker().is_some());
    press(&mut window, "gt").await;
    assert_eq!(place(&window), Place::Inbox);
    assert!(window.picker().is_some());
    update(
        &mut window,
        Message::List(list::Message::Key(list::Key::Back)),
    )
    .await;
    assert!(window.picker().is_none());

    // A composer's field takes what is typed in it.
    let mut pump = crate::composer::Pump::new();
    let new = owl_window::composer::Open::new(id("travail"));
    pump.send(
        &mut window,
        Message::Composer(owl_window::composer::Msg::Open(new)),
    );
    pump.settle(&mut window, Duration::from_millis(300)).await;
    assert!(window.composer().draft().is_some(), "the composer opened");
    assert!(taken_by(&window, owl_window::composer::text_id(), "g#"));
    assert!(taken_by(&window, owl_window::composer::subject_id(), "g!"));
    assert_eq!(place(&window), Place::Inbox);
    assert_eq!(asked(&fake), []);
}

/// A plain server without a `\Trash` nor a `\Junk` has neither place:
/// `g #` and `g !` do nothing there, their gestures neither.
#[tokio::test]
async fn a_place_the_account_does_not_have_does_nothing() {
    let bench = Bench::new();
    let (mut window, fake, _link, _clock) = world(&bench, false).await;
    let plain = crate::common::accounts_with(|accounts| {
        let travail = accounts.iter_mut().find(|a| a.id == id("travail")).unwrap();
        travail.settings.as_mut().unwrap().provider = owl_config::Provider::Imap;
    });
    update(
        &mut window,
        Message::Link(LinkEvent::Event(Box::new(plain))),
    )
    .await;
    open_first(&mut window).await;
    press(&mut window, "g#").await;
    assert_eq!(place(&window), Place::Inbox);
    press(&mut window, "g!").await;
    assert_eq!(place(&window), Place::Inbox);
    assert_eq!(asked(&fake), []);
    assert!(window.trash_ask().is_none());
    // The places it has, as before.
    press(&mut window, "ga").await;
    assert_eq!(place(&window), Place::AllMail);

    // Its store learns a `\Trash`: the place, and its key.
    mailbox(&bench, "Trash", "\\Trash");
    update(
        &mut window,
        Message::Link(LinkEvent::Event(Box::new(owl_link::Event::Changed {
            account: id("travail"),
            seq: 1,
            kinds: owl_link::Kinds::all(),
        }))),
    )
    .await;
    press(&mut window, "g#").await;
    assert_eq!(place(&window), Place::Trash);
}
