//! Text from a message's parts and headers, in the right charset
//! (CONT-41 to CONT-43), and the body a reader sees (CONT-18, CONT-21).
//!
//! mail-parser maps labels with WHATWG's table (`iso-8859-1` is
//! windows-1252) and decodes UTF-7. What it cannot know is left here: a
//! part without a label, or with one it does not know, is UTF-8 when its
//! bytes are, else chardetng's guess on a prefix (or, for HTML without a
//! label, its `<meta charset>`); `us-ascii` holding UTF-8 is UTF-8.

use std::borrow::Cow;

use chardetng::{EncodingDetector, Iso2022JpDetection, Utf8Detection};
use encoding_rs::Encoding;
use mail_parser::{DecodeProblems, MessagePart, MessageRef, PartKind};

use crate::visible::visible_text;

/// What chardetng reads of a part to guess its charset.
const GUESS_PREFIX: usize = 64 * 1024;

/// The subject, decoded by our encoded words (CONT-44); raw 8-bit text
/// is UTF-8 when it is, else windows-1252 (CONT-42).
pub(crate) fn subject(message: &MessageRef<'_>) -> String {
    crate::words::decode_words(crate::raw_header(message, "Subject"))
}

/// A message's body as its reader sees it.
#[derive(Debug, Default)]
pub(crate) struct Body {
    pub visible: String,
    pub hidden: String,
    /// The links a reader sees: text and target, as written.
    pub links: Vec<(String, String)>,
    /// Decoding problems not mended here, by name.
    pub problems: Vec<String>,
    pub charset_guess: Option<String>,
}

/// The HTML body when there is one, being what the reader shows, else the
/// text body; never empty while the other has text (CONT-20). Nested
/// messages follow, their words under this message (CONT-25).
pub(crate) fn body(message: &MessageRef<'_>) -> Body {
    let mut body = Body::default();
    let html: Vec<MessagePart<'_>> = message.html_body().collect();
    let text: Vec<MessagePart<'_>> = message.text_body().collect();
    let has_html = html.iter().any(|p| matches!(p.kind(), PartKind::Html));
    let (first, second) = if has_html { (html, text) } else { (text, html) };
    add_parts(&mut body, &first);
    if body.visible.trim().is_empty() {
        add_parts(&mut body, &second);
    }
    if body.visible.trim().is_empty() {
        // Text in no list: a `multipart/related` whose `start` is not its
        // first part, which mail-parser takes as the root (CONT-21).
        let leaves = leaves(message);
        let html: Vec<_> = leaves
            .iter()
            .filter(|p| matches!(p.kind(), PartKind::Html))
            .copied()
            .collect();
        if html.is_empty() {
            add_parts(&mut body, &leaves);
        } else {
            add_parts(&mut body, &html);
        }
    }
    for part in message.attachments() {
        if let PartKind::Message(nested) = part.kind() {
            let inner = self::body(&nested);
            let subject = subject(&nested);
            push_block(&mut body.visible, &subject);
            push_block(&mut body.visible, &inner.visible);
            push_block(&mut body.hidden, &inner.hidden);
            body.links.extend(inner.links);
            body.problems.extend(inner.problems);
            body.charset_guess = body.charset_guess.or(inner.charset_guess);
        }
    }
    body.visible = body.visible.trim().to_owned();
    body.hidden = body.hidden.trim().to_owned();
    body
}

/// A message's own leaf parts, in order, not those of messages in it.
pub(crate) fn leaves<'m>(message: &MessageRef<'m>) -> Vec<MessagePart<'m>> {
    let mut out = Vec::new();
    let mut stack = vec![message.root_part()];
    while let Some(part) = stack.pop() {
        if part.is_multipart() {
            let children: Vec<_> = part.children().collect();
            stack.extend(children.into_iter().rev());
        } else {
            out.push(part);
        }
    }
    out
}

