//! The composer's spell-check (gmail-misses.md section 5), on our own tiny
//! dictionaries (owl-spell's `tests/fixtures/dicts`), never the machine's:
//! a misspelt word marked once the idle time after it passed, the word
//! being typed left alone, the suggestions' menu from the caret or a
//! right click, a replacement one step of Ctrl+Z, "Ajouter au
//! dictionnaire" asked of the background process, "abc" off and on.

use std::path::PathBuf;
use std::time::Duration;

use iced::widget::text_editor::{Action, Edit, Motion};
use owl_types::DraftMode;
use owl_window::composer::{Msg, Open};
use owl_window::{Message, Window};

use crate::common::{Bench, Screen, id, new_draft};
use crate::composer::{Pump, world};

fn dictionaries() {
    let dir = PathBuf::from(env!("CARGO_MANIFEST_DIR")).join("../owl-spell/tests/fixtures/dicts");
    let speller = owl_spell::Speller::load(&[dir]);
    assert_eq!(speller.langs().len(), 2, "our two dictionaries");
    owl_window::composer::spell::install(speller);
}

/// The misspelt words the canvas underlines now: their lines and words.
fn marked(window: &Window, screen: &mut Screen) -> Vec<(usize, String)> {
    screen.frame(window, None);
    let draft = window.composer().draft().unwrap();
    let under = draft.rich.under.borrow();
    under
        .segs
        .iter()
        .filter_map(|s| {
            let (line, range) = s.word.clone()?;
            let text = draft.content().line(line)?.text.into_owned();
            Some((line, text[range].to_owned()))
        })
        .collect()
}

fn send(pump: &Pump, window: &mut Window, msg: Msg) {
    pump.send(window, Message::Composer(msg));
}

fn typed(pump: &Pump, window: &mut Window, words: &str) {
    for c in words.chars() {
        send(pump, window, Msg::Edit(Action::Edit(Edit::Insert(c))));
    }
}

#[tokio::test]
async fn misspelt_words_are_marked_suggested_and_replaced() {
    dictionaries();
    let bench = Bench::new();
    let (mut window, fake, _link, _) = world(&bench, owl_window::desktop::Desktop::none()).await;
    let mut answer = new_draft(DraftMode::New);
    answer.fields.text = "Oui, le délai de deux semaines et l'accompte sur lundi.\n\
                          > un acompte reçu\n\
                          you will receive the mockups on Monday"
        .to_owned();
    answer.fields.formats = None;
    fake.open_as(answer);
    let mut pump = Pump::new();
    let quiet = Duration::from_millis(300);
    send(&pump, &mut window, Msg::Open(Open::new(id("travail"))));
    pump.settle(&mut window, quiet).await;
    let mut screen = Screen::new((1280.0, 800.0));

    // Opened, the text is checked at once: `l'` is never wrong, a quoted
    // line is not checked.
    assert_eq!(marked(&window, &mut screen), [(0, "accompte".to_owned())]);

    // A word typed at the end: left alone while typed, marked once the
    // idle time passed.
    send(
        &pump,
        &mut window,
        Msg::Edit(Action::Move(Motion::DocumentEnd)),
    );
    typed(&pump, &mut window, " as agred");
    assert_eq!(marked(&window, &mut screen), [(0, "accompte".to_owned())]);
    pump.settle(&mut window, Duration::from_millis(700)).await;
    assert_eq!(
        marked(&window, &mut screen),
        [(0, "accompte".to_owned()), (2, "agred".to_owned())]
    );

    // Shift+F10 with the caret at its end: its suggestions, English first
    // in an English line.
    send(&pump, &mut window, Msg::SpellKey);
    pump.settle(&mut window, quiet).await;
    let menu = window
        .composer()
        .draft()
        .unwrap()
        .spell
        .menu
        .clone()
        .unwrap();
    assert_eq!(menu.word, "agred");
    let suggestions = menu.suggestions.unwrap();
    assert_eq!(
        suggestions.first().map(String::as_str),
        Some("agreed"),
        "{suggestions:?}"
    );
    // ↓ then ↑ stand on the rows; ↵ takes the first.
    send(&pump, &mut window, Msg::Step { down: true });
    send(&pump, &mut window, Msg::Step { down: false });
    send(&pump, &mut window, Msg::PressFocused);
    pump.settle(&mut window, Duration::from_millis(700)).await;
    let text = |w: &Window| w.composer().draft().unwrap().text();
    assert!(
        text(&window).ends_with("on Monday as agreed"),
        "{:?}",
        text(&window)
    );
    assert_eq!(marked(&window, &mut screen), [(0, "accompte".to_owned())]);
    // One step of Ctrl+Z: the word as it was.
    send(&pump, &mut window, Msg::Undo);
    assert!(
        text(&window).ends_with("on Monday as agred"),
        "{:?}",
        text(&window)
    );
    send(&pump, &mut window, Msg::Redo);
    assert!(text(&window).ends_with("as agreed"));
    pump.settle(&mut window, Duration::from_millis(700)).await;

    // A right click on "accompte": its menu; "Ajouter au dictionnaire",
    // the menu's last row, asks the background process and the mark goes.
    marked(&window, &mut screen);
    let seg = {
        let draft = window.composer().draft().unwrap();
        let under = draft.rich.under.borrow();
        under
            .segs
            .iter()
            .find(|s| s.word.is_some())
            .cloned()
            .unwrap()
    };
    let point = iced::Point::new(seg.x + seg.w / 2.0, seg.y - 6.0);
    send(&pump, &mut window, Msg::SpellAt(point));
    pump.settle(&mut window, quiet).await;
    let menu = window
        .composer()
        .draft()
        .unwrap()
        .spell
        .menu
        .clone()
        .unwrap();
    assert_eq!(menu.word, "accompte");
    let suggestions = menu.suggestions.clone().unwrap();
    assert_eq!(
        suggestions.first().map(String::as_str),
        Some("acompte"),
        "{suggestions:?}"
    );
    send(&pump, &mut window, Msg::SpellPick(suggestions.len()));
    pump.settle(&mut window, quiet).await;
    assert!(marked(&window, &mut screen).is_empty());
    assert_eq!(fake.spelling(), ["accompte"]);
    assert!(text(&window).contains("l'accompte"));

    // "abc" off: no mark; a right click opens nothing. On again: marked.
    typed(&pump, &mut window, " teh");
    pump.settle(&mut window, Duration::from_millis(700)).await;
    assert_eq!(marked(&window, &mut screen), [(2, "teh".to_owned())]);
    send(&pump, &mut window, Msg::SpellSwitch);
    assert!(marked(&window, &mut screen).is_empty());
    send(&pump, &mut window, Msg::SpellSwitch);
    pump.settle(&mut window, quiet).await;
    assert_eq!(marked(&window, &mut screen), [(2, "teh".to_owned())]);

    // Plain text: no format, the spelling still.
    send(&pump, &mut window, Msg::Plain(true));
    pump.settle(&mut window, Duration::from_millis(700)).await;
    assert_eq!(marked(&window, &mut screen), [(2, "teh".to_owned())]);
}
