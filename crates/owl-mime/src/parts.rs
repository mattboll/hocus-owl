//! What the user can save of a message (CONT-21, CONT-25): RFC 8621's
//! attachments as mail-parser lists them, plus every named non-text part
//! the body shows inline (a file the user sees can be saved and found),
//! each nested message once as `<Subject>.eml`, its own attachments left
//! to its card. Numbered as IMAP numbers sections.

use mail_parser::{MessagePart, MessageRef, PartKind};

use crate::Attachment;

pub(crate) fn attachments(message: &MessageRef<'_>) -> Vec<Attachment> {
    let mut parts: Vec<MessagePart<'_>> = message.attachments().collect();
    for part in message.text_body().chain(message.html_body()) {
        let shown = matches!(part.kind(), PartKind::Binary | PartKind::InlineBinary);
        if shown && part_name(&part).is_some() && !parts.iter().any(|p| p.id() == part.id()) {
            parts.push(part);
        }
    }
    parts.sort_by_key(|p| p.id());
    parts.iter().map(attachment).collect()
}

fn attachment(part: &MessagePart<'_>) -> Attachment {
    let name = match part.kind() {
        PartKind::Message(nested) => {
            let subject = crate::text::subject(&nested);
            Some(if subject.is_empty() {
                part_name(part).unwrap_or_else(|| "message.eml".to_owned())
            } else {
                format!("{subject}.eml")
            })
        }
        _ => part_name(part),
    };
    let mime_type = part_type(part);
    Attachment {
        part: section(part),
        name,
        mime_type,
        size: part.decoded_len() as u64,
    }
}

/// The decoded bytes of the part at `section` (as [`attachments`]
/// numbers it), for its text to be read: a nested message is its raw
/// bytes.
pub(crate) fn decoded(message: &MessageRef<'_>, section: &str) -> Option<Vec<u8>> {
    message
        .parts()
        .filter(|p| !p.is_multipart())
        .find(|p| self::section(p) == section)
        .map(|p| p.decoded().into_owned())
}

/// The part's IMAP section in its message: `1` for a single-part body,
/// else each multipart's child number from the root down (`2.1`).
fn section(part: &MessagePart<'_>) -> String {
    let mut path = Vec::new();
    let mut at = *part;
    while let Some(parent) = at.parent() {
        let n = parent
            .children()
            .position(|c| c.id() == at.id())
            .map_or(1, |i| i + 1);
        path.push(n.to_string());
        at = parent;
    }
    if path.is_empty() {
        return "1".to_owned();
    }
    path.reverse();
    path.join(".")
}

/// A part's `type/subtype`, lower case; `application/octet-stream`
/// without one.
pub fn part_type(part: &MessagePart<'_>) -> String {
    part.content_type()
        .map(|ct| match ct.subtype() {
            Some(sub) => format!("{}/{}", ct.ctype(), sub),
            None => ct.ctype().to_owned(),
        })
        .unwrap_or_else(|| "application/octet-stream".to_owned())
        .to_ascii_lowercase()
}

/// A part's file name, by CONT-22's precedence: Content-Disposition's
/// `filename` in its three forms, then Content-Type's `name`.
pub fn part_name(part: &MessagePart<'_>) -> Option<String> {
    let field = |name: &str| {
        part.headers()
            .get(name)
            .map(|h| h.raw_value())
            .unwrap_or_default()
    };
    crate::parameter(field("Content-Disposition"), "filename")
        .filter(|n| !n.trim().is_empty())
        .or_else(|| crate::parameter(field("Content-Type"), "name"))
        .filter(|n| !n.trim().is_empty())
}
