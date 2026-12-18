//! Two keys that depend on the keyboard (window-reading.md, section 12),
//! pressed as a French and a US one give them: Ctrl and the comma open
//! the settings of the account open, from the list and the reader, and
//! nothing while a sheet, the picker, the search's field or the
//! composer's has the keyboard; the Plus tard picker's `1`…`4` are the
//! top row's first four keys by their place, and the digits typed.

use std::time::Duration;

use iced::keyboard::key::Code;
use iced::keyboard::{Event, Modifiers};
use owl_types::GestureKind;
use owl_window::list;
use owl_window::{Message, Window, sheets};

use crate::common::{Bench, id, simulator, update};
use crate::go::{asked, open_first, pressed, world};
use crate::keyboard::{LAYOUTS, Layout, keypad};

/// Ctrl and the key that types a comma on `layout`.
fn settings_key(layout: Layout) -> Event {
    layout.holding(Modifiers::CTRL, ",")
}

/// The account whose settings sheet is open.
fn settings_of(window: &Window) -> Option<&owl_types::AccountId> {
    window.sheets().settings().map(|s| s.account())
}

/// Whether the field `field`, pressed first, takes the press `event`: the
/// window's subscription hears only what no field took.
fn taken_by(window: &Window, field: iced::widget::Id, event: Event) -> bool {
    let mut ui = simulator(window, (1280.0, 800.0));
    ui.click(field).expect("the field");
    ui.simulate([iced::Event::Keyboard(event)]) == [iced::event::Status::Captured]
}

#[tokio::test]
async fn ctrl_and_a_comma_open_the_settings_of_the_account_open() {
    let bench = Bench::new();
    let (mut window, _fake, _link, _clock) = world(&bench, false).await;
    for layout in LAYOUTS {
        // From the list.
        assert_eq!(window.current(), Some(&id("travail")));
        assert!(pressed(&mut window, settings_key(layout)).await);
        assert_eq!(settings_of(&window), Some(&id("travail")), "{layout:?}");
        update(&mut window, Message::Sheet(sheets::Msg::Close)).await;
        assert!(!window.sheets().is_open());

        // From the reader, a conversation open.
        open_first(&mut window).await;
        assert!(pressed(&mut window, settings_key(layout)).await);
        assert_eq!(settings_of(&window), Some(&id("travail")), "{layout:?}");
        update(&mut window, Message::Sheet(sheets::Msg::Close)).await;
    }

    // Another account open (Alt+2): its settings, not the first's.
    assert!(pressed(&mut window, Layout::French.at(Code::Digit2, Modifiers::ALT)).await);
    let second = window.current().cloned().expect("an account open");
    assert_ne!(second, id("travail"));
    assert!(pressed(&mut window, settings_key(Layout::French)).await);
    assert_eq!(settings_of(&window), Some(&second));
}

#[tokio::test]
async fn the_settings_key_does_nothing_where_something_else_has_the_keyboard() {
    let bench = Bench::new();
    let (mut window, _fake, _link, _clock) = world(&bench, false).await;

    for layout in LAYOUTS {
        // A sheet has the keyboard: no one reads the key, and the sheet
        // stays the one it was.
        update(&mut window, Message::Sheet(sheets::Msg::OpenKeys)).await;
        assert!(!pressed(&mut window, settings_key(layout)).await);
        assert!(window.sheets().is_open() && settings_of(&window).is_none());
        update(&mut window, Message::Sheet(sheets::Msg::Close)).await;

        // The search's field takes the key, and types nothing (`typing::`).
        assert!(taken_by(
            &window,
            owl_window::search::field_id(),
            settings_key(layout)
        ));
    }

    // The picker has the keyboard: no sheet over it.
    open_first(&mut window).await;
    assert!(pressed(&mut window, Layout::French.typing("b")).await);
    assert!(window.picker().is_some());
    for layout in LAYOUTS {
        assert!(pressed(&mut window, settings_key(layout)).await);
        assert!(!window.sheets().is_open(), "{layout:?}");
        assert!(window.picker().is_some());
    }
    update(
        &mut window,
        Message::List(list::Message::Key(list::Key::Back)),
    )
    .await;
    assert!(window.picker().is_none());

    // A composer's field takes the key.
    let mut pump = crate::composer::Pump::new();
    let new = owl_window::composer::Open::new(id("travail"));
    pump.send(
        &mut window,
        Message::Composer(owl_window::composer::Msg::Open(new)),
    );
    pump.settle(&mut window, Duration::from_millis(300)).await;
    assert!(window.composer().draft().is_some(), "the composer opened");
    for layout in LAYOUTS {
        for field in [
            owl_window::composer::text_id(),
            owl_window::composer::subject_id(),
        ] {
            assert!(
                taken_by(&window, field.clone(), settings_key(layout)),
                "{layout:?} {field:?}"
            );
        }
    }
    assert!(!window.sheets().is_open());
}

#[tokio::test]
async fn the_picker_s_choices_need_no_shift_on_a_french_keyboard() {
    use Layout::{French, Us};
    let none = Modifiers::empty();
    let bench = Bench::new();
    let (mut window, fake, _link, _clock) = world(&bench, false).await;

    // `2`, "Demain matin": the top row's second key alone (`é` on a
    // French keyboard), the digit typed (Shift and that key there), the
    // numeric keypad's, Num Lock on.
    let mut later = 0;
    for second in [
        French.at(Code::Digit2, none),
        French.typing("2"),
        Us.at(Code::Digit2, none),
        keypad(2, true, none),
    ] {
        let first = open_first(&mut window).await;
        assert!(pressed(&mut window, French.typing("b")).await);
        assert!(window.picker().is_some());
        assert!(pressed(&mut window, second.clone()).await);
        assert!(window.picker().is_none(), "{second:?}");
        later += 1;
        let asked = asked(&fake);
        assert_eq!(asked.len(), later, "{second:?}");
        assert_eq!(asked.last(), Some(&(GestureKind::Later, vec![first])));
    }

    // `4`, the chooser: the fourth key alone (`'` on a French keyboard).
    for fourth in [
        French.at(Code::Digit4, none),
        French.typing("4"),
        Us.typing("4"),
        keypad(4, true, none),
    ] {
        open_first(&mut window).await;
        assert!(pressed(&mut window, French.typing("b")).await);
        assert!(pressed(&mut window, fourth.clone()).await);
        assert!(
            window.picker().is_some_and(|p| p.chooser.is_some()),
            "{fourth:?}"
        );
        update(
            &mut window,
            Message::List(list::Message::Key(list::Key::Back)),
        )
        .await;
        assert!(window.picker().is_none());
    }

    // `#`, typed on the third key of both keyboards (AltGr on a French
    // one, Shift on a US one), is not the picker's `3`: nothing under it.
    for layout in LAYOUTS {
        open_first(&mut window).await;
        assert!(pressed(&mut window, French.typing("b")).await);
        assert!(pressed(&mut window, layout.typing("#")).await);
        assert!(window.picker().is_some(), "{layout:?}");
        update(
            &mut window,
            Message::List(list::Message::Key(list::Key::Back)),
        )
        .await;
    }
    assert_eq!(asked(&fake).len(), later);
}
