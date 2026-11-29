//! A signature with an image (richer-writing.md, sections 2.6 and 2.8).

use chrono::TimeZone;
use mail_parser::MessagePart;
use owl_compose::{Heading, Mailbox, Quote, Signature, SignatureImage};
use owl_sanitize::signature as clean;

use crate::common::{assert_seven_bit_and_short, build, draft, parse};

const LOGO: &[u8] = b"\x89PNG\r\n\x1a\nlogo";

fn with_logo() -> Signature {
    let pasted = "<table><tr><td><img src=\"cid:3f2a.png\" alt=\"Lovelace Ltd\" width=\"80\"></td>\
         <td><b>Ana Lima</b><br><a href=\"https://lovelace.example/rdv\">Prendre rendez-vous</a>\
         </td></tr></table>";
    let html = clean::keep(&clean::clean(pasted).unwrap().html, &|_| None);
    Signature {
        text: clean::plain(&html),
        html: Some(html),
        images: vec![SignatureImage {
            reference: "3f2a.png".to_owned(),
            name: "logo.png".to_owned(),
            mime_type: "image/png".to_owned(),
            bytes: LOGO.to_vec(),
        }],
    }
}

fn kinds(parts: &[MessagePart<'_>]) -> Vec<String> {
    parts
        .iter()
        .map(|p| {
            let ct = p.content_type().unwrap();
            format!("{}/{}", ct.ctype(), ct.subtype().unwrap_or(""))
        })
        .collect()
}

#[test]
fn a_logo_goes_in_related_under_a_new_content_id() {
    let mut d = draft();
    d.text = "Bonjour Gérard,\n\nVoici le devis.".to_owned();
    d.signature = Some(with_logo());
    d.quote = Some(Quote {
        heading: Heading::Reply,
        author: Mailbox::new(None, "gerard@client.example"),
        date: chrono::FixedOffset::east_opt(0)
            .unwrap()
            .with_ymd_and_hms(2026, 11, 26, 7, 31, 0)
            .unwrap(),
        text: "Le devis ?".to_owned(),
        html: None,
        loaded_images: vec![],
    });
    let first = build(&d);
    assert_seven_bit_and_short(&first.bytes);
    let parsed = parse(&first.bytes);
    let parts: Vec<MessagePart<'_>> = parsed.parts().collect();
    assert_eq!(
        kinds(&parts),
        [
            "multipart/alternative",
            "text/plain",
            "multipart/related",
            "text/html",
            "image/png",
        ]
    );
    let logo = &parts[4];
    let cid = logo.content_id().unwrap().to_owned();
    assert!(cid.ends_with("@work.example"), "{cid}");
    assert_ne!(cid, "3f2a.png");
    let disposition = logo.content_disposition().unwrap();
    assert_eq!(disposition.ctype(), "inline");
    assert_eq!(disposition.attribute("filename"), Some("logo.png"));
    assert_eq!(&logo.decoded()[..], LOGO);

    let html = parsed.body_html(0).unwrap();
    assert_eq!(html.matches(&format!("cid:{cid}")).count(), 1, "{html}");
    assert!(!html.contains("3f2a.png"));
    let block = html.find("class=\"gmail_signature\"").unwrap();
    let quote = html.find("class=\"gmail_quote\"").unwrap();
    assert!(block < quote, "the signature above the quote");

    let plain = parsed.body_text(0).unwrap().replace("\r\n", "\n");
    assert!(
        plain.contains(
            "Voici le devis.\n\n-- \n[Lovelace Ltd] Ana Lima\n\
             Prendre rendez-vous <https://lovelace.example/rdv>\n"
        ),
        "{plain}"
    );
    assert!(plain.find("-- \n").unwrap() < plain.find("> Le devis ?").unwrap());

    // Another message, another Content-ID.
    let second = build(&d);
    let reparsed = parse(&second.bytes);
    let again: Vec<MessagePart<'_>> = reparsed.parts().collect();
    assert_ne!(again[4].content_id().unwrap(), cid);
}

#[test]
fn a_plain_signature_is_a_block_too() {
    let mut d = draft();
    d.text = "Bonjour,".to_owned();
    d.signature = Some(Signature::plain("Ana\nhttps://lovelace.example"));
    let built = build(&d);
    let parsed = parse(&built.bytes);
    assert_eq!(
        kinds(&parsed.parts().collect::<Vec<_>>()),
        ["multipart/alternative", "text/plain", "text/html"]
    );
    assert_eq!(
        parsed.body_text(0).unwrap().replace("\r\n", "\n"),
        "Bonjour,\n\n-- \nAna\nhttps://lovelace.example\n"
    );
    let html = parsed.body_html(0).unwrap();
    assert!(
        html.contains(
            "data-smartmail=\"gmail_signature\"><div>Ana</div><div><a href=\"https://lovelace.example\">"
        ),
        "{html}"
    );
}
