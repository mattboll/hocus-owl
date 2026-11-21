//! A message's structure (CONT-20, CONT-21, CONT-25, CONT-26): damaged
//! parts kept and flagged, RFC 8621's lists and what we add to them,
//! nested messages, bombs.

use std::time::Instant;

use serde_json::Value;

use crate::common::{crlf, fixture, read};

/// CONT-20: a delimiter in the middle of a line ends nothing; damage is
/// flagged; an empty body never hides a part with bytes.
#[test]
fn a_damaged_structure_loses_no_text() {
    let m = read(&fixture("mail-parser/issues/156.eml"));
    assert!(m.visible_text.contains("SECRET"), "{:?}", m.visible_text);
    let m = read(&fixture("mail-parser/issues/156-fallback.eml"));
    assert!(
        m.damage.contains(&"fallback_delimiter".to_owned()),
        "{:?}",
        m.damage
    );

    let m = read(&fixture(
        "mail-parser/regressions/unterminated-alternative.eml",
    ));
    assert_eq!(m.visible_text, "html");
    assert!(
        m.damage.contains(&"unterminated".to_owned()),
        "{:?}",
        m.damage
    );

    // A mixed message with no end: flagged, its text kept.
    let m = read(&crlf(
        "Content-Type: multipart/mixed; boundary=b\n\n--b\nContent-Type: text/plain\n\n\
         Premier\n--b\nContent-Type: text/plain\n\nSecond, sans fin",
    ));
    assert!(m.visible_text.contains("Premier") && m.visible_text.contains("Second, sans fin"));
    assert!(
        m.damage.contains(&"unterminated".to_owned()),
        "{:?}",
        m.damage
    );
    for name in [
        "missing-close-delimiter",
        "close-delimiter-mid-line",
        "unterminated-alternative",
    ] {
        let m = read(&fixture(&format!("mail-parser/regressions/{name}.eml")));
        assert!(!m.damage.is_empty(), "{name}: no damage flagged");
    }
}

/// CONT-21: Apple's split body, in order, its inline files in the list.
#[test]
fn apples_split_body_and_its_files() {
    let m = read(&crlf(
        "Subject: Photos\nContent-Type: multipart/mixed; boundary=a\n\n\
         --a\nContent-Type: text/plain; charset=utf-8\n\nBonjour,\n\
         --a\nContent-Type: image/jpeg; name=image.jpg\nContent-Disposition: inline; filename=image.jpg\n\
         Content-Transfer-Encoding: base64\n\n/9j/4AAQ\n\
         --a\nContent-Type: text/plain; charset=utf-8\n\nvoici le document.\n\
         --a\nContent-Type: application/pdf; name=doc.pdf\nContent-Disposition: inline; filename=doc.pdf\n\
         Content-Transfer-Encoding: base64\n\nJVBERi0x\n\
         --a\nContent-Type: text/plain; charset=utf-8\n\nMerci\n--a--\n",
    ));
    assert_eq!(m.visible_text, "Bonjour,\n\nvoici le document.\n\nMerci");
    let names: Vec<_> = m.attachments.iter().map(|a| a.name.as_deref()).collect();
    assert_eq!(names, [Some("image.jpg"), Some("doc.pdf")]);
    assert_eq!(m.attachments[0].part, "2");
    assert_eq!(m.attachments[0].mime_type, "image/jpeg");
    assert_eq!(m.attachments[1].part, "4");
}

/// An attachment's bytes, decoded, by the section its card gives: for its
/// text to be read; a nested message is its raw bytes; an unknown section
/// is none.
#[test]
fn an_attachments_bytes_by_its_section() {
    let raw = crlf(
        "Subject: Pièces\nContent-Type: multipart/mixed; boundary=a\n\n\
         --a\nContent-Type: text/plain; charset=utf-8\n\nBonjour\n\
         --a\nContent-Type: multipart/mixed; boundary=b\n\n\
         --b\nContent-Type: application/pdf; name=doc.pdf\nContent-Transfer-Encoding: base64\n\nJVBERi0x\n\
         --b\nContent-Type: message/rfc822\n\nSubject: Dedans\n\nTexte dedans\n\
         --b--\n--a--\n",
    );
    let m = read(&raw);
    let parts: Vec<&str> = m.attachments.iter().map(|a| a.part.as_str()).collect();
    assert_eq!(parts, ["2.1", "2.2"]);
    assert_eq!(owl_mime::attachment_bytes(&raw, "2.1").unwrap(), b"%PDF-1");
    let eml = owl_mime::attachment_bytes(&raw, "2.2").unwrap();
    assert!(eml.starts_with(b"Subject: Dedans"), "{eml:?}");
    assert_eq!(owl_mime::attachment_bytes(&raw, "3"), None);
    assert_eq!(owl_mime::attachment_bytes(b"not a message", "1.2"), None);
}

