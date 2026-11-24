//! The parts' encodings mail-builder would choose otherwise (CONT-39,
//! CONT-40): text always quoted-printable, its lines starting "From "
//! protected; a file's part written whole, its name both as `filename*`
//! (RFC 2231, mail-builder's) and as `name="=?UTF-8?B?…?="` (RFC 2047
//! inside quotes, which RFC 2047 forbids but Outlook reads, and only
//! that); every line at most 78 characters, base64's 76.

use encodify::rfc2047;
use encodify::{Fold, base64, qp};
use mail_builder::headers::Header;
use mail_builder::headers::content_type::ContentType;
use mail_builder::headers::message_id::MessageId;
use mail_builder::mime::{BodyPart, MimePart};

/// Quoted-printable's longest line, its soft break's `=` included.
const QP_LINE: usize = 76;

/// A text part, `charset=utf-8`, quoted-printable whatever it holds: a
/// mail never depends on 8BITMIME, and a long paragraph keeps its one line
/// through soft breaks (CONT-40).
pub(crate) fn text_part(mime_type: &str, text: &str) -> MimePart<'static> {
    let text = text.replace("\r\n", "\n").replace('\r', "");
    let encoded = protect_from(&qp::BODY.encode(text));
    MimePart::new(
        ContentType::new(mime_type.to_owned()).attribute("charset", "utf-8"),
        BodyPart::Text(encoded.into()),
    )
    .transfer_encoding("quoted-printable")
}

/// Quoted-printable lines starting `From ` start `=46rom ` instead: an mbox
/// on the way would add a `>` (RFC 4155). A line pushed past 76 is broken
/// again, never inside an escape.
fn protect_from(encoded: &str) -> String {
    let mut out = String::with_capacity(encoded.len() + 16);
    for (i, line) in encoded.split("\r\n").enumerate() {
        if i > 0 {
            out.push_str("\r\n");
        }
        let Some(rest) = line.strip_prefix("From ") else {
            out.push_str(line);
            continue;
        };
        let line = format!("=46rom {rest}");
        if line.len() <= QP_LINE {
            out.push_str(&line);
            continue;
        }
        // The line is ASCII (quoted-printable): any byte is a char boundary.
        let mut at = QP_LINE - 1;
        while line[..at].ends_with('=') || line[..at - 1].ends_with('=') {
            at -= 1;
        }
        out.push_str(&line[..at]);
        out.push_str("=\r\n");
        out.push_str(&line[at..]);
    }
    out
}

/// A file's whole part, headers and base64, which mail-builder then puts
/// as it is between its boundaries. `disposition` is `attachment` or
/// `inline`.
pub(crate) fn binary_part(
    mime_type: &str,
    name: Option<&str>,
    disposition: &str,
    content_id: Option<&str>,
    bytes: &[u8],
) -> MimePart<'static> {
    let name = name.map(clean_name).filter(|n| !n.is_empty());
    let mut out = Vec::with_capacity(bytes.len() / 3 * 4 + bytes.len() / 38 + 512);
    out.extend_from_slice(b"Content-Type: ");
    out.extend_from_slice(media_type(mime_type).as_bytes());
    if let Some(name) = &name {
        out.extend_from_slice(b";\r\n name=");
        out.extend_from_slice(quoted_name(name).as_bytes());
    }
    out.extend_from_slice(b"\r\nContent-Disposition: ");
    let mut field = ContentType::new(disposition.to_owned());
    if let Some(name) = &name {
        field = field.attribute("filename", name.clone());
    }
    field.write_header(&mut out, "Content-Disposition: ".len());
    if let Some(id) = content_id {
        let id = id.trim().trim_start_matches('<').trim_end_matches('>');
        out.extend_from_slice(b"Content-ID: ");
        MessageId::new(id.to_owned()).write_header(&mut out, "Content-ID: ".len());
    }
    out.extend_from_slice(b"Content-Transfer-Encoding: base64\r\n\r\n");
    let encoded = base64::MIME.encode(bytes);
    out.extend_from_slice(encoded.trim_end_matches("\r\n").as_bytes());
    MimePart::raw(BodyPart::Binary(out.into()))
}

/// A plain `type/subtype` of token characters, lower case; anything else
/// is `application/octet-stream`: the type is the user's file's, and goes
/// in a header.
fn media_type(mime_type: &str) -> String {
    let token = |s: &str| {
        !s.is_empty()
            && s.len() <= 64
            && s.chars()
                .all(|c| c.is_ascii_alphanumeric() || "!#$&-^_.+".contains(c))
    };
    match mime_type.trim().split_once('/') {
        Some((t, s)) if token(t) && token(s) => mime_type.trim().to_ascii_lowercase(),
        _ => "application/octet-stream".to_owned(),
    }
}

/// A file's name without control characters (a name is one line).
fn clean_name(name: &str) -> String {
    name.chars().filter(|c| !c.is_control()).collect::<String>()
}

/// `name=`'s quoted value: the name itself when it is plain ASCII and
/// fits its line, else encoded words, folded between them.
fn quoted_name(name: &str) -> String {
    let plain = name
        .chars()
        .all(|c| (c.is_ascii_graphic() && c != '"' && c != '\\') || c == ' ');
    // ` name="`, the name and `"`: at most 78.
    if plain && !name.ends_with(' ') && " name=\"".len() + name.len() < 78 {
        return format!("\"{name}\"");
    }
    let mut out = String::from("\"");
    let mut column = " name=\"".len();
    // One column kept for the closing quote.
    let fold = Fold::new(77, b"\r\n ", 1);
    rfc2047::B.encode_words("UTF-8", name, &mut column, fold, &mut out);
    out.push('"');
    out
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn from_is_protected_and_lines_stay_short() {
        let text = format!(
            "From here\nnot From there\n{}",
            "From ".to_owned() + &"x".repeat(80)
        );
        let encoded = protect_from(&qp::BODY.encode(&text));
        assert!(encoded.starts_with("=46rom here\r\n"), "{encoded}");
        assert!(encoded.contains("\r\nnot From there\r\n"), "{encoded}");
        for line in encoded.split("\r\n") {
            assert!(line.len() <= QP_LINE, "{line:?}");
            assert!(!line.starts_with("From "), "{line:?}");
        }
        assert_eq!(
            qp::BODY.decode(&encoded).unwrap(),
            text.replace('\n', "\r\n").as_bytes()
        );
    }

    #[test]
    fn media_types() {
        assert_eq!(media_type("Application/PDF"), "application/pdf");
        assert_eq!(
            media_type("text/plain; charset=x"),
            "application/octet-stream"
        );
        assert_eq!(media_type("pdf"), "application/octet-stream");
        assert_eq!(media_type("a/b\r\nBcc: x"), "application/octet-stream");
    }

    #[test]
    fn plain_names_stay_plain() {
        assert_eq!(quoted_name("devis-v3.pdf"), "\"devis-v3.pdf\"");
        assert!(quoted_name("été.pdf").starts_with("\"=?UTF-8?B?"));
        assert!(quoted_name("a\"b.pdf").starts_with("\"=?UTF-8?B?"));
    }
}
