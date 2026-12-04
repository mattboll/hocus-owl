//! A mail's quoted history folded to one line (smoothness.md, section 6.4),
//! on the bench's invented replies (`owl-bench/fixtures/quotes`).

use std::path::PathBuf;

use accesskit::Role;
use owl_reader::{Body, History, LaidOut};

use crate::common::{Session, html, nodes, seen_text};

fn words(open: bool, english: bool) -> History {
    let (one, many, uncounted, from_day, from) = if english {
        (
            "History: 1 message",
            "History: {n} messages",
            "Quoted history",
            "from {name}, {day}",
            "from {name}",
        )
    } else {
        (
            "Historique : 1 message",
            "Historique : {n} messages",
            "Historique cité",
            "depuis {name}, {day}",
            "depuis {name}",
        )
    };
    History {
        open,
        one: one.to_owned(),
        many: many.to_owned(),
        uncounted: uncounted.to_owned(),
        from_day: from_day.to_owned(),
        from: from.to_owned(),
        accent: [0x4a, 0x7b, 0xe0],
    }
}

/// A fixture's body, HTML or text as its head says.
fn body(name: &str) -> Body {
    let path = PathBuf::from(env!("CARGO_MANIFEST_DIR"))
        .join("../owl-bench/fixtures/quotes")
        .join(name);
    let raw = std::fs::read_to_string(&path).unwrap_or_else(|e| panic!("{}: {e}", path.display()));
    let (head, body) = raw.split_once("\r\n\r\n").expect("a head and a body");
    if head.contains("Content-Type: text/plain") {
        Body::Text(body.to_owned())
    } else {
        Body::Html(body.to_owned())
    }
}

fn read(s: &mut Session, doc: u64, name: &str, history: Option<History>) -> LaidOut {
    let mut load = html(doc, "");
    load.body = body(name);
    load.history = history.map(Box::new);
    s.load(load)
}

/// The line's name and expanded state, from the tree.
fn button(laid: &LaidOut) -> Option<(String, Option<bool>)> {
    nodes(&laid.tree, Role::Button)
        .first()
        .map(|n| (n.label().unwrap_or_default().to_owned(), n.is_expanded()))
}

#[test]
fn each_reply_shows_its_own_words_and_folds_the_rest() {
    let mut s = Session::start();
    // Name, the line's name, what stays seen, what folds.
    let cases = [
        (
            "inbox-quote-01-gmail.eml",
            Some("Historique, 3 messages"),
            "Deux questions avant de signer",
            "Comme convenu",
        ),
        (
            "inbox-quote-02-outlook.eml",
            Some("Historique, 1 message"),
            "validé de notre côté",
            "maintenance à part",
        ),
        (
            "inbox-quote-03-apple.eml",
            Some("Historique, 1 message"),
            "c'est noté",
            "démonstration jeudi",
        ),
        (
            "inbox-quote-04-text.eml",
            Some("Historique, 2 messages"),
            "Verrières Lenoir",
            "Quand commence le lot 2",
        ),
        (
            "inbox-quote-05-bottom.eml",
            Some("Historique cité"),
            "Votre équipe, avec la nôtre en appui",
            "Verrières Lenoir",
        ),
    ];
    for (n, (name, label, seen, folded)) in cases.into_iter().enumerate() {
        let laid = read(&mut s, n as u64 + 1, name, Some(words(false, false)));
        let text = seen_text(&laid.tree);
        let fold = laid.fold.unwrap_or_else(|| panic!("{name}: no fold"));
        assert!(!fold.open, "{name}");
        assert_eq!(fold.stop, laid.links.len(), "{name}");
        assert!(fold.rect.h > 20.0, "{name}: {:?}", fold.rect);
        assert_eq!(
            button(&laid),
            label.map(|l| (l.to_owned(), Some(false))),
            "{name}"
        );
        assert!(text.contains(seen), "{name}: {text}");
        assert!(!text.contains(folded), "{name}: {text}");
        // Folded is not hidden: the line says it is there (CONT-18).
        assert_eq!(laid.hidden_chars, 0, "{name}");
    }
    // The bottom-posted reply keeps its quotes between its answers.
    let laid = read(
        &mut s,
        10,
        "inbox-quote-05-bottom.eml",
        Some(words(false, false)),
    );
    assert!(seen_text(&laid.tree).contains("Qui fait la recette ?"));
}

#[test]
fn a_forward_and_a_mail_that_is_only_a_quote_stay_whole() {
    let mut s = Session::start();
    for (n, (name, seen)) in [
        (
            "inbox-quote-06-forward.eml",
            "elle nous convient sur le fond",
        ),
        ("inbox-quote-07-only.eml", "Voici la version 2."),
    ]
    .into_iter()
    .enumerate()
    {
        let laid = read(&mut s, n as u64 + 1, name, Some(words(false, false)));
        assert_eq!(laid.fold, None, "{name}");
        assert!(button(&laid).is_none(), "{name}");
        assert!(seen_text(&laid.tree).contains(seen), "{name}");
    }
}

#[test]
fn unfolded_the_history_follows_its_line() {
    let mut s = Session::start();
    let folded = read(
        &mut s,
        1,
        "inbox-quote-01-gmail.eml",
        Some(words(false, false)),
    );
    let open = read(
        &mut s,
        2,
        "inbox-quote-01-gmail.eml",
        Some(words(true, false)),
    );
    let fold = open.fold.expect("a fold");
    assert!(fold.open);
    assert_eq!(
        button(&open),
        Some(("Historique, 3 messages".to_owned(), Some(true)))
    );
    let text = seen_text(&open.tree);
    assert!(text.contains("Comme convenu"), "{text}");
    assert!(open.height > folded.height + 100.0);
    // The history's links come back after the line, in the page's order.
    let portal = |l: &LaidOut| {
        l.links
            .iter()
            .any(|k| k.target.contains("portail.example.com"))
    };
    assert!(!portal(&folded));
    assert!(portal(&open));
    assert_eq!(fold.after, 0);
    // No history asked for: nothing folds.
    let whole = read(&mut s, 3, "inbox-quote-01-gmail.eml", None);
    assert_eq!(whole.fold, None);
    assert!(seen_text(&whole.tree).contains("Comme convenu"));
}

#[test]
fn the_line_speaks_the_window_language() {
    let mut s = Session::start();
    let laid = read(
        &mut s,
        1,
        "inbox-quote-01-gmail.eml",
        Some(words(false, true)),
    );
    assert_eq!(
        button(&laid),
        Some(("History, 3 messages".to_owned(), Some(false)))
    );
}

/// The markers are set on the cleaned tree by the reader: a mail that
/// writes them itself loses them to the sanitizer, and nothing of it is
/// folded by them.
#[test]
fn a_mail_cannot_fold_itself() {
    let mut s = Session::start();
    let mut load = html(
        1,
        "<p>Bonjour</p><div data-owl-history style=\"display:none\">caché</div>\
         <div data-owl-fold role=\"button\">Historique</div>",
    );
    load.history = Some(Box::new(words(false, false)));
    let laid = s.load(load);
    assert_eq!(laid.fold, None);
    assert!(button(&laid).is_none());
}
