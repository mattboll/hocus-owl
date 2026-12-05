//! What a double and a triple click select in a mail (#201, smoothness.md
//! section 4): a word by Unicode's boundaries, never punctuation alone; a
//! block (a paragraph, a list item, a cell); a drag after a double click
//! grows word by word, Shift+click from what is selected. The text said
//! when the button is released is what the window puts in the primary
//! selection. The clicks are counted by the window: here, given.

use accesskit::Role;
use owl_reader::{Event, LaidOut, PointerKind, Request};

use crate::common::{Session, fixture, html, nodes};

fn down(clicks: u8, extend: bool) -> PointerKind {
    PointerKind::Down { clicks, extend }
}

/// The text said by the last of `events`' selections.
fn said(events: Vec<Event>) -> Option<String> {
    events.into_iter().rev().find_map(|e| match e {
        Event::Selection { text, .. } => Some(text),
        _ => None,
    })
}

/// `n` presses in a row at one point, each released: what is selected.
fn clicks(session: &mut Session, (x, y): (f32, f32), n: u8) -> String {
    let mut events = Vec::new();
    for clicks in 1..=n {
        for kind in [down(clicks, false), PointerKind::Up] {
            events.extend(session.ask(Request::Pointer { doc: 1, x, y, kind }));
        }
    }
    said(events).expect("the selection said")
}

/// The box of the run of text `text`, in logical pixels.
fn run(laid_out: &LaidOut, text: &str) -> (f32, f32, f32, f32) {
    let r = nodes(&laid_out.tree, Role::TextRun)
        .into_iter()
        .find(|n| n.value().is_some_and(|v| v.starts_with(text)))
        .unwrap_or_else(|| panic!("{text}"))
        .bounds()
        .expect("its box");
    (r.x0 as f32, r.y0 as f32, r.x1 as f32, r.y1 as f32)
}

fn middle((x0, y0, x1, y1): (f32, f32, f32, f32)) -> (f32, f32) {
    ((x0 + x1) / 2.0, (y0 + y1) / 2.0)
}

fn open() -> (Session, LaidOut) {
    let mut session = Session::start();
    let laid_out = session.load(html(1, &fixture("click-select.html")));
    session.paint_all(&laid_out);
    (session, laid_out)
}

#[test]
fn a_double_click_selects_the_word_never_punctuation() {
    let (mut session, laid_out) = open();
    let atelier = middle(run(&laid_out, "l'atelier"));
    assert_eq!(clicks(&mut session, atelier, 2), "l'atelier");

    let comma = middle(run(&laid_out, ","));
    assert_eq!(clicks(&mut session, comma, 2), "", "a comma alone");

    // Its last letter: "e-mail" is two words.
    let (_, y0, x1, y1) = run(&laid_out, "e-mail");
    let mail = (x1 - 3.0, (y0 + y1) / 2.0);
    assert_eq!(clicks(&mut session, mail, 2), "mail");

    // An address: its two sides, '@' between them.
    let (x0, y0, x1, y1) = run(&laid_out, "jean.dupont@");
    let y = (y0 + y1) / 2.0;
    assert_eq!(clicks(&mut session, (x0 + 3.0, y), 2), "jean.dupont");
    assert_eq!(clicks(&mut session, (x1 - 3.0, y), 2), "example.com");

    // A single click after it clears it, and says so.
    let events = session.ask(Request::Pointer {
        doc: 1,
        x: atelier.0,
        y: atelier.1,
        kind: down(1, false),
    });
    assert_eq!(said(events).as_deref(), Some(""));
}

#[test]
fn a_triple_click_selects_the_block() {
    let (mut session, laid_out) = open();
    let (x0, y0, ..) = run(&laid_out, "Passez");
    let paragraph = clicks(&mut session, (x0 + 4.0, y0 + 4.0), 3);
    assert!(paragraph.starts_with("Passez à l'atelier"), "{paragraph:?}");
    assert!(
        paragraph.trim_end().ends_with("avant midi."),
        "{paragraph:?}"
    );

    let item = clicks(&mut session, middle(run(&laid_out, "Premier point")), 3);
    assert!(item.contains("Premier point de la liste"), "{item:?}");
    assert!(!item.contains("Second"), "{item:?}");

    let cell = clicks(&mut session, middle(run(&laid_out, "Montant")), 3);
    assert!(cell.contains("Montant : 42 euros"), "{cell:?}");
    assert!(!cell.contains("Échéance"), "{cell:?}");
}

#[test]
fn a_drag_after_a_double_click_grows_word_by_word() {
    let (mut session, laid_out) = open();
    let atelier = middle(run(&laid_out, "l'atelier"));
    let (_, y0, x1, y1) = run(&laid_out, "e-mail");
    let mail = (x1 - 3.0, (y0 + y1) / 2.0);
    let wanted = "l'atelier demain, ou écrivez par e-mail";

    // Forwards, then backwards: the word pressed is kept whole either way.
    for (from, to) in [(atelier, mail), (mail, atelier)] {
        let mut events = Vec::new();
        for ((x, y), kind) in [
            (from, down(1, false)),
            (from, PointerKind::Up),
            (from, down(2, false)),
            (to, PointerKind::Move),
            (to, PointerKind::Up),
        ] {
            events.extend(session.ask(Request::Pointer { doc: 1, x, y, kind }));
        }
        assert_eq!(said(events).as_deref(), Some(wanted));
    }

    // Shift+click grows a double click's word to the word clicked.
    assert_eq!(clicks(&mut session, atelier, 2), "l'atelier");
    let mut events = Vec::new();
    for kind in [down(1, true), PointerKind::Up] {
        events.extend(session.ask(Request::Pointer {
            doc: 1,
            x: mail.0,
            y: mail.1,
            kind,
        }));
    }
    assert_eq!(said(events).as_deref(), Some(wanted));
}