/// CONT-21: `multipart/related` with the image first and `start` naming
/// the HTML: the HTML is the body.
#[test]
fn related_with_its_start_shows_the_html() {
    let m = read(&crlf(
        "Subject: Logo\nContent-Type: multipart/related; boundary=r; start=\"<html@x.example>\"\n\n\
         --r\nContent-Type: image/png\nContent-ID: <logo@x.example>\n\
         Content-Transfer-Encoding: base64\n\niVBORw0KGgo=\n\
         --r\nContent-Type: text/html; charset=utf-8\nContent-ID: <html@x.example>\n\n\
         <p>Le rapport est prêt.</p><img src=\"cid:logo@x.example\">\n--r--\n",
    ));
    assert!(
        m.visible_text.contains("Le rapport est prêt."),
        "{:?}",
        m.visible_text
    );
    let m = read(&fixture("mail-parser/issues/107-image-first.eml"));
    assert!(
        m.visible_text.contains("Die Hasen und die Frösche"),
        "{:?}",
        m.visible_text
    );
    let names: Vec<_> = m
        .attachments
        .iter()
        .filter_map(|a| a.name.as_deref())
        .collect();
    assert!(
        names.contains(&"greenball.png") && names.contains(&"blueball.png"),
        "{names:?}"
    );
}

/// A JSON part's IMAP section, from the parents and children mail-parser
/// wrote in its expected parse.
fn json_section(parts: &[Value], id: u64) -> String {
    let mut path = Vec::new();
    let mut at = id;
    while let Some(parent) = parts[at as usize]["parent"].as_u64() {
        let children = parts[parent as usize]["children"].as_array().unwrap();
        let n = children
            .iter()
            .position(|c| c.as_u64() == Some(at))
            .unwrap()
            + 1;
        path.push(n.to_string());
        at = parent;
    }
    if path.is_empty() {
        return "1".to_owned();
    }
    path.reverse();
    path.join(".")
}

/// CONT-21: mail-parser's RFC 8621 fixtures through our list: every
/// attachment of theirs is ours, at its IMAP section; ours adds only body
/// parts that are files.
#[test]
fn mail_parsers_rfc_8621_fixtures_through_our_list() {
    let dir = concat!(
        env!("CARGO_MANIFEST_DIR"),
        "/tests/fixtures/mail-parser/regressions"
    );
    let mut checked = 0;
    for entry in std::fs::read_dir(dir).unwrap() {
        let path = entry.unwrap().path();
        if path.extension().is_none_or(|e| e != "json") {
            continue;
        }
        let expected: Value =
            serde_json::from_str(&std::fs::read_to_string(&path).unwrap()).unwrap();
        let raw = std::fs::read(path.with_extension("eml")).unwrap();
        let m = read(&raw);
        let parts = expected["parts"].as_array().unwrap();
        let theirs: Vec<String> = expected["messages"][0]["attachments"]
            .as_array()
            .unwrap()
            .iter()
            .map(|id| json_section(parts, id.as_u64().unwrap()))
            .collect();
        let ours: Vec<&str> = m.attachments.iter().map(|a| a.part.as_str()).collect();
        for section in &theirs {
            assert!(
                ours.contains(&section.as_str()),
                "{}: {section} missing from {ours:?}",
                path.display()
            );
        }
        for a in &m.attachments {
            if theirs.contains(&a.part) {
                continue;
            }
            let part = parts
                .iter()
                .find(|p| {
                    p["message"] == 0 && json_section(parts, p["id"].as_u64().unwrap()) == a.part
                })
                .unwrap();
            assert_eq!(
                part["role"],
                "media_body",
                "{}: {a:?} added",
                path.display()
            );
            assert!(a.name.is_some(), "{}: {a:?}", path.display());
        }
        checked += 1;
    }
    assert!(checked >= 25, "only {checked} fixtures");
}

