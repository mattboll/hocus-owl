//! Charsets (CONT-41 to CONT-43): labels that lie, no label at all, a
//! `<meta charset>` against the MIME label. Encoded words (CONT-44) are
//! `jsmime.rs`'s.

use crate::common::{fixture, read};

fn part(content_type: &str, body: &[u8]) -> Vec<u8> {
    let mut raw = format!("Subject: test\r\n{content_type}\r\n\r\n").into_bytes();
    raw.extend_from_slice(body);
    raw.extend_from_slice(b"\r\n");
    raw
}

#[test]
fn labels_that_lie() {
    // iso-8859-1 is windows-1252: 0x93 is a curly quote.
    let m = read(&part(
        "Content-Type: text/plain; charset=iso-8859-1",
        b"\x93Bonjour\x94",
    ));
    assert_eq!(m.visible_text, "\u{201c}Bonjour\u{201d}");
    // us-ascii holding UTF-8.
    let m = read(&part(
        "Content-Type: text/plain; charset=us-ascii",
        "Réunion".as_bytes(),
    ));
    assert_eq!(m.visible_text, "Réunion");
    // A label nobody knows: readable all the same, the guess kept.
    let m = read(&part(
        "Content-Type: text/plain; charset=bad-charset",
        b"R\xe9union de la soci\xe9t\xe9 \xe0 l'h\xf4tel, apr\xe8s le d\xe9jeuner.",
    ));
    assert_eq!(
        m.visible_text,
        "Réunion de la société à l'hôtel, après le déjeuner."
    );
    assert_eq!(m.charset_guess.as_deref(), Some("windows-1252"));
    // UTF-7, in a subject.
    let m = read(b"Subject: =?UTF-7?Q?Caf+AOk-?=\r\n\r\nx\r\n");
    assert_eq!(m.subject, "Café");
}

#[test]
fn no_label_at_all() {
    let latin1 =
        b"Le caf\xe9 est tr\xe8s chaud, \xe0 bient\xf4t. O\xf9 \xeates-vous ? D\xe9j\xe0 l\xe0.";
    let mut raw = b"Subject: sans etiquette\r\n\r\n".to_vec();
    raw.extend_from_slice(latin1);
    let m = read(&raw);
    assert!(!m.visible_text.contains('\u{fffd}'), "{:?}", m.visible_text);
    assert!(
        m.visible_text.contains("Où êtes-vous"),
        "{:?}",
        m.visible_text
    );
    assert_eq!(m.charset_guess.as_deref(), Some("windows-1252"));
    // An 8-bit subject: UTF-8 when it is.
    let m = read("Subject: Réunion à l'hôtel\r\n\r\nx\r\n".as_bytes());
    assert_eq!(m.subject, "Réunion à l'hôtel");
    let m = read(b"Subject: R\xe9union\r\n\r\nx\r\n");
    assert_eq!(m.subject, "Réunion");
}

#[test]
fn the_mime_label_beats_the_meta() {
    let m = read(&part(
        "Content-Type: text/html; charset=utf-8",
        "<html><head><meta charset=\"iso-8859-1\"></head><body>café</body></html>".as_bytes(),
    ));
    assert_eq!(m.visible_text, "café");
    let m = read(&fixture("mail-parser/issues/109-http-equiv.eml"));
    assert_eq!(m.visible_text, "—");
    // No label: the meta is used.
    let m = read(&part(
        "Content-Type: text/html",
        b"<html><head><meta charset=\"iso-8859-15\"></head><body>Prix : 10 \xa4</body></html>",
    ));
    assert_eq!(m.visible_text, "Prix : 10 €");
}
