//! A forward (CONT-35): inline, its header block in the account's
//! language, every part that is not the body carried once; a signed mail
//! whole (writing.md, section 3).

use mail_parser::PartKind;
use owl_compose::{Draft, Heading, Mailbox, Original, forward};
use owl_words::Lang;

use crate::common::{ana, build, fixture, parse, text};

fn forwarded(raw: &[u8], lang: Lang) -> Draft {
    let original = Original {
        raw,
        internal_date: 0,
    };
    forward(&original, ana(), lang).unwrap()
}

#[test]
fn cont_35_every_part_once_cid_images_in_related() {
    let raw = fixture("forward.eml");
    let mut d = forwarded(&raw, Lang::French);
    assert_eq!(d.subject, "Fwd: Le devis");
    assert!(d.to.is_empty() && d.cc.is_empty());
    assert_eq!(d.in_reply_to, None);

    // The draft: the logo inline, the photo and the PDF attached.
    assert_eq!(d.inline.len(), 1);
    assert_eq!(d.inline[0].content_id, "logo@client.example");
    assert_eq!(d.inline[0].name.as_deref(), Some("logo.png"));
    assert!(d.inline[0].bytes.starts_with(b"\x89PNG"));
    let attached: Vec<(&str, &str)> = d
        .attachments
        .iter()
        .map(|a| (a.name.as_str(), a.mime_type.as_str()))
        .collect();
    assert_eq!(
        attached,
        [("", "image/png"), ("devis.pdf", "application/pdf")]
    );
    assert!(d.attachments[1].bytes.starts_with(b"%PDF-1.4"));

    // The message sent: three binary parts, the logo in related with its
    // Content-ID, the quote's image pointing at it.
    d.to = vec![Mailbox::new(None, "paul@client.example")];
    let built = build(&d);
    let message = parse(&built.bytes);
    let binary: Vec<_> = message
        .parts()
        .filter(|p| matches!(p.kind(), PartKind::Binary | PartKind::InlineBinary))
        .collect();
    assert_eq!(binary.len(), 3, "{}", text(&built.bytes));
    let logo = binary
        .iter()
        .find(|p| p.content_id() == Some("logo@client.example"))
        .unwrap();
    assert!(
        logo.parent()
            .unwrap()
            .is_content_type("multipart", "related")
    );
    assert_eq!(logo.decoded(), d.inline[0].bytes);
    for part in binary.iter().filter(|p| p.content_id().is_none()) {
        let disposition = part.content_disposition().unwrap();
        assert_eq!(disposition.ctype(), "attachment");
    }
    let html = message.root().body_html(0).unwrap();
    assert!(html.contains("cid:logo@client.example"), "{html}");
}

#[test]
fn a_forwards_header_block_in_both_languages() {
    let raw = fixture("forward.eml");
    for (lang, lines) in [
        (
            Lang::French,
            [
                "---------- Message transféré ---------",
                "De\u{202f}: Gérard Lenoir <gerard@client.example>",
                "Date\u{202f}: jeu. 26 nov. 2026 à 07:31",
                "Objet\u{202f}: TR: Le devis",
                "À\u{202f}: Ana Lima <ana@work.example>, paul@client.example",
            ],
        ),
        (
            Lang::English,
            [
                "---------- Forwarded message ---------",
                "From: Gérard Lenoir <gerard@client.example>",
                "Date: Thu, 26 Nov 2026 at 07:31",
                "Subject: TR: Le devis",
                "To: Ana Lima <ana@work.example>, paul@client.example",
            ],
        ),
    ] {
        let mut d = forwarded(&raw, lang);
        let quote = d.quote.as_ref().unwrap();
        assert!(matches!(quote.heading, Heading::Forward { .. }));
        d.to = vec![Mailbox::new(None, "paul@client.example")];
        d.text = "Pour info.\n".to_owned();
        let built = build(&d);
        let message = parse(&built.bytes);
        let plain = message.root().body_text(0).unwrap().replace("\r\n", "\n");
        let expected = format!("Pour info.\n\n{}\n\nBonjour,", lines.join("\n"));
        assert!(plain.starts_with(&expected), "{plain}");
        // The original as it was: no `> `.
        assert!(!plain.contains("> "), "{plain}");
        let html = message.root().body_html(0).unwrap();
        assert!(html.contains("class=\"gmail_quote\""), "{html}");
        assert!(!html.contains("<blockquote"), "{html}");
        assert!(
            html.contains("<a href=\"mailto:gerard@client.example\">"),
            "{html}"
        );
    }
}

#[test]
fn a_signed_mail_is_forwarded_whole() {
    let raw = fixture("signed.eml");
    let mut d = forwarded(&raw, Lang::French);
    assert_eq!(d.subject, "Fwd: Contrat");
    assert_eq!(d.quote, None);
    assert!(d.inline.is_empty());
    assert_eq!(d.attachments.len(), 1);
    assert_eq!(d.attachments[0].name, "Contrat.eml");
    assert_eq!(d.attachments[0].mime_type, "message/rfc822");
    assert_eq!(d.attachments[0].bytes, raw);

    d.to = vec![Mailbox::new(None, "paul@client.example")];
    let built = build(&d);
    let message = parse(&built.bytes);
    let nested = message
        .parts()
        .find_map(|p| match p.kind() {
            PartKind::Message(m) => Some(m),
            _ => None,
        })
        .unwrap();
    assert_eq!(nested.subject(), Some("Contrat"));
}
