//! A forward (writing.md, section 3; CONT-35): inline, as Gmail does, the
//! original's visible text under a header block in the account's
//! language, and every part that is not its body carried once: a part its
//! HTML names by `cid:` stays inline, in `multipart/related` with its
//! Content-ID; every other one is an attachment. A signed or encrypted
//! mail goes whole, as a `message/rfc822` attachment: its parts taken
//! apart would no longer verify or open.

use std::collections::HashSet;

use mail_parser::{PartKind, PartRole};
use owl_mime::{part_name, part_type};
use owl_words::Lang;

use crate::original::{Original, read};
use crate::{Attachment, Draft, Heading, Inline, Mailbox};

/// The types of a signed or encrypted message (RFC 1847, RFC 8551).
const SEALED: &[(&str, &str)] = &[
    ("multipart", "signed"),
    ("multipart", "encrypted"),
    ("application", "pkcs7-mime"),
    ("application", "x-pkcs7-mime"),
];

/// A forward of `original` from the account's `from`, its text and
/// recipients empty: `Fwd: ` and the original's subject without its
/// prefixes, the original quoted under its header block, its parts.
/// `None` when the original cannot be read.
pub fn forward(original: &Original<'_>, from: Mailbox, lang: Lang) -> Option<Draft> {
    let read = read(original)?;
    let root = read.parsed.root();
    let mut draft = Draft {
        from,
        to: vec![],
        cc: vec![],
        bcc: vec![],
        subject: owl_types::subject::answer("Fwd: ", &read.subject),
        text: String::new(),
        formats: None,
        signature: None,
        quote: None,
        in_reply_to: None,
        references: vec![],
        attachments: vec![],
        inline: vec![],
        lang,
    };
    if SEALED.iter().any(|(t, s)| root.is_content_type(t, s)) {
        draft.attachments.push(Attachment {
            name: eml_name(root.subject()),
            mime_type: "message/rfc822".to_owned(),
            bytes: original.raw.to_vec(),
        });
        return Some(draft);
    }
    let named = cids(read.html.as_deref().unwrap_or_default());
    for part in root.parts() {
        if matches!(
            part.role(),
            PartRole::Container | PartRole::TextBody | PartRole::HtmlBody | PartRole::CopiedBody
        ) {
            continue;
        }
        let mime_type = part_type(&part);
        let bytes = part.decoded().into_owned();
        let content_id = part
            .content_id()
            .map(|id| id.trim().trim_start_matches('<').trim_end_matches('>'))
            .filter(|id| named.contains(&id.to_lowercase()));
        match content_id {
            Some(id) => draft.inline.push(Inline {
                content_id: id.to_owned(),
                name: part_name(&part),
                mime_type,
                bytes,
            }),
            None => draft.attachments.push(Attachment {
                name: match part.kind() {
                    PartKind::Message(nested) => eml_name(nested.subject()),
                    _ => part_name(&part).unwrap_or_default(),
                },
                mime_type,
                bytes,
            }),
        }
    }
    draft.quote = Some(read.quote(Heading::Forward {
        subject: read.subject.clone(),
        to: read.to.clone(),
    }));
    Some(draft)
}

/// The Content-IDs an HTML body names by `cid:` URLs, lower case.
fn cids(html: &str) -> HashSet<String> {
    let lower = html.to_lowercase();
    lower
        .match_indices("cid:")
        .map(|(at, _)| {
            let id = &lower[at + 4..];
            let end = id
                .find(|c: char| c.is_whitespace() || "\"'<>()".contains(c))
                .unwrap_or(id.len());
            id[..end].to_owned()
        })
        .filter(|id| !id.is_empty())
        .collect()
}

/// A whole message as a file: `<Subject>.eml`, as the reader names one
/// (CONT-25).
fn eml_name(subject: Option<&str>) -> String {
    match subject.map(str::trim).filter(|s| !s.is_empty()) {
        Some(subject) => format!("{subject}.eml"),
        None => "message.eml".to_owned(),
    }
}
