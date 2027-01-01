//! Find in the open mail (#267, gmail-misses.md section 3): a substring,
//! case and accents folded, across inline elements, never across blocks,
//! never in hidden text nor in our history line; every place marked
//! behind the glyphs, the current one stronger; a folded history that
//! holds the words said, for the window to unfold.

use owl_reader::{Body, Event, History, Rect, Request};

use crate::common::{Picture, Session, html};

/// The marks' fills on light paper: every place, the current one.
const HIT: [u8; 3] = [0xff, 0xe0, 0x66];
const CURRENT: [u8; 3] = [0xff, 0x8a, 0x1f];

const PAGE: &str = "<p style=\"font-size:20px\">La fac<b>ture</b> de l'École.</p>\
    <p style=\"font-size:20px\">Une ecole, une autre ÉCOLE.</p>\
    <p>la fin</p><p>de la ligne</p>\
    <p style=\"display:none\">facture cachée</p>\
    <p><span style=\"font-size:0\">facture</span> <span style=\"color:#fff\">facture</span> \
    <span style=\"visibility:hidden\">facture</span> visible</p>";

/// What the reader found: the count, the current place's box, whether
/// the folded history holds the words.
fn found(events: &[Event]) -> (usize, Option<Rect>, bool) {
    events
        .iter()
        .find_map(|e| match e {
            Event::Found {
                generation: 7,
                count,
                current,
                folded,
                ..
            } => Some((*count, *current, *folded)),
            _ => None,
        })
        .expect("found")
}

fn find(session: &mut Session, text: &str, current: Option<usize>) -> Vec<Event> {
    session.ask(Request::FindIn {
        doc: 1,
        generation: 7,
        text: text.to_owned(),
        current,
    })
}

fn rect(r: Rect) -> accesskit::Rect {
    accesskit::Rect::new(
        f64::from(r.x),
        f64::from(r.y),
        f64::from(r.x + r.w),
        f64::from(r.y + r.h),
    )
}

#[test]
fn inline_elements_accents_and_case_meet_blocks_and_hidden_text_do_not() {
    let mut session = Session::start();
    let laid_out = session.load(html(1, PAGE));
    session.paint_all(&laid_out);
    // "fac<b>ture</b>": one place; the hidden four are none.
    assert_eq!(found(&find(&mut session, "facture", None)).0, 1);
    assert_eq!(found(&find(&mut session, "  ECOLE ", None)).0, 3);
    assert_eq!(
        found(&find(&mut session, "fin de", None)).0,
        0,
        "two blocks"
    );
    assert_eq!(found(&find(&mut session, "visible", None)).0, 1);
    // Nothing typed: no mark.
    assert_eq!(found(&find(&mut session, " ", None)), (0, None, false));
}

#[test]
fn the_marks_are_behind_the_glyphs_the_current_one_stronger() {
    let mut session = Session::start();
    let laid_out = session.load(html(1, PAGE));
    let before = Picture::of(&session.paint_all(&laid_out));
    let events = find(&mut session, "ecole", Some(1));
    let (count, current, _) = found(&events);
    assert_eq!(count, 3);
    let current = rect(current.expect("the current place's box"));
    let after = Picture::of(&session.paint_all(&laid_out));
    let pixels = after.inside(&current);
    let filled = pixels.iter().filter(|p| **p == CURRENT).count();
    assert!(filled * 2 > pixels.len(), "mostly the current mark");
    // The glyphs drawn over it, dark.
    assert!(
        pixels.iter().any(|p| p.iter().all(|c| *c < 0x60)),
        "its glyphs"
    );
    // The others in the plain mark; the first line untouched left of
    // its place ("La facture de l'").
    let all: Vec<[u8; 3]> = after.inside(&accesskit::Rect::new(
        0.0,
        0.0,
        656.0,
        laid_out.height.into(),
    ));
    assert!(all.contains(&HIT));
    let left = accesskit::Rect::new(0.0, 0.0, 60.0, 30.0);
    assert_eq!(before.inside(&left), after.inside(&left));

    // Moving the current mark repaints: the old place is plain now.
    let moved = find(&mut session, "ecole", Some(0));
    assert!(moved.iter().any(|e| matches!(e, Event::Tile(_))));
    let again = Picture::of(&session.paint_all(&laid_out));
    assert!(!again.inside(&current).contains(&CURRENT));
    assert!(again.inside(&current).contains(&HIT));

    // Cleared: the page as it was.
    find(&mut session, "", None);
    let cleared = Picture::of(&session.paint_all(&laid_out));
    assert_eq!(cleared.inside(&current), before.inside(&current));
}

#[test]
fn a_folded_history_holding_the_words_is_said_and_our_line_is_no_hit() {
    let mut session = Session::start();
    let mut load = html(1, "");
    load.body = Body::Text(
        "Merci pour la note.\n\nLe 3 mars, Alice <alice@example.com> a écrit :\n\
         > La maintenance du serveur est jeudi.\n"
            .to_owned(),
    );
    load.history = Some(Box::new(History {
        open: false,
        one: "Historique : 1 message".into(),
        many: "Historique : {n} messages".into(),
        uncounted: "Historique cité".into(),
        from_day: "depuis {name}, {day}".into(),
        from: "depuis {name}".into(),
        accent: [0x4a, 0x7b, 0xe0],
        find: None,
    }));
    let laid_out = session.load(load.clone());
    assert!(laid_out.fold.is_some_and(|f| !f.open));
    session.paint_all(&laid_out);
    assert_eq!(
        found(&find(&mut session, "maintenance", None)),
        (0, None, true)
    );
    assert_eq!(
        found(&find(&mut session, "historique", None)),
        (0, None, false)
    );
    assert_eq!(found(&find(&mut session, "merci", None)).0, 1);
    // Unfolded, it is found in the history.
    load.history.as_mut().expect("history").open = true;
    session.load(load);
    assert_eq!(found(&find(&mut session, "maintenance", None)).0, 1);
}
