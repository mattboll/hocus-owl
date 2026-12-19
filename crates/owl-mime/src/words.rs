//! RFC 2047 encoded words as mail is really written (CONT-44), held to
//! jsmime's table: adjacent words of one charset joined before
//! conversion (a character split across two decodes), the blanks between
//! two words dropped, base64 with spaces, stray `=` and odd padding
//! tolerated, a word whose charset or encoding is unknown left as written.
//! The charsets are mail-parser's (WHATWG's labels, UTF-7, and the
//! multi-byte ones of `full_encoding`). Raw 8-bit text around the words is
//! UTF-8 when it is (RFC 6532), else windows-1252 (CONT-42).
//!
//! Ours rather than mail-parser's own decoding, which differs from the
//! table on five cases (an unknown charset decoded as UTF-8, stray `=` in
//! base64, odd padding, two ISO-2022-JP words joined).

use encoding_rs::WINDOWS_1252;
use mail_parser::Charset;

enum Piece {
    Plain(Vec<u8>),
    Word { label: String, bytes: Vec<u8> },
}

/// A header value's text: unfolded, trimmed, its encoded words decoded.
pub fn decode_words(raw: &[u8]) -> String {
    let unfolded: Vec<u8> = raw
        .iter()
        .copied()
        .filter(|b| !matches!(b, b'\r' | b'\n'))
        .collect();
    let input = unfolded.trim_ascii();
    let mut pieces: Vec<Piece> = Vec::new();
    let mut plain = Vec::new();
    let mut i = 0;
    while let Some(&byte) = input.get(i) {
        let here = input.get(i..).unwrap_or_default();
        if here.starts_with(b"=?")
            && let Some((label, bytes, len)) = encoded_word(here)
        {
            if !plain.is_empty() {
                pieces.push(Piece::Plain(std::mem::take(&mut plain)));
            }
            // Blanks between two words are not text.
            if let [.., Piece::Word { .. }, Piece::Plain(between)] = pieces.as_slice()
                && between.iter().all(u8::is_ascii_whitespace)
            {
                pieces.pop();
            }
            match pieces.last_mut() {
                // ISO-2022-JP is stateful: two words joined would put an
                // escape right after an escape, an error (jsmime's bug
                // 1374149). Each decodes alone.
                Some(Piece::Word {
                    label: last,
                    bytes: joined,
                }) if *last == label && !stateful(&label) => {
                    joined.extend_from_slice(&bytes);
                }
                _ => pieces.push(Piece::Word { label, bytes }),
            }
            i += len;
        } else {
            plain.push(byte);
            i += 1;
        }
    }
    if !plain.is_empty() {
        pieces.push(Piece::Plain(plain));
    }
    let mut out = String::new();
    for piece in pieces {
        match piece {
            Piece::Plain(bytes) => out.push_str(&eight_bit(&bytes)),
            Piece::Word { label, bytes } => match Charset::from_label(label.as_bytes()) {
                Some(charset) => out.push_str(&charset.decode(&bytes)),
                None => out.push_str(&String::from_utf8_lossy(&bytes)),
            },
        }
    }
    out
}

fn stateful(label: &str) -> bool {
    matches!(label, "iso-2022-jp" | "csiso2022jp")
}

/// Raw 8-bit text: UTF-8 when it is, else windows-1252.
pub(crate) fn eight_bit(bytes: &[u8]) -> String {
    match std::str::from_utf8(bytes) {
        Ok(text) => text.to_owned(),
        Err(_) => WINDOWS_1252
            .decode_without_bom_handling(bytes)
            .0
            .into_owned(),
    }
}

/// `=?charset?Q|B?text?=` at the start of `s`: its charset label
/// (lowercase, without an RFC 2231 language), its bytes, and its length.
/// `None` when it is not one, or names a charset or an encoding we do not
/// know: it is then text.
fn encoded_word(s: &[u8]) -> Option<(String, Vec<u8>, usize)> {
    let rest = s.strip_prefix(b"=?")?;
    let q = rest.iter().position(|b| *b == b'?')?;
    let (label, rest) = rest.split_at_checked(q)?;
    if label.is_empty() || label.len() > 64 || label.iter().any(u8::is_ascii_whitespace) {
        return None;
    }
    let label = String::from_utf8_lossy(label).to_ascii_lowercase();
    let label = label.split('*').next().unwrap_or_default().to_owned();
    Charset::from_label(label.as_bytes())?;
    let (encoding, rest) = match rest {
        [b'?', e, b'?', rest @ ..] => (e.to_ascii_lowercase(), rest),
        _ => return None,
    };
    let end = rest.windows(2).position(|w| w == b"?=")?;
    let text = rest.get(..end)?;
    let bytes = match encoding {
        b'q' => q_decode(text),
        b'b' => b_decode(text),
        _ => return None,
    };
    let len = 2 + q + 1 + 2 + end + 2;
    Some((label, bytes, len))
}

fn q_decode(text: &[u8]) -> Vec<u8> {
    let mut out = Vec::with_capacity(text.len());
    let mut i = 0;
    while let Some(&b) = text.get(i) {
        match b {
            b'_' => out.push(b' '),
            b'=' => match (
                text.get(i + 1).copied().and_then(hex),
                text.get(i + 2).copied().and_then(hex),
            ) {
                (Some(high), Some(low)) => {
                    out.push(high << 4 | low);
                    i += 2;
                }
                _ => out.push(b'='),
            },
            b => out.push(b),
        }
        i += 1;
    }
    out
}

fn hex(b: u8) -> Option<u8> {
    (b as char).to_digit(16).map(|d| d as u8)
}

/// Base64, tolerant as jsmime is: blanks skipped, an `=` followed by more
/// data skipped, a last group short of its padding dropped.
fn b_decode(text: &[u8]) -> Vec<u8> {
    let compact: Vec<u8> = text
        .iter()
        .copied()
        .filter(|b| !b.is_ascii_whitespace())
        .collect();
    let data_end = compact
        .iter()
        .rposition(|b| *b != b'=')
        .map_or(0, |p| p + 1);
    let padding = compact.len() - data_end;
    let values: Vec<u8> = compact
        .get(..data_end)
        .unwrap_or_default()
        .iter()
        .filter_map(|b| sextet(*b))
        .collect();
    let mut out = Vec::with_capacity(values.len() * 3 / 4);
    let (groups, tail) = values.as_chunks::<4>();
    for group in groups {
        let n = group.iter().fold(0u32, |n, v| n << 6 | u32::from(*v));
        out.extend_from_slice(&n.to_be_bytes()[1..]);
    }
    let complete = match tail.len() {
        2 => padding >= 2,
        3 => padding >= 1,
        _ => false,
    };
    if complete {
        let n = tail.iter().fold(0u32, |n, v| n << 6 | u32::from(*v)) << (6 * (4 - tail.len()));
        out.extend_from_slice(n.to_be_bytes().get(1..tail.len()).unwrap_or_default());
    }
    out
}

fn sextet(b: u8) -> Option<u8> {
    match b {
        b'A'..=b'Z' => Some(b - b'A'),
        b'a'..=b'z' => Some(b - b'a' + 26),
        b'0'..=b'9' => Some(b - b'0' + 52),
        b'+' => Some(62),
        b'/' => Some(63),
        _ => None,
    }
}