fn add_parts(body: &mut Body, parts: &[MessagePart<'_>]) {
    for part in parts {
        let html = match part.kind() {
            PartKind::Html => true,
            PartKind::Text => false,
            // Images and the like in the body: their names are in the list.
            _ => continue,
        };
        let Some(decoded) = decode(part, html) else {
            continue;
        };
        body.problems.extend(decoded.problems);
        body.charset_guess = body.charset_guess.take().or(decoded.guess);
        if html {
            let seen = visible_text(&decoded.text);
            push_block(&mut body.visible, &seen.visible);
            push_block(&mut body.hidden, &seen.hidden);
            body.links.extend(seen.links);
        } else {
            push_block(&mut body.visible, decoded.text.trim_end());
            body.links
                .extend(crate::provenance::links_in_text(&decoded.text));
        }
    }
}

fn push_block(out: &mut String, text: &str) {
    if text.trim().is_empty() {
        return;
    }
    if !out.is_empty() {
        out.push_str("\n\n");
    }
    out.push_str(text);
}

/// A text or HTML part's text in its right charset: the reader's.
pub(crate) fn decoded(part: &MessagePart<'_>, html: bool) -> Option<String> {
    decode(part, html).map(|d| d.text.into_owned())
}

struct Decoded<'m> {
    text: Cow<'m, str>,
    problems: Vec<String>,
    guess: Option<String>,
}

/// A text or HTML part's text: as mail-parser decodes it, unless its label
/// is missing, unknown or `us-ascii`.
fn decode<'m>(part: &MessagePart<'m>, html: bool) -> Option<Decoded<'m>> {
    let (text, mut problems) = part.text_checked()?;
    let label = part
        .content_type()
        .and_then(|ct| ct.attribute("charset"))
        .map(|l| l.trim().to_ascii_lowercase())
        .filter(|l| !l.is_empty());
    let unknown = problems.contains(DecodeProblems::UNKNOWN_CHARSET);
    let ascii = label
        .as_deref()
        .is_some_and(|l| matches!(l, "us-ascii" | "ascii" | "us" | "ansi_x3.4-1968"));
    let mut guess = None;
    let text = if label.is_none() || unknown || ascii {
        let bytes = part.decoded();
        if bytes.is_ascii() {
            text
        } else if let Ok(utf8) = std::str::from_utf8(&bytes) {
            guess = Some("UTF-8".to_owned());
            Cow::Owned(utf8.to_owned())
        } else if ascii {
            // WHATWG: us-ascii is windows-1252, as mail-parser read it.
            text
        } else {
            let encoding = html
                .then(|| meta_charset(&bytes))
                .flatten()
                .unwrap_or_else(|| detect(&bytes));
            guess = Some(encoding.name().to_owned());
            let (text, _) = encoding.decode_without_bom_handling(&bytes);
            Cow::Owned(text.into_owned())
        }
    } else {
        text
    };
    if guess.is_some() {
        problems = DecodeProblems::default()
            | intersect(problems, DecodeProblems::MALFORMED_TRANSFER_ENCODING)
            | intersect(problems, DecodeProblems::UNKNOWN_TRANSFER_ENCODING);
    }
    Some(Decoded {
        text,
        problems: problems.names().map(str::to_owned).collect(),
        guess,
    })
}

fn intersect(problems: DecodeProblems, one: DecodeProblems) -> DecodeProblems {
    if problems.contains(one) {
        one
    } else {
        DecodeProblems::default()
    }
}

/// chardetng's guess on a prefix of the bytes.
fn detect(bytes: &[u8]) -> &'static Encoding {
    let prefix = bytes.get(..GUESS_PREFIX).unwrap_or(bytes);
    let mut detector = EncodingDetector::new(Iso2022JpDetection::Allow);
    detector.feed(prefix, prefix.len() == bytes.len());
    detector.guess(None, Utf8Detection::Allow)
}

/// The charset an HTML part's `<meta>` names in its first kilobyte, used
/// only when the MIME label is absent (CONT-43).
fn meta_charset(bytes: &[u8]) -> Option<&'static Encoding> {
    let head = bytes.get(..1024).unwrap_or(bytes);
    let lower = head.to_ascii_lowercase();
    let at = lower.windows(8).position(|w| w == b"charset=")? + 8;
    let value: Vec<u8> = lower
        .get(at..)?
        .iter()
        .copied()
        .skip_while(|b| matches!(b, b'"' | b'\'' | b' '))
        .take_while(|b| !matches!(b, b'"' | b'\'' | b' ' | b';' | b'>' | b'/'))
        .collect();
    Encoding::for_label(&value)
}
