//! Rich text (richer-writing.md 4.4, 4.5, 4.8): each format to HTML and to
//! plain text, our HTML read back the same, a phone's HTML and pasted
//! pages mapped to the list. The HTML here is written by us.

use owl_compose::rich::{self, Colour, Formats, Kind, Marks, Pos};

use crate::common::{build, draft, parse};

fn at(line: usize, col: usize) -> Pos {
    Pos { line, col }
}

/// A text with every format: bold, italic, underline, a colour, a link,
/// two levels of bullets, a numbered list, a quote.
fn every_format() -> (String, Formats) {
    let mut lines: Vec<String> = [
        "Bonjour Gérard, voici le point 🎉",
        "Lis la page avant jeudi.",
        "premier",
        "détail",
        "second",
        "un",
        "deux",
        "Il disait : à voir",
        "",
        "Merci  d'avance",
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
        link: Some("https://example.com/page?a=1&b=2".to_owned()),
        ..m
    });
    f.apply(at(5, 3), at(5, 5), &ends, |m| Marks {
        colour: Some(Colour::Green),
        bold: true,
        ..m
    });
    (lines.join("\n"), f)
}

#[test]
fn each_format_goes_to_html_and_to_plain_text() {
    let (text, f) = every_format();
    let html = rich::html(&text, &f);
    for piece in [
        "<div><b>Bonjour</b> <i>Gérard</i>, voici le <span style=\"color:#e0382c\"><u>point</u></span> 🎉</div>",
        "<a href=\"https://example.com/page?a=1&amp;b=2\">page</a>",
        "<ul><li>premier</li><ul><li>détail</li></ul><li>second</li></ul>",
        "<ol><li><span style=\"color:#1e8e3e\"><b>un</b></span></li><li>deux</li></ol>",
        "<blockquote style=\"margin:0 0 0 .8ex;border-left:1px solid #ccc;padding-left:1ex\"><div>Il disait : à voir</div></blockquote>",
        "<div><br></div><div>Merci &nbsp;d'avance</div>",
    ] {
        assert!(html.contains(piece), "{piece}\nnot in\n{html}");
    }
    assert!(!html.contains("class="));
    assert!(!html.contains("font"));
    let plain = rich::plain(&text, &f);
    assert_eq!(
        plain,
        "Bonjour Gérard, voici le point 🎉\n\
         Lis la page <https://example.com/page?a=1&b=2> avant jeudi.\n\
         - premier\n    - détail\n- second\n1. un\n2. deux\n\
         > Il disait : à voir\n\nMerci  d'avance"
    );
}

#[test]
fn our_html_reads_back_to_the_same_text_and_formats() {
    let (text, f) = every_format();
    let html = format!("<div dir=\"ltr\">{}</div>", rich::html(&text, &f));
    let back = rich::read(&html);
    assert_eq!(back.text, text);
    assert_eq!(back.formats, f);
    assert!(!back.dropped.any(), "{:?}", back.dropped);
}

#[test]
fn the_message_sent_carries_both_parts() {
    let (text, f) = every_format();
    let mut d = draft();
    d.text = text;
    d.formats = Some(f);
    d.signature = None;
    let built = build(&d);
    let parsed = parse(&built.bytes);
    let plain = parsed.body_text(0).unwrap().replace("\r\n", "\n");
    for word in [
        "- premier",
        "1. un",
        "> Il disait",
        "<https://example.com/page?a=1&b=2>",
    ] {
        assert!(plain.contains(word), "{word} not in {plain}");
    }
    assert!(!plain.contains("e0382c"));
    let html = parsed.body_html(0).unwrap();
    assert!(html.contains("<b>Bonjour</b>"), "{html}");
}

/// Shaped like Gmail's app's HTML: its `div dir="ltr"`, `<font color>`,
/// `<u>`, a highlight, its signature block after the text.
const PHONE: &str = "<div dir=\"ltr\"><div>Salut <font color=\"#ff0000\">rouge</font> et <u>souligné</u>, \
    <span style=\"background-color:rgb(255,255,0)\">surligné</span>.</div>\
    <div><font color=\"#888888\">gris</font> <font color=\"#000000\">noir</font></div>\
    <ul><li>un</li><li>deux</li></ul>\
    <div><br clear=\"all\"></div><div dir=\"ltr\" class=\"gmail_signature\">Ana</div></div>";

