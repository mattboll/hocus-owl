//! The headers we write (CONT-39, CONT-02) and what is checked before a
//! message may go (CONT-27, SYNC-23).

use owl_compose::{Attachment, Limits, Mailbox, Refusal};

use crate::common::{
    assert_seven_bit_and_short, build, draft, header_block, parse, part_field, stamp, text,
};

const NAME: &str = "Compte rendu réunion de l'équipe produit — novembre 2026 (version finale).pdf";

/// 120 characters, accented.
fn long_subject() -> String {
    let subject = "Réunion d'équipe du jeudi : décisions prises, échéances à tenir, \
                   points à éclaircir avec l'équipe très élargie de Nantes";
    assert_eq!(subject.chars().count(), 120);
    subject.to_owned()
}

#[test]
fn cont_39_headers_neither_leak_nor_lie() {
    for from in [
        Mailbox::new(Some("Ana Lima"), "ana@work.example"),
        Mailbox::new(Some("Anaïs Lima-Fernández"), "anais.lima@perso.example"),
    ] {
        let mut d = draft();
        d.from = from.clone();
        d.subject = long_subject();
        d.attachments = vec![Attachment {
            name: NAME.to_owned(),
            mime_type: "application/pdf".to_owned(),
            bytes: b"%PDF-1.7\n".repeat(1000),
        }];
        let message_id = owl_compose::new_message_id(&from).unwrap();
        let mut stamp = stamp();
        stamp.message_id = message_id.clone();
        let built = owl_compose::build(&d, &stamp, &Limits::GMAIL).unwrap();
        let bytes = &built.bytes;
        assert_seven_bit_and_short(bytes);

        let parsed = parse(bytes);
        assert_eq!(parsed.subject(), Some(long_subject().as_str()));
        let sender = parsed.from().and_then(|a| a.first()).unwrap();
        assert_eq!(sender.name(), from.name.as_deref());
        assert_eq!(sender.address(), Some(from.address.as_str()));

        // Both forms of the name, each read alone.
        let disposition = part_field(
            bytes,
            "Content-Disposition: attachment",
            "Content-Disposition",
        );
        assert!(disposition.contains("filename*"), "{disposition}");
        assert!(!disposition.contains("=?"), "{disposition}");
        assert_eq!(
            owl_mime::parameter(disposition.as_bytes(), "filename").as_deref(),
            Some(NAME)
        );
        let content_type = part_field(bytes, "Content-Disposition: attachment", "Content-Type");
        assert!(content_type.contains("name=\"=?UTF-8?B?"), "{content_type}");
        assert!(!content_type.contains("name*"), "{content_type}");
        assert_eq!(
            owl_mime::parameter(content_type.as_bytes(), "name").as_deref(),
            Some(NAME)
        );

        // The Message-ID: 128 random bits at the From domain.
        let headers = header_block(bytes);
        let domain = from.domain().unwrap();
        let (random, right) = message_id.split_once('@').unwrap();
        assert_eq!(right, domain);
        assert_eq!(random.len(), 32);
        assert!(random.chars().all(|c| c.is_ascii_hexdigit()));
        assert!(
            headers.contains(&format!("\r\nMessage-ID: <{message_id}>")),
            "{headers}"
        );
        assert_ne!(owl_compose::new_message_id(&from).unwrap(), message_id);
        if let Ok(host) = std::fs::read_to_string("/proc/sys/kernel/hostname") {
            let host = host.trim();
            if host.len() > 3 {
                assert!(
                    !text(bytes).contains(host),
                    "the hostname is in the message"
                );
            }
        }

        // The Date in Paris in November.
        assert!(
            headers.contains("\r\nDate: Thu, 26 Nov 2026 08:53:00 +0100"),
            "{headers}"
        );
        assert_eq!(
            parsed.date().map(|d| d.to_timestamp()),
            Some(stamp.date.timestamp())
        );

        // Nothing that names the program or the machine.
        for field in ["User-Agent", "X-Mailer", "X-Originating", "Received", "Bcc"] {
            assert!(
                !headers
                    .to_ascii_lowercase()
                    .contains(&format!("\n{}:", field.to_ascii_lowercase())),
                "{field}"
            );
        }
        // Bodies only quoted-printable or base64.
        for encoding in text(bytes)
            .split("\r\n")
            .filter_map(|l| l.strip_prefix("Content-Transfer-Encoding: "))
        {
            assert!(
                ["quoted-printable", "base64"].contains(&encoding),
                "{encoding}"
            );
        }
    }
}

