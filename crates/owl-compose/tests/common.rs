//! What the tests share: drafts written here, and readings of the bytes.

use chrono::{DateTime, FixedOffset, TimeZone};
use mail_parser::{Message, MessageParser};
use owl_compose::{Built, Draft, Limits, Mailbox, Stamp};
use owl_words::Lang;

/// Paris in November: one hour east.
pub fn paris(y: i32, mo: u32, d: u32, h: u32, mi: u32) -> DateTime<FixedOffset> {
    FixedOffset::east_opt(3600)
        .and_then(|tz| tz.with_ymd_and_hms(y, mo, d, h, mi, 0).single())
        .unwrap()
}

pub fn draft() -> Draft {
    Draft {
        from: Mailbox::new(Some("Ana Lima"), "ana@work.example"),
        to: vec![Mailbox::new(Some("Gérard Lenoir"), "gerard@client.example")],
        cc: vec![Mailbox::new(None, "paul@client.example")],
        bcc: vec![],
        subject: "Le devis".to_owned(),
        text: "Bonjour Gérard,\n\nVoici le devis.\n\n-- \nAna\n".to_owned(),
        formats: None,
        signature: None,
        quote: None,
        in_reply_to: None,
        references: vec![],
        attachments: vec![],
        inline: vec![],
        lang: Lang::French,
    }
}

pub fn stamp() -> Stamp {
    Stamp {
        message_id: "0123456789abcdef0123456789abcdef@work.example".to_owned(),
        date: paris(2026, 11, 26, 8, 53),
    }
}

pub fn build(draft: &Draft) -> Built {
    owl_compose::build(draft, &stamp(), &Limits::GMAIL).unwrap()
}

pub fn text(bytes: &[u8]) -> &str {
    std::str::from_utf8(bytes).unwrap()
}

pub fn parse(bytes: &[u8]) -> Message<'_> {
    MessageParser::default().parse(bytes).unwrap()
}

/// Every line at most 78 characters, no byte at 0x80 or above, CRLF
/// only.
pub fn assert_seven_bit_and_short(bytes: &[u8]) {
    assert!(bytes.iter().all(|b| *b < 0x80), "an 8-bit byte");
    let text = text(bytes);
    assert!(
        !text.replace("\r\n", "").contains(['\r', '\n']),
        "a bare CR or LF"
    );
    for line in text.split("\r\n") {
        assert!(line.len() <= 78, "{} characters: {line:?}", line.len());
    }
}

/// The header block, unfolded, one field a line.
pub fn header_block(bytes: &[u8]) -> String {
    let text = text(bytes);
    let end = text.find("\r\n\r\n").unwrap();
    text[..end].replace("\r\n ", " ").replace("\r\n\t", " ")
}

/// A part's raw header field value, unfolded: the first part whose
/// headers hold `marker`.
pub fn part_field(bytes: &[u8], marker: &str, field: &str) -> String {
    let text = text(bytes);
    let at = text.find(marker).unwrap();
    let start = text[..at].rfind("\r\n--").unwrap();
    let end = start + text[start..].find("\r\n\r\n").unwrap();
    let headers = text[start..end].replace("\r\n ", " ");
    let prefix = format!("{field}: ");
    headers
        .split("\r\n")
        .find_map(|l| l.strip_prefix(&prefix))
        .unwrap()
        .to_owned()
}

/// A message of `tests/fixtures`, as the store keeps it.
pub fn fixture(name: &str) -> Vec<u8> {
    let path = format!("{}/tests/fixtures/{name}", env!("CARGO_MANIFEST_DIR"));
    std::fs::read(&path).unwrap_or_else(|e| panic!("{path}: {e}"))
}

/// The account answering, ana@work.example.
pub fn ana() -> Mailbox {
    Mailbox::new(Some("Ana Lima"), "ana@work.example")
}

/// The user's addresses: the work account's and the personal one's.
pub fn me() -> owl_compose::Me {
    owl_compose::Me::new(["ana@work.example", "ana@perso.example"])
}

/// The addresses of a list of mailboxes.
pub fn addresses(list: &[Mailbox]) -> Vec<&str> {
    list.iter().map(|m| m.address.as_str()).collect()
}