#[test]
fn a_phones_html_keeps_the_underline_moves_the_colour_and_says_the_highlight() {
    let back = rich::read(PHONE);
    assert_eq!(
        back.text,
        "Salut rouge et souligné, surligné.\ngris noir\n• un\n• deux"
    );
    let line = &back.formats.lines[0];
    let colour = line.runs.iter().find(|r| r.marks.colour.is_some()).unwrap();
    assert_eq!(colour.range, 6..11);
    assert_eq!(colour.marks.colour, Some(Colour::Red));
    let underline = line.runs.iter().find(|r| r.marks.underline).unwrap();
    assert_eq!(&back.text[underline.range.clone()], "souligné");
    // A grey and a black: "Automatique".
    assert!(back.formats.lines[1].runs.is_empty());
    assert_eq!(back.formats.lines[2].kind, Kind::Bullet(0));
    assert!(back.dropped.highlight);
    assert!(back.dropped.colours);
    assert!(!back.dropped.image);
    // Kept with the draft until his first change: the store's formats say
    // it, and read back to the same lines.
    let json = back.formats.to_json_dropped(back.dropped);
    assert_eq!(Formats::dropped_of_json(&json), back.dropped);
    assert_eq!(Formats::from_json(&json, &back.text), back.formats);
    assert!(!Formats::dropped_of_json(&back.formats.to_json()).any());
}

#[test]
fn a_styled_page_and_a_word_processors_markup_are_mapped_to_the_list() {
    let page = "<html><head><style>p{color:red}</style><script>x()</script></head><body>\
        <h1 style=\"font-family:Georgia\">Titre</h1>\
        <p>Un <strong>fort</strong>, un <em>penché</em>, <span style=\"font-weight:700\">gras</span> \
        et <span style=\"text-decoration:underline\">dessous</span>.</p>\
        <p><a href=\"https://example.com/a\" style=\"text-decoration:underline\">lien</a> \
        <a href=\"javascript:alert(1)\">non</a></p>\
        <ol><li>a</li><li>b<ol><li>b1</li></ol></li></ol>\
        <blockquote>cité</blockquote><img src=\"https://example.com/i.png\" alt=\"\"></body></html>";
    let back = rich::read(page);
    assert_eq!(
        back.text,
        "Titre\nUn fort, un penché, gras et dessous.\nlien non\n1. a\n2. b\n    1. b1\n> cité"
    );
    let marks = |line: usize, word: &str| {
        let text = back.text.split('\n').nth(line).unwrap();
        let start = text.find(word).unwrap();
        back.formats.marks_at(at(line, start + 1))
    };
    assert!(marks(1, "fort").bold);
    assert!(marks(1, "penché").italic);
    assert!(marks(1, "gras").bold);
    assert!(marks(1, "dessous").underline);
    let link = marks(2, "lien");
    assert_eq!(link.link.as_deref(), Some("https://example.com/a"));
    assert!(!link.underline, "a link's own underline is not a mark");
    assert!(marks(2, "non").is_plain());
    assert_eq!(back.formats.lines[5].kind, Kind::Numbered(1));
    assert!(back.dropped.font && back.dropped.size && back.dropped.image);

    // A word processor's: classes, MSO styles, `font-weight:bold` on spans.
    let word = "<p class=\"MsoNormal\"><span style=\"font-family:Calibri;mso-bidi-font-weight:normal\">\
        Prix&nbsp;: <b><span style=\"color:#C00000\">12&nbsp;€</span></b></span></p>\
        <p class=\"MsoNormal\"><i>fin</i></p>";
    let back = rich::read(word);
    assert_eq!(back.text, "Prix : 12 €\nfin");
    let m = back.formats.marks_at(at(0, 8));
    assert!(m.bold);
    assert_eq!(m.colour, Some(Colour::Red));
    assert!(back.formats.marks_at(at(1, 1)).italic);
}
