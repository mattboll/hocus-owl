//! The import (richer-writing.md, section 2.8) on sent mails written
//! here, every address in `example.com` or `.example`; and the keeping.

use base64::Engine;
use base64::engine::general_purpose::STANDARD;

use super::*;

const LOGO: &[u8] = b"\x89PNG\r\n\x1a\n\0\0\0\rIHDRlogo";

/// A sent mail: `id` its Message-ID, `html` its HTML part, `logo` a
/// `cid:logo1` part beside it.
fn sent(id: &str, html: &str, logo: bool) -> Vec<u8> {
    let mut out = format!(
        "From: Alex <alex@example.com>\r\nTo: =?UTF-8?Q?G=C3=A9rard_Lenoir?= <gerard@client.example>\r\n\
         Subject: Devis\r\nMessage-ID: <{id}>\r\nMIME-Version: 1.0\r\n\
         Content-Type: multipart/related; boundary=\"b\"\r\n\r\n\
         --b\r\nContent-Type: text/html; charset=UTF-8\r\n\r\n{html}\r\n"
    );
    if logo {
        out.push_str(&format!(
            "--b\r\nContent-Type: image/png\r\nContent-ID: <logo1>\r\n\
             Content-Transfer-Encoding: base64\r\n\r\n{}\r\n",
            STANDARD.encode(LOGO)
        ));
    }
    out.push_str("--b--\r\n");
    out.into_bytes()
}

const BLOCK_CID: &str = "<div>Voici.</div><div dir=\"ltr\" class=\"gmail_signature\" \
     data-smartmail=\"gmail_signature\"><img src=\"cid:logo1\" alt=\"Lovelace\"><br>Alex</div>";
const BLOCK_HTTPS: &str = "<div>Voici.</div><div class=\"gmail_signature\">\
     <img src=\"https://ci3.googleusercontent.com/a/logo.png\" alt=\"Lovelace\"><br>Alex D.</div>";
const IN_QUOTE: &str = "<div>Merci</div><div class=\"gmail_quote\"><blockquote>\
     <div class=\"gmail_signature\">Gérard</div></blockquote></div>";

#[test]
fn a_cid_logo_is_taken_with_its_part() {
    let found = find(
        [(sent("CAx1@mail.gmail.com", BLOCK_CID, true), 1_796_000_000)],
        0,
    )
    .unwrap();
    let data = format!("data:image/png;base64,{}", STANDARD.encode(LOGO));
    assert!(found.html.contains(&data), "{}", found.html);
    assert!(found.html.contains("Alex") && !found.html.contains("Voici"));
    assert_eq!(found.to.as_deref(), Some("Gérard Lenoir"));
    assert_eq!((found.date, found.next), (1_796_000_000, 1));
    assert!(found.remote.is_empty());
}

#[test]
fn an_https_logo_is_named_not_fetched() {
    let found = find([(sent("CAx2@mail.gmail.com", BLOCK_HTTPS, false), 1)], 0).unwrap();
    assert_eq!(found.remote.len(), 1);
    assert_eq!(found.remote[0].host, "ci3.googleusercontent.com");
    assert_eq!(found.remote[0].name, "logo.png");
}

#[test]
fn a_block_in_a_quote_ours_or_none_is_not_taken() {
    assert_eq!(
        find([(sent("CAx3@mail.gmail.com", IN_QUOTE, false), 1)], 0),
        None
    );
    // Ours carry the From domain: never taken, though they have the class.
    assert_eq!(
        find([(sent("f00d@example.com", BLOCK_CID, true), 1)], 0),
        None
    );
    assert_eq!(
        find(
            [(sent("CAx4@mail.gmail.com", "<p>Bonjour</p>", false), 1)],
            0
        ),
        None
    );
}

#[test]
fn another_is_the_next_older_different_block() {
    let mails = || {
        [
            (sent("CAx5@mail.gmail.com", BLOCK_CID, true), 3),
            (sent("CAx6@mail.gmail.com", BLOCK_CID, true), 2),
            (sent("CAx7@mail.gmail.com", BLOCK_HTTPS, false), 1),
        ]
    };
    let first = find(mails(), 0).unwrap();
    let other = find(mails(), first.next).unwrap();
    assert_eq!((other.date, other.next), (1, 2));
    assert_eq!(find(mails(), other.next), None);
}

#[test]
fn kept_with_its_logo_then_loaded_as_the_message_carries_it() {
    let home = tempfile::tempdir().unwrap();
    let dir = dir(home.path(), "Alex@Example.com");
    let found = find([(sent("CAx1@mail.gmail.com", BLOCK_CID, true), 1)], 0).unwrap();
    let text = keep(&dir, &found.html, &[]).unwrap();
    assert_eq!(text, "[Lovelace]\nAlex");
    let signature = load(&dir, &text);
    assert_eq!(signature.images.len(), 1);
    let image = &signature.images[0];
    assert_eq!(image.bytes, LOGO);
    let html = signature.html.unwrap();
    assert!(
        html.contains(&format!("src=\"cid:{}\"", image.reference)),
        "{html}"
    );
    assert!(!html.contains("data:"));

    // A remote image is kept from the bytes fetched for it, or left out.
    let https = find([(sent("CAx2@mail.gmail.com", BLOCK_HTTPS, false), 1)], 0).unwrap();
    keep(&dir, &https.html, &[]).unwrap();
    assert!(load(&dir, "").images.is_empty());
    let url = https.remote[0].url.clone();
    keep(&dir, &https.html, &[(url, LOGO.to_vec())]).unwrap();
    assert_eq!(load(&dir, "").images.len(), 1);
    // The previous image file went with the HTML that named it.
    assert_eq!(std::fs::read_dir(&dir).unwrap().count(), 2);
}

#[test]
fn the_limits_are_checked_again_before_keeping() {
    let home = tempfile::tempdir().unwrap();
    let dir = dir(home.path(), "alex@example.com");
    let img = |n: u8| format!("<img src=\"https://cdn.example/{n}.png\">");
    let four: String = (1..=4).map(img).collect();
    let fetched: Vec<_> = (1..=4u8)
        .map(|n| {
            (
                format!("https://cdn.example/{n}.png"),
                [LOGO, &[n]].concat(),
            )
        })
        .collect();
    let cleaned = clean::clean(&four).unwrap().html;
    assert_eq!(
        keep(&dir, &cleaned, &fetched),
        Err(Refused::TooManyImages { count: 4 })
    );
    let heavy = [LOGO, &vec![0u8; MAX_IMAGES_BYTES]].concat();
    let one = clean::clean(&img(1)).unwrap().html;
    assert_eq!(
        keep(&dir, &one, &[(fetched[0].0.clone(), heavy.clone())]),
        Err(Refused::TooHeavy { bytes: heavy.len() })
    );
    assert_eq!(
        keep(
            &dir,
            &one,
            &[(fetched[0].0.clone(), b"<svg onload=x>".to_vec())]
        ),
        Err(Refused::NotAnImage { index: 0 })
    );
    assert!(!dir.exists(), "nothing kept");
}