#[test]
fn cont_02_no_bcc_field_but_in_the_envelope() {
    let mut d = draft();
    d.bcc = vec![Mailbox::new(Some("Zoé"), "z@z.example")];
    let built = build(&d);
    let bytes = text(&built.bytes);
    assert!(
        !bytes
            .split("\r\n")
            .any(|l| l.to_ascii_lowercase().starts_with("bcc:")),
        "a Bcc: line"
    );
    assert!(!bytes.contains("z@z.example"));
    assert_eq!(
        built.envelope.recipients,
        [
            "gerard@client.example",
            "paul@client.example",
            "z@z.example"
        ]
    );
    assert_eq!(built.envelope.from, "ana@work.example");

    // A plain server's Sent copy keeps it.
    let copy = owl_compose::with_bcc_field(&built.bytes, &d.bcc);
    assert!(text(&copy).starts_with("Bcc: "), "{}", text(&copy));
    assert!(copy.ends_with(&built.bytes));
    let parsed = parse(&copy);
    let bcc = parsed.bcc().and_then(|a| a.first()).unwrap();
    assert_eq!(bcc.address(), Some("z@z.example"));
    assert_eq!(bcc.name(), Some("Zoé"));
}

#[test]
fn recipients_are_checked() {
    let mut d = draft();
    d.to.clear();
    d.cc.clear();
    assert_eq!(
        owl_compose::check(&d, &Limits::GMAIL),
        Err(Refusal::NoRecipient)
    );

    // A recipient counted once whatever its case and field.
    let many: Vec<Mailbox> = (0..100)
        .map(|i| Mailbox::new(None, &format!("p{i}@x.example")))
        .collect();
    d.to = many.clone();
    d.bcc = vec![Mailbox::new(None, "P7@X.example")];
    let envelope = owl_compose::check(&d, &Limits::GMAIL).unwrap();
    assert_eq!(envelope.recipients.len(), 100);
    d.cc = vec![Mailbox::new(None, "p100@x.example")];
    assert_eq!(
        owl_compose::check(&d, &Limits::GMAIL),
        Err(Refusal::TooManyRecipients {
            count: 101,
            limit: 100
        })
    );

    let mut d = draft();
    d.cc = vec![Mailbox::new(None, "paul@")];
    assert_eq!(
        owl_compose::check(&d, &Limits::GMAIL),
        Err(Refusal::BadAddress {
            address: "paul@".to_owned()
        })
    );
    // The refusal's words in a log hold no address.
    let said = owl_compose::check(&d, &Limits::GMAIL)
        .unwrap_err()
        .to_string();
    assert!(!said.contains("paul"), "{said}");
}

#[test]
fn cont_27_a_message_over_the_size_is_refused() {
    let mut d = draft();
    d.attachments = vec![Attachment {
        name: "film.mp4".to_owned(),
        mime_type: "video/mp4".to_owned(),
        bytes: vec![7; 30 * 1024 * 1024],
    }];
    match owl_compose::build(&d, &stamp(), &Limits::GMAIL) {
        Err(Refusal::TooLarge { size, limit }) => {
            assert_eq!(limit, 25 * 1024 * 1024);
            // Base64 makes 30 MB about 40.
            assert!(size > 40 * 1024 * 1024, "{size}");
        }
        other => panic!("{other:?}"),
    }
    d.attachments[0].bytes.truncate(15 * 1024 * 1024);
    let built = build(&d);
    assert!(built.bytes.len() < 25 * 1024 * 1024);
}

#[test]
fn boundaries_share_nothing_between_messages() {
    let mut d = draft();
    d.attachments = vec![Attachment {
        name: "a.pdf".to_owned(),
        mime_type: "application/pdf".to_owned(),
        bytes: b"%PDF".to_vec(),
    }];
    let boundaries = |bytes: &[u8]| -> Vec<String> {
        text(bytes)
            .replace("\r\n ", " ")
            .split("boundary=\"")
            .skip(1)
            .map(|b| b[..b.find('"').unwrap()].to_owned())
            .collect()
    };
    let first = boundaries(&build(&d).bytes);
    let second = boundaries(&build(&d).bytes);
    assert_eq!(first.len(), 2);
    for a in &first {
        assert_eq!(a.len(), 32, "{a}");
        for b in &second {
            // No run of 8 characters in common.
            assert!(
                (0..a.len() - 8).all(|i| !b.contains(&a[i..i + 8])),
                "{a} and {b}"
            );
        }
    }
}
