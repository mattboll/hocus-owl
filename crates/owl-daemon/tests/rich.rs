//! Rich text's bench (richer-writing.md 4.8, #104): a draft with every
//! format, sent to the bench's SMTP, reads the same in our reader and in
//! the composer's own reading of its HTML; its plain part alone holds
//! every word, `- `, `1. `, `> ` and the links' addresses, and no colour.

use std::time::{Duration, Instant};

use accesskit::Role;
use owl_bench::{FakeGoa, Gmail, GoaAccount, Locale, Proxy, Smtp, SmtpSetup};
use owl_compose::rich::{self, Colour, Formats, Kind, Marks, Pos};
use owl_link::{DraftFieldsLine, Person};
use owl_reader::{Body, Event, Load, Reader, Theme, Tile};
use owl_types::{DraftId, DraftMode, Origin, OutboxState};

use crate::common::{Bench, id};
use crate::drafts::{BOB, GOA_ID, IDENTITY, copied};
use crate::signatures::{ask, pixel, world};

const PATIENCE: Duration = Duration::from_secs(90);
const PAGE: &str = "https://example.com/page?a=1&b=2";

fn at(line: usize, col: usize) -> Pos {
    Pos { line, col }
}

/// A text with every format: bold, italic, underline, a colour, a link,
/// two levels of bullets, a numbered list, a quote.
fn every_format() -> (String, Formats) {
    let mut lines: Vec<String> = [
        "Bonjour Gérard, voici le point",
        "Lis la page avant jeudi.",
        "premier",
        "détail",
        "second",
        "un",
        "deux",
        "Il disait : à voir",
    ]
    .map(String::from)
    .to_vec();
    let mut f = Formats::plain(lines.len());
    rich::set_kind(&mut lines, &mut f, 2, 4, Kind::Bullet(0));
    rich::indent_item(&mut lines, &mut f, 3, true);
    rich::set_kind(&mut lines, &mut f, 5, 6, Kind::Numbered(0));
    rich::set_kind(&mut lines, &mut f, 7, 7, Kind::Quote);
    let ends: Vec<usize> = lines.iter().map(String::len).collect();
    let word = |l: usize, w: &str| {
        let s = lines[l].find(w).unwrap();
        (at(l, s), at(l, s + w.len()))
    };
    let (a, b) = word(0, "Bonjour");
    f.apply(a, b, &ends, |m| Marks { bold: true, ..m });
    let (a, b) = word(0, "Gérard");
    f.apply(a, b, &ends, |m| Marks { italic: true, ..m });
    let (a, b) = word(0, "point");
    f.apply(a, b, &ends, |m| Marks {
        underline: true,
        colour: Some(Colour::Red),
        ..m
    });
    let (a, b) = word(1, "page");
    f.apply(a, b, &ends, |m| Marks {
        link: Some(PAGE.to_owned()),
        ..m
    });
    (lines.join("\n"), f)
}

