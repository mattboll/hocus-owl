//! A reply to HTML (CONT-33, CONT-34): the quote through the reader's
//! sanitizer, in Gmail's markup, nothing in it that takes the reply over
//! or fetches.

use owl_compose::{Heading, Mailbox, Quote};
use owl_words::Lang;

use crate::common::{assert_seven_bit_and_short, build, draft, paris, parse};

const ORIGINAL: &str = "<html><head>\
    <link rel=\"preconnect\" href=\"https://tracker.example\">\
    <link rel=\"stylesheet\" href=\"https://tracker.example/s.css\">\
    <style>body{color:#444;background:pink}</style></head>\
    <body bgcolor=\"pink\" style=\"color:#444\" text=\"#444\">\
    <div style=\"position:absolute;top:0;left:0;z-index:9;color:red\">X</div>\
    <p>Voici le <b>compte rendu</b>.</p>\
    <img src=\"https://tracker.example/p.gif\" alt=\"pixel\" width=\"1\">\
    <img src=\"https://cdn.example/photo.jpg\" alt=\"La photo\">\
    <img src=\"https://cdn.example/other.png\">\
    <a href=\"javascript:alert(1)\">bad</a><a href=\"https://site.example/\">good</a>\
    <script>fetch('https://tracker.example/x')</script>\
    </body></html>";

fn reply(lang: Lang) -> String {
    let mut d = draft();
    d.lang = lang;
    d.text = "Merci !\n".to_owned();
    d.quote = Some(Quote {
        heading: Heading::Reply,
        author: Mailbox::new(Some("Gérard Lenoir"), "gerard@client.example"),
        date: paris(2026, 11, 26, 8, 31),
        text: "X\nVoici le compte rendu.".to_owned(),
        html: Some(ORIGINAL.to_owned()),
        loaded_images: vec!["https://cdn.example/photo.jpg".to_owned()],
    });
    let built = build(&d);
    assert_seven_bit_and_short(&built.bytes);
    parse(&built.bytes).body_html(0).unwrap().into_owned()
}

#[test]
fn cont_33_34_the_quote_takes_nothing_over_and_fetches_nothing() {
    let html = reply(Lang::French);
    let lower = html.to_ascii_lowercase();
    for absent in [
        "<style",
        "position",
        "z-index",
        "top:0",
        "left:0",
        "<link",
        "preconnect",
        "stylesheet",
        "tracker.example",
        "pink",
        "#444",
        "<script",
        "javascript",
        "bgcolor",
        "cdn.example/other.png",
    ] {
        assert!(!lower.contains(absent), "{absent} in {html}");
    }
    // The quote, as Gmail writes it, plus `type="cite"`.
    assert!(
        html.contains(
            "<br><div class=\"gmail_quote\"><div dir=\"ltr\" class=\"gmail_attr\">\
             Le jeu. 26 nov. 2026 à 08:31, Gérard Lenoir &lt;\
             <a href=\"mailto:gerard@client.example\">gerard@client.example</a>&gt; \
             a écrit\u{202f}:<br></div><blockquote class=\"gmail_quote\""
        ),
        "{html}"
    );
    assert!(html.contains("type=\"cite\">"), "{html}");
    assert!(html.ends_with("</blockquote></div>"), "{html}");
    // What was kept: the text, its colour, the image the user loaded, a
    // web link; the others' text.
    assert!(html.contains("style=\"color:red\">X</div>"), "{html}");
    assert!(html.contains("Voici le <b>compte rendu</b>."), "{html}");
    assert!(
        html.contains("<img src=\"https://cdn.example/photo.jpg\" alt=\"La photo\">"),
        "{html}"
    );
    assert!(html.contains("pixel"), "{html}");
    assert!(html.contains("<a href=\"https://site.example/\""), "{html}");
    assert!(
        html.starts_with("<div dir=\"ltr\"><div>Merci !</div></div>"),
        "{html}"
    );
}

#[test]
fn the_attribution_in_english() {
    let html = reply(Lang::English);
    assert!(
        html.contains(
            "On Thu, 26 Nov 2026 at 08:31, Gérard Lenoir &lt;\
             <a href=\"mailto:gerard@client.example\">gerard@client.example</a>&gt; wrote:<br>"
        ),
        "{html}"
    );
}
