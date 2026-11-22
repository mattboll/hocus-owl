//! What the window hands its reader of a message (window-reading.md,
//! section 6): the HTML body as sent and the `text/plain` alternative, each
//! in its right charset; the parts a `cid:` URL may name; whether the mail
//! is encrypted (CONT-16: never decrypted, never drawn) or its structure
//! damaged (CONT-20: what could be read is shown, under a warning).

use mail_parser::{MessageParser, MessagePart, PartKind};

use crate::text;

/// A message as the reader draws it.
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct Display {
    /// The HTML body, its parts joined, as sent: the reader cleans it.
    pub html: Option<String>,
    /// The plain text body: the alternative shown when the reader cannot
    /// draw the HTML, or the body itself when there is no HTML.
    pub text: Option<String>,
    /// The non-text parts a `cid:` URL may name, by Content-ID without its
    /// angle brackets.
    pub parts: Vec<(String, Vec<u8>)>,
    /// PGP/MIME or S/MIME encrypted: nothing of it is drawn.
    pub encrypted: bool,
    /// The parser found the structure damaged: parts may be missing.
    pub damaged: bool,
}

/// The parts a `cid:` URL may name, at most; and their bytes in all.
const MAX_PARTS: usize = 64;
const MAX_PART_BYTES: usize = 32 << 20;

/// What the reader draws of `raw`; `None` when it does not parse. Never
/// panics.
pub fn display(raw: &[u8]) -> Option<Display> {
    std::panic::catch_unwind(std::panic::AssertUnwindSafe(|| read(raw))).unwrap_or_else(|_| {
        tracing::warn!(bytes = raw.len(), "the parser panicked on a message");
        None
    })
}

fn read(raw: &[u8]) -> Option<Display> {
    let parsed = MessageParser::new().parse(raw)?;
    let root = parsed.root();
    let encrypted = parsed.parts().any(|p| encrypted(&p));
    let damaged = parsed.parts().any(|p| !p.flags().is_empty());
    if encrypted {
        return Some(Display {
            encrypted,
            damaged,
            ..Display::default()
        });
    }
    let html = joined(&root.html_body().collect::<Vec<_>>(), true);
    let text = joined(&root.text_body().collect::<Vec<_>>(), false);
    // Neither list holds the text of a `multipart/related` whose `start` is
    // not its first part (CONT-21): its leaves.
    let (html, text) = if html.is_none() && text.is_none() {
        let leaves = text::leaves(&root);
        (joined(&leaves, true), joined(&leaves, false))
    } else {
        (html, text)
    };
    let mut parts = Vec::new();
    let mut bytes = 0;
    for part in parsed.parts() {
        if parts.len() == MAX_PARTS {
            break;
        }
        let Some(id) = part.content_id().map(str::trim).filter(|id| !id.is_empty()) else {
            continue;
        };
        if part.is_multipart() || matches!(part.kind(), PartKind::Text | PartKind::Html) {
            continue;
        }
        let decoded = part.decoded();
        bytes += decoded.len();
        if bytes > MAX_PART_BYTES {
            break;
        }
        parts.push((id.to_owned(), decoded.into_owned()));
    }
    Some(Display {
        html,
        text,
        parts,
        encrypted,
        damaged,
    })
}

/// The text of the HTML parts of `list` (or its plain text ones),
/// decoded, joined; none when there is none.
fn joined(list: &[MessagePart<'_>], html: bool) -> Option<String> {
    let mut out = String::new();
    for part in list {
        let kind = matches!(
            (part.kind(), html),
            (PartKind::Html, true) | (PartKind::Text, false)
        );
        if !kind {
            continue;
        }
        let Some(decoded) = text::decoded(part, html) else {
            continue;
        };
        if decoded.trim().is_empty() {
            continue;
        }
        if !out.is_empty() {
            out.push_str(if html { "<hr>" } else { "\n\n" });
        }
        out.push_str(&decoded);
    }
    (!out.trim().is_empty()).then_some(out)
}

/// PGP/MIME (`multipart/encrypted`, RFC 3156) or S/MIME enveloped data
/// (`application/pkcs7-mime`, RFC 8551, but its signed-only form).
fn encrypted(part: &MessagePart<'_>) -> bool {
    let Some(ct) = part.content_type() else {
        return false;
    };
    let ctype = ct.ctype().to_ascii_lowercase();
    let sub = ct.subtype().unwrap_or_default().to_ascii_lowercase();
    match (ctype.as_str(), sub.as_str()) {
        ("multipart", "encrypted") => true,
        ("application", "pkcs7-mime" | "x-pkcs7-mime") => !ct
            .attribute("smime-type")
            .is_some_and(|t| t.eq_ignore_ascii_case("signed-data")),
        _ => false,
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn an_alternative_gives_both_bodies_and_its_parts() {
        let raw: &[u8] = b"From: a@example.com\r\nSubject: x\r\nMIME-Version: 1.0\r\n\
            Content-Type: multipart/related; boundary=r\r\n\r\n\
            --r\r\nContent-Type: multipart/alternative; boundary=a\r\n\r\n\
            --a\r\nContent-Type: text/plain; charset=iso-8859-1\r\n\r\nCaf\xe9\r\n\
            --a\r\nContent-Type: text/html; charset=utf-8\r\n\r\n<p>Caf\xc3\xa9 <img src=\"cid:logo@x\"></p>\r\n\
            --a--\r\n\
            --r\r\nContent-Type: image/png\r\nContent-ID: <logo@x>\r\nContent-Transfer-Encoding: base64\r\n\r\niVBORw==\r\n\
            --r--\r\n";
        let display = display(raw).unwrap();
        assert!(display.html.as_deref().unwrap().contains("Café"));
        assert_eq!(display.text.as_deref().map(str::trim), Some("Café"));
        assert_eq!(display.parts.len(), 1);
        assert_eq!(display.parts[0].0, "logo@x");
        assert!(!display.encrypted);
    }

    #[test]
    fn an_encrypted_mail_gives_nothing_to_draw() {
        let raw = "From: a@example.com\r\nSubject: x\r\nMIME-Version: 1.0\r\n\
            Content-Type: multipart/encrypted; protocol=\"application/pgp-encrypted\"; boundary=e\r\n\r\n\
            --e\r\nContent-Type: application/pgp-encrypted\r\n\r\nVersion: 1\r\n\
            --e\r\nContent-Type: application/octet-stream\r\n\r\n-----BEGIN PGP MESSAGE-----\r\n\
            --e--\r\n";
        let display = display(raw.as_bytes()).unwrap();
        assert!(display.encrypted);
        assert_eq!(display.html, None);
        assert_eq!(display.text, None);
    }
}
