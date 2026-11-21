//! One tolerant parameter parser (CONT-22), for attachments' names, held
//! to jsmime's table. Precedence: a valid RFC 2231 `name*`, then
//! `name*0`, `name*1`… joined up to the first gap (and to the first
//! section written twice), then the plain value with its encoded words
//! decoded; the first of duplicates wins. A value
//! that does not decode in its charset is skipped for the next form, never
//! the part. Bidi controls become spaces, as jsmime makes them.
//!
//! Ours rather than mail-parser's `attribute`, which joins `name` with
//! `name*1` (`basicbar`), keeps continuations past a gap and prefers an
//! undecodable `name*` to the plain value.

use mail_parser::Charset;

use crate::words::{decode_words, eight_bit};

/// The value of parameter `name` in a raw Content-Type or
/// Content-Disposition field value.
pub fn parameter(raw: &[u8], name: &str) -> Option<String> {
    let params = split(raw);
    let name = name.to_ascii_lowercase();
    let star = format!("{name}*");
    let value = params
        .iter()
        .find(|p| p.name == star)
        .and_then(|p| extended(&p.value))
        .or_else(|| continuations(&params, &name))
        .or_else(|| {
            params
                .iter()
                .find(|p| p.name == name)
                .map(|p| decode_words(&p.value))
        })?;
    Some(
        value
            .chars()
            .map(|c| match c {
                '\u{202a}'..='\u{202e}' | '\u{2066}'..='\u{2069}' => ' ',
                c => c,
            })
            .collect(),
    )
}

struct Param {
    /// Lowercase, as written before its `=`.
    name: String,
    /// Unquoted, controls removed.
    value: Vec<u8>,
}

/// The `name=value` pairs after the field's first `;`. A pair without `=`
/// is skipped; after a value, anything up to the next `;` is ignored.
fn split(raw: &[u8]) -> Vec<Param> {
    let s: Vec<u8> = raw
        .iter()
        .copied()
        .filter(|b| !matches!(b, b'\r' | b'\n'))
        .collect();
    let mut out = Vec::new();
    let Some(mut i) = s.iter().position(|b| *b == b';') else {
        return out;
    };
    while i < s.len() {
        // At a `;`.
        i += 1;
        let start = i;
        while i < s.len() && !matches!(s[i], b'=' | b';') {
            i += 1;
        }
        if i >= s.len() || s[i] == b';' {
            continue;
        }
        let name = String::from_utf8_lossy(&s[start..i])
            .trim()
            .to_ascii_lowercase();
        i += 1;
        while i < s.len() && matches!(s[i], b' ' | b'\t') {
            i += 1;
        }
        let mut value = Vec::new();
        if s.get(i) == Some(&b'"') {
            i += 1;
            while i < s.len() && s[i] != b'"' {
                if s[i] == b'\\' {
                    i += 1;
                    if i >= s.len() {
                        break;
                    }
                }
                value.push(s[i]);
                i += 1;
            }
        } else {
            while i < s.len() && !matches!(s[i], b';' | b' ' | b'\t') {
                value.push(s[i]);
                i += 1;
            }
        }
        while i < s.len() && s[i] != b';' {
            i += 1;
        }
        value.retain(|b| !b.is_ascii_control());
        out.push(Param { name, value });
    }
    out
}

/// `charset'language'text`, percent-encoded (RFC 2231): `None` when the
/// charset is missing or unknown, or the text does not decode in it.
fn extended(value: &[u8]) -> Option<String> {
    let (charset, text) = charset_and_text(value)?;
    strict(charset, &percent_decode(text))
}

fn charset_and_text(value: &[u8]) -> Option<(Charset, &[u8])> {
    let first = value.iter().position(|b| *b == b'\'')?;
    let rest = &value[first + 1..];
    let text = match rest.iter().position(|b| *b == b'\'') {
        Some(second) => &rest[second + 1..],
        None => rest,
    };
    let label = &value[..first];
    if label.is_empty() {
        return None;
    }
    Some((Charset::from_label(label)?, text))
}

fn strict(charset: Charset, bytes: &[u8]) -> Option<String> {
    let (text, malformed) = charset.decode_checked(bytes);
    (!malformed).then(|| text.into_owned())
}

fn percent_decode(text: &[u8]) -> Vec<u8> {
    let mut out = Vec::with_capacity(text.len());
    let mut i = 0;
    while i < text.len() {
        let hex = |b: u8| (b as char).to_digit(16).map(|d| d as u8);
        if text[i] == b'%'
            && let (Some(high), Some(low)) = (
                text.get(i + 1).copied().and_then(hex),
                text.get(i + 2).copied().and_then(hex),
            )
        {
            out.push(high << 4 | low);
            i += 3;
            continue;
        }
        out.push(text[i]);
        i += 1;
    }
    out
}

/// `name*0`, `name*1`…, the first of each section, joined up to the first
/// gap; the extended ones (`name*N*`) in section 0's charset.
fn continuations(params: &[Param], name: &str) -> Option<String> {
    let prefix = format!("{name}*");
    let mut sections: Vec<(u32, bool, &[u8])> = Vec::new();
    // A section seen twice ends them: what follows is not trusted.
    for p in params {
        let Some(rest) = p.name.strip_prefix(&prefix) else {
            continue;
        };
        let (number, extended) = match rest.strip_suffix('*') {
            Some(number) => (number, true),
            None => (rest, false),
        };
        let valid = !number.is_empty()
            && number.bytes().all(|b| b.is_ascii_digit())
            && (number == "0" || !number.starts_with('0'));
        let Some(n) = valid.then(|| number.parse::<u32>().ok()).flatten() else {
            continue;
        };
        if sections.iter().any(|(m, _, _)| *m == n) {
            break;
        }
        sections.push((n, extended, &p.value));
    }
    let section = |n: u32| sections.iter().find(|(m, _, _)| *m == n);
    let &(_, first_extended, first) = section(0)?;
    let (charset, first) = if first_extended {
        let (charset, text) = charset_and_text(first)?;
        (charset, text)
    } else {
        (Charset::default(), first)
    };
    let mut out = String::new();
    let mut pending: Vec<u8> = Vec::new();
    let mut n = 0;
    while let Some(&(_, extended, value)) = section(n) {
        let value = if n == 0 { first } else { value };
        if extended {
            pending.extend(percent_decode(value));
        } else {
            out.push_str(&strict(charset, &std::mem::take(&mut pending))?);
            out.push_str(&eight_bit(value));
        }
        n += 1;
    }
    out.push_str(&strict(charset, &pending)?);
    Some(out)
}
