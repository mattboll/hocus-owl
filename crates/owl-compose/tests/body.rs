//! The bodies (CONT-40) and the MIME structure (section 5).

use chrono::TimeZone;
use mail_parser::MessagePart;
use owl_compose::{Attachment, Heading, Inline, Mailbox, Quote};

use crate::common::{assert_seven_bit_and_short, build, draft, paris, parse, text};

#[test]
fn cont_40_a_long_paragraph_goes_whole_and_the_quote_is_marked() {
    let paragraph: String = "Une phrase assez longue, avec des accents à décoder. "
        .repeat(40)
        .chars()
        .take(2000)
        .collect();
    let mut d = draft();
    d.text = format!("{paragraph}\n\nFrom now on, see below.\n");
    d.quote = Some(Quote {
        heading: Heading::Reply,
        author: Mailbox::new(Some("Gérard Lenoir"), "gerard@client.example"),
        date: paris(2026, 11, 26, 8, 31),
        text: "Bonjour,\n\n> Ce que tu disais\n>> et avant\nFin".to_owned(),
        html: None,
        loaded_images: vec![],
    });
    let built = build(&d);
    assert_seven_bit_and_short(&built.bytes);
    let raw = text(&built.bytes);
    // Soft breaks, not hard ones.
    assert!(raw.contains("=\r\n"), "no soft break");
    assert!(raw.contains("\r\n=46rom now on"), "From not protected");

    let parsed = parse(&built.bytes);
    let plain = parsed.body_text(0).unwrap().replace("\r\n", "\n");
    let mut lines = plain.split('\n');
    assert_eq!(lines.next(), Some(paragraph.as_str()));
    assert_eq!(
        plain,
        format!(
            "{paragraph}\n\nFrom now on, see below.\n\n\
             Le jeu. 26 nov. 2026 à 08:31, Gérard Lenoir <gerard@client.example> a écrit\u{202f}:\n\n\
             > Bonjour,\n>\n> > Ce que tu disais\n> >> et avant\n> Fin\n"
        )
    );
}

#[test]
fn the_text_goes_as_typed_with_its_html_twin() {
    let mut d = draft();
    d.text = "Bonjour,\n\n  voir https://x.example/a?b=1&c=2.\n-- \nAna <ana>\n".to_owned();
    let built = build(&d);
    let parsed = parse(&built.bytes);
    assert_eq!(parsed.body_text(0).unwrap().replace("\r\n", "\n"), d.text);
    let html = parsed.body_html(0).unwrap();
    assert_eq!(
        html,
        "<div dir=\"ltr\"><div>Bonjour,</div><div><br></div>\
         <div>&nbsp;&nbsp;voir <a href=\"https://x.example/a?b=1&amp;c=2\">\
         https://x.example/a?b=1&amp;c=2</a>.</div><div>-- </div>\
         <div>Ana &lt;ana&gt;</div></div>"
    );
    let root = parsed.root_part();
    assert_eq!(
        root.content_type().map(|c| (c.ctype(), c.subtype())),
        Some(("multipart", Some("alternative")))
    );
    for part in parsed.parts().skip(1) {
        let ct = part.content_type().unwrap();
        assert_eq!(ct.attribute("charset"), Some("utf-8"));
        assert_eq!(part.content_transfer_encoding(), Some("quoted-printable"));
    }
}

#[test]
fn mixed_around_the_text_related_around_its_html() {
    let mut d = draft();
    d.attachments = vec![
        Attachment {
            name: "devis-v3.pdf".to_owned(),
            mime_type: "application/pdf".to_owned(),
            bytes: b"%PDF-1.7 devis".to_vec(),
        },
        Attachment {
            name: "notes.txt".to_owned(),
            mime_type: "text/plain".to_owned(),
            bytes: "été\n".as_bytes().to_vec(),
        },
    ];
    d.inline = vec![Inline {
        content_id: "logo@client.example".to_owned(),
        name: Some("logo.png".to_owned()),
        mime_type: "image/png".to_owned(),
        bytes: b"\x89PNG\r\n\x1a\n....".to_vec(),
    }];
    d.quote = Some(Quote {
        heading: Heading::Reply,
        author: Mailbox::new(None, "gerard@client.example"),
        date: chrono::FixedOffset::east_opt(0)
            .unwrap()
            .with_ymd_and_hms(2026, 11, 26, 7, 31, 0)
            .unwrap(),
        text: "Logo".to_owned(),
        html: Some("<p><img src=\"cid:logo@client.example\" alt=\"Logo\"></p>".to_owned()),
        loaded_images: vec![],
    });
    let built = build(&d);
    assert_seven_bit_and_short(&built.bytes);
    let parsed = parse(&built.bytes);
    let parts: Vec<MessagePart<'_>> = parsed.parts().collect();
    let kinds: Vec<String> = parts
        .iter()
        .map(|p| {
            let ct = p.content_type().unwrap();
            format!("{}/{}", ct.ctype(), ct.subtype().unwrap_or(""))
        })
        .collect();
    assert_eq!(
        kinds,
        [
            "multipart/mixed",
            "multipart/alternative",
            "text/plain",
            "multipart/related",
            "text/html",
            "image/png",
            "application/pdf",
            "text/plain",
        ]
    );
    let logo = &parts[5];
    assert_eq!(logo.content_id(), Some("logo@client.example"));
    assert_eq!(
        logo.content_disposition().map(|c| c.ctype()),
        Some("inline")
    );
    assert_eq!(&logo.decoded()[..], b"\x89PNG\r\n\x1a\n....");
    // The text file is a file, its bytes as they were: base64.
    let notes = &parts[7];
    assert_eq!(notes.content_transfer_encoding(), Some("base64"));
    assert_eq!(&notes.decoded()[..], "été\n".as_bytes());
    // The quote keeps the image the message carries.
    let html = parsed.body_html(0).unwrap();
    assert!(html.contains("src=\"cid:logo@client.example\""), "{html}");
}