#[tokio::test]
async fn a_mail_with_every_format_reads_the_same_in_our_reader() {
    world!(bench, daemon, smtp, |_dovecot| {});
    let account = id("travail");
    let window = daemon.connect(Origin::Window, None).await;
    let (text, formats) = every_format();
    let opened = window
        .draft_open(account.clone(), DraftMode::New, None, None, None, None)
        .await
        .unwrap();
    let draft = DraftId(opened.draft);
    window
        .draft_save(
            account.clone(),
            draft,
            DraftFieldsLine {
                to: vec![Person {
                    name: None,
                    address: BOB.to_owned(),
                }],
                subject: "Le point".to_owned(),
                text: text.clone(),
                formats: Some(formats.to_json()),
                ..DraftFieldsLine::default()
            },
        )
        .await
        .unwrap();
    let sending = window.send(account.clone(), draft).await.unwrap();
    assert_eq!(sending.state, OutboxState::Held);
    let deadline = Instant::now() + PATIENCE;
    while smtp.messages().is_empty() {
        assert!(Instant::now() < deadline, "never sent\n{}", daemon.log());
        tokio::time::sleep(Duration::from_millis(100)).await;
    }
    let received = smtp.messages();
    assert_eq!(received.len(), 1);
    let display = owl_mime::display(&received[0].bytes).expect("it parses");
    let html = display.html.clone().expect("an HTML part");

    // The plain part reads alone: every word, the lists' and the quote's
    // marks, the link's address; no colour.
    let plain = display
        .text
        .clone()
        .expect("a plain part")
        .replace("\r\n", "\n");
    for piece in [
        "Bonjour Gérard, voici le point",
        "Lis la page <https://example.com/page?a=1&b=2> avant jeudi.",
        "- premier",
        "  - détail",
        "- second",
        "1. un",
        "2. deux",
        "> Il disait : à voir",
    ] {
        assert!(plain.contains(piece), "{piece:?} not in {plain:?}");
    }
    for colour in ["#e0382c", "#E0382C", "color", "rouge"] {
        assert!(!plain.contains(colour), "{colour} in {plain:?}");
    }

    // The HTML as received reads back to the same text and formats.
    let back = rich::read(&html);
    assert_eq!(back.text, text, "{html}");
    assert_eq!(back.formats, formats, "{html}");
    assert!(!back.dropped.any(), "{:?}", back.dropped);

    // Our reader shows every word and the link, and draws the red word in
    // red.
    let mut reader = Reader::start(&owl_bench::ours(owl_reader::PROGRAM))
        .await
        .unwrap_or_else(|e| panic!("the reader did not start: {e}"));
    let events = ask(
        &mut reader,
        owl_reader::Request::Load(Load {
            doc: 1,
            body: Body::Html(html.clone()),
            parts: display.parts.clone(),
            images: Vec::new(),
            width: 656,
            scale: 1.0,
            theme: Theme::Light,
            plain: false,
            text_says: "le texte dit {domain}".to_owned(),
            history: None,
        }),
    )
    .await;
    let [Event::LaidOut(laid)] = events.as_slice() else {
        panic!("not laid out: {events:?}");
    };
    assert!(laid.remote.is_empty(), "{:?}", laid.remote);
    assert!(
        laid.links.iter().any(|l| l.target == PAGE),
        "{:?}",
        laid.links
    );
    let runs: Vec<&accesskit::Node> = laid
        .tree
        .nodes
        .iter()
        .map(|(_, n)| n)
        .filter(|n| n.role() == Role::TextRun)
        .collect();
    let seen = runs
        .iter()
        .filter_map(|n| n.value())
        .collect::<Vec<_>>()
        .join(" ");
    for word in [
        "Bonjour",
        "Gérard",
        "point",
        "page",
        "jeudi",
        "premier",
        "détail",
        "second",
        "un",
        "deux",
        "Il disait",
    ] {
        assert!(seen.contains(word), "{word:?} not in {seen:?}");
    }
    let red = runs
        .iter()
        .find(|n| n.value() == Some("point"))
        .and_then(|n| n.bounds())
        .unwrap_or_else(|| panic!("no run \"point\" in {seen:?}"));
    let tiles: Vec<Tile> = ask(
        &mut reader,
        owl_reader::Request::Paint {
            doc: 1,
            y: 0.0,
            height: laid.height,
        },
    )
    .await
    .into_iter()
    .map(|e| match e {
        Event::Tile(tile) => tile,
        other => panic!("not a tile: {other:?}"),
    })
    .collect();
    let [r, g, b] = Colour::Red.rgb();
    let close = |p: [u8; 3]| p.iter().zip([r, g, b]).all(|(&a, b)| a.abs_diff(b) <= 24);
    let drawn_red = (red.y0 as u32..red.y1.ceil() as u32)
        .flat_map(|y| (red.x0 as u32..red.x1.ceil() as u32).map(move |x| (x, y)))
        .any(|(x, y)| close(pixel(&tiles, x, y)));
    assert!(drawn_red, "\"point\" not drawn in red at {red:?}");
    daemon.stop().await;
}