/// CONT-22's own cases, beside jsmime's table.
#[test]
fn names_in_their_encodings() {
    let p = |raw: &str, name: &str| owl_mime::parameter(raw.as_bytes(), name);
    assert_eq!(
        p(
            "attachment; filename=\"=?utf-8?B?w6l0w6kucGRm?=\"",
            "filename"
        )
        .as_deref(),
        Some("été.pdf")
    );
    assert_eq!(
        p(
            "application/octet-stream; name*1=b; name*0*=utf-8''%C3%A9",
            "name"
        )
        .as_deref(),
        Some("éb")
    );
    assert_eq!(
        p(
            "attachment; filename*=UTF-8''A%e4B; filename=ok.txt",
            "filename"
        )
        .as_deref(),
        Some("ok.txt")
    );
    // Raw 8-bit, not UTF-8: windows-1252.
    assert_eq!(
        owl_mime::parameter(b"attachment; filename=\"r\xe9sum\xe9.pdf\"", "filename").as_deref(),
        Some("résumé.pdf")
    );
    // In a message: Content-Disposition's, else Content-Type's.
    let m = read(&crlf(
        "Content-Type: multipart/mixed; boundary=a\n\n--a\nContent-Type: text/plain\n\nVoir\n\
         --a\nContent-Type: application/pdf; name=\"=?utf-8?Q?r=C3=A9sum=C3=A9.pdf?=\"\n\
         Content-Transfer-Encoding: base64\n\nJVBERi0x\n--a--\n",
    ));
    assert_eq!(m.attachments[0].name.as_deref(), Some("résumé.pdf"));
}

/// CONT-25: a forward is one `<Subject>.eml`; its own files stay in it;
/// its words are the outer message's.
#[test]
fn a_forward_is_one_eml() {
    let m = read(&crlf(
        "Subject: Fwd: Devis\nContent-Type: multipart/mixed; boundary=o\n\n\
         --o\nContent-Type: text/plain; charset=utf-8\n\nVoir ci-dessous.\n\
         --o\nContent-Type: message/rfc822\n\n\
         From: <fournisseur@example.net>\nSubject: Devis toiture\n\
         Content-Type: multipart/mixed; boundary=i\n\n\
         --i\nContent-Type: text/plain; charset=utf-8\n\nLe devis signé, avec ses annexes.\n\
         --i\nContent-Type: application/pdf; name=inner.pdf\nContent-Transfer-Encoding: base64\n\nJVBERi0x\n\
         --i--\n--o--\n",
    ));
    assert_eq!(m.attachments.len(), 1, "{:?}", m.attachments);
    let eml = &m.attachments[0];
    assert_eq!(eml.name.as_deref(), Some("Devis toiture.eml"));
    assert_eq!(
        (eml.part.as_str(), eml.mime_type.as_str()),
        ("2", "message/rfc822")
    );
    assert!(m.visible_text.contains("Voir ci-dessous."));
    assert!(
        m.visible_text.contains("Le devis signé"),
        "{:?}",
        m.visible_text
    );
}

/// CONT-26: a thousand nested multiparts, or messages, end quickly and
/// whole; fifty levels still show their text.
#[test]
fn nesting_bombs_end_in_bounded_time() {
    let multiparts = {
        let mut s = String::from("Subject: bomb\n");
        for i in 0..1000 {
            s.push_str(&format!(
                "Content-Type: multipart/mixed; boundary=b{i}\n\n--b{i}\n"
            ));
        }
        s.push_str("Content-Type: text/plain\n\nfond\n");
        crlf(&s)
    };
    let messages = {
        let mut s = String::new();
        for _ in 0..1000 {
            s.push_str("Subject: bomb\nContent-Type: message/rfc822\n\n");
        }
        s.push_str("Subject: fond\n\nfond\n");
        crlf(&s)
    };
    for raw in [multiparts, messages] {
        let started = Instant::now();
        let m = read(&raw);
        assert!(started.elapsed().as_secs() < 5, "{:?}", started.elapsed());
        assert!(
            m.damage.contains(&"limit_reached".to_owned()),
            "{:?}",
            m.damage
        );
    }
    let mut s = String::from("Subject: deep\n");
    for i in 0..50 {
        s.push_str(&format!(
            "Content-Type: multipart/mixed; boundary=d{i}\n\n--d{i}\n"
        ));
    }
    s.push_str("Content-Type: text/plain\n\nau fond du puits\n");
    let m = read(&crlf(&s));
    assert!(
        m.visible_text.contains("au fond du puits"),
        "{:?}",
        m.visible_text
    );
}
