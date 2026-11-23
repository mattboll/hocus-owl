//! What the tests share: messages written here, parsed.

use owl_mime::{Message, Parsed};

/// A message's text with LF lines, as tests write it, made CRLF.
pub fn crlf(text: &str) -> Vec<u8> {
    text.replace("\r\n", "\n")
        .replace('\n', "\r\n")
        .into_bytes()
}

pub fn read(raw: &[u8]) -> Message {
    match owl_mime::parse(raw, 1_700_000_000) {
        Parsed::Read(message) => *message,
        Parsed::Failed => panic!("the message did not parse"),
    }
}

pub fn fixture(path: &str) -> Vec<u8> {
    std::fs::read(format!(
        "{}/tests/fixtures/{path}",
        env!("CARGO_MANIFEST_DIR")
    ))
    .unwrap()
}

/// An HTML-only message around `body`.
pub fn html(body: &str) -> Vec<u8> {
    crlf(&format!(
        "From: Camille Roy <camille@x.example>\nTo: <ana@example.com>\n\
         Subject: Lunch\nDate: Tue, 14 Nov 2023 22:13:20 +0000\nMIME-Version: 1.0\n\
         Content-Type: text/html; charset=utf-8\n\n{body}\n"
    ))
}
