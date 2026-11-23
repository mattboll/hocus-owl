//! What we send, we read identically: a built message through owl-mime,
//! the parser the store uses, gives back its fields, text and files.

use owl_compose::{Attachment, Mailbox};
use owl_mime::{Parsed, Role};

use crate::common::{build, draft, stamp};

#[test]
fn a_built_message_reads_back_the_same() {
    let mut d = draft();
    d.subject = "Re: Le devis — révisé, « enfin »".to_owned();
    d.to.push(Mailbox::new(
        Some("Lenoir, Gérard (Client)"),
        "g2@client.example",
    ));
    d.bcc = vec![Mailbox::new(None, "z@z.example")];
    d.in_reply_to = Some("parent@client.example".to_owned());
    d.references = vec![
        "root@client.example".to_owned(),
        "parent@client.example".to_owned(),
    ];
    d.text = "Bonjour Gérard,\n\nLe devis révisé est joint : 1 200 €.\n\n-- \nAna\n".to_owned();
    let files = [
        (
            "devis révisé.pdf",
            "application/pdf",
            b"%PDF-1.7 devis".to_vec(),
        ),
        (
            "photo.jpg",
            "image/jpeg",
            vec![0xFF, 0xD8, 0xFF, 0xE0, 0, 1, 2, 3],
        ),
        (
            "données.csv",
            "text/csv",
            "a;b\nété;1\n".as_bytes().to_vec(),
        ),
    ];
    d.attachments = files
        .iter()
        .map(|(name, mime_type, bytes)| Attachment {
            name: (*name).to_owned(),
            mime_type: (*mime_type).to_owned(),
            bytes: bytes.clone(),
        })
        .collect();
    let built = build(&d);
    let Parsed::Read(m) = owl_mime::parse(&built.bytes, 0) else {
        panic!("not parsed");
    };

    assert_eq!(m.subject, d.subject);
    assert_eq!(m.message_id.as_deref(), Some(stamp().message_id.as_str()));
    assert_eq!(m.in_reply_to.as_deref(), Some("parent@client.example"));
    assert_eq!(m.references, d.references);
    assert_eq!(m.date, stamp().date.timestamp());
    let of = |role: Role| -> Vec<(Option<String>, String)> {
        m.addresses
            .iter()
            .filter(|a| a.role == role)
            .map(|a| (a.name.clone(), a.address.clone()))
            .collect()
    };
    let mine = |list: &[Mailbox]| -> Vec<(Option<String>, String)> {
        list.iter()
            .map(|a| (a.name.clone(), a.address.clone()))
            .collect()
    };
    assert_eq!(of(Role::From), mine(std::slice::from_ref(&d.from)));
    assert_eq!(of(Role::To), mine(&d.to));
    assert_eq!(of(Role::Cc), mine(&d.cc));
    assert!(of(Role::Bcc).is_empty());
    assert_eq!(m.sender, "Ana Lima");
    assert!(m.damage.is_empty(), "{:?}", m.damage);
    assert!(m.warnings.is_empty(), "{:?}", m.warnings);

    // The text a reader sees: the HTML twin's, the same words and lines.
    let lines: Vec<&str> = m.visible_text.lines().map(str::trim_end).collect();
    let typed: Vec<&str> = d.text.trim_end().lines().map(str::trim_end).collect();
    assert_eq!(lines, typed, "{}", m.visible_text);

    assert_eq!(m.attachments.len(), files.len());
    for (attachment, (name, mime_type, bytes)) in m.attachments.iter().zip(&files) {
        assert_eq!(attachment.name.as_deref(), Some(*name));
        assert_eq!(attachment.mime_type, *mime_type);
        assert_eq!(attachment.size, bytes.len() as u64);
        assert_eq!(
            owl_mime::attachment_bytes(&built.bytes, &attachment.part).as_ref(),
            Some(bytes)
        );
    }
}
