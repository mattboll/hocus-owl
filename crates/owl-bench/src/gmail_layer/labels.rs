//! Gmail's labels as Dovecot keywords, both ways. A keyword is an IMAP
//! atom: no space, no parenthesis, ASCII only. A label is any text: "Plus
//! tard/2026-12-03", "Marqué important". So a label's keyword is its
//! modified UTF-7 (RFC 3501, 5.1.3), with the characters an atom cannot
//! hold encoded the same way, base64 runs between `&` and `-`. A keyword
//! "the phone" sets in plain modified UTF-7 (`Projets/&AMk-t&AOk-`) reads
//! as the label it names.

/// Keywords that give a message Gmail's `\Sent` or `\Draft` label away
/// from the Sent or Drafts mailbox: the layer gives one to a message it
/// takes from there into INBOX (`+X-GM-LABELS (\Inbox)`), and takes it
/// home again when `\Inbox` goes. Neither a label nor a flag a client sees.
pub(super) const SENT_HOME: &str = "$BenchSent";
pub(super) const DRAFT_HOME: &str = "$BenchDraft";

/// The Dovecot keyword that holds Gmail's label `label`.
pub fn label_keyword(label: &str) -> String {
    encode(label, |c| {
        matches!(c, '\x21'..='\x7e')
            && !matches!(c, '&' | '(' | ')' | '{' | '%' | '*' | '"' | '\\' | ']')
    })
}

/// The label a Dovecot keyword holds; the keyword itself when it does not
/// decode.
pub fn keyword_label(keyword: &str) -> String {
    decode(keyword).unwrap_or_else(|| keyword.to_owned())
}

/// A keyword the layer takes for a label: neither a system flag nor a `$`
/// keyword.
pub(super) fn is_label(flag: &str) -> bool {
    !flag.starts_with('\\') && !flag.starts_with('$')
}

/// A flag a client sees in `FLAGS`: neither a label nor one of the layer's
/// own keywords.
pub(super) fn is_flag(flag: &str) -> bool {
    !is_label(flag) && flag != SENT_HOME && flag != DRAFT_HOME
}

/// `X-GM-LABELS`'s value for a message in Dovecot's `mailbox` with these
/// flags: its place, then its labels. Gmail leaves `\Inbox` out of what
/// INBOX itself shows (spike 6): `from_inbox`.
pub(super) fn gmail_labels(
    mailbox: Option<&str>,
    from_inbox: bool,
    flags: &[String],
    utf8: bool,
) -> String {
    // Spam takes a message out of every label, `\Inbox` included (spam.md,
    // section 4); its keywords stay in Dovecot, so labels Gmail would keep
    // come back with it out of Spam.
    if mailbox == Some("Junk") {
        return "()".to_owned();
    }
    let has = |home: &str| flags.iter().any(|f| f == home);
    let place = match mailbox {
        Some("INBOX") if from_inbox => None,
        Some("INBOX") => Some("\\Inbox"),
        Some("Drafts") => Some("\\Draft"),
        Some("Sent") => Some("\\Sent"),
        _ => None,
    };
    // A draft moved to the Trash keeps its `\\Draft` label (spike 7): the
    // `\\Draft` flag every APPEND to Drafts sets says it.
    let kept = [
        ("\\Sent", has(SENT_HOME)),
        ("\\Draft", has(DRAFT_HOME) || has("\\Draft")),
    ]
    .into_iter()
    .filter(|(label, kept)| *kept && place != Some(label))
    .map(|(label, _)| label.to_owned());
    let labels: Vec<String> = place
        .map(str::to_owned)
        .into_iter()
        .chain(kept)
        .chain(
            flags
                .iter()
                .filter(|f| is_label(f))
                .map(|k| for_client(&keyword_label(k), utf8)),
        )
        .map(|l| String::from_utf8_lossy(&super::lexer::quote(&l)).into_owned())
        .collect();
    format!("({})", labels.join(" "))
}

/// A label as the client reads it: UTF-8 once it enabled `UTF8=ACCEPT`,
/// modified UTF-7 otherwise, as Gmail sends them.
pub(super) fn for_client(label: &str, utf8: bool) -> String {
    if utf8 {
        label.to_owned()
    } else {
        encode(label, |c| matches!(c, '\x20'..='\x7e') && c != '&')
    }
}

/// A label as the client wrote it, in UTF-8 or in modified UTF-7.
pub(super) fn from_client(written: &str, utf8: bool) -> String {
    if utf8 {
        written.to_owned()
    } else {
        decode(written).unwrap_or_else(|| written.to_owned())
    }
}

const BASE64: &[u8; 64] = b"ABCDEFGHIJKLMNOPQRSTUVWXYZabcdefghijklmnopqrstuvwxyz0123456789+,";

/// Modified UTF-7, the characters `direct` accepts written as they are.
fn encode(text: &str, direct: impl Fn(char) -> bool) -> String {
    let mut out = String::with_capacity(text.len());
    let mut run: Vec<u16> = Vec::new();
    let flush = |run: &mut Vec<u16>, out: &mut String| {
        if run.is_empty() {
            return;
        }
        let bytes: Vec<u8> = run.iter().flat_map(|u| u.to_be_bytes()).collect();
        out.push('&');
        for chunk in bytes.chunks(3) {
            let n = chunk
                .iter()
                .enumerate()
                .fold(0u32, |n, (i, b)| n | u32::from(*b) << (16 - 8 * i));
            for i in 0..=chunk.len() {
                out.push(char::from(BASE64[(n >> (18 - 6 * i) & 63) as usize]));
            }
        }
        out.push('-');
        run.clear();
    };
    for c in text.chars() {
        if c == '&' {
            flush(&mut run, &mut out);
            out.push_str("&-");
        } else if direct(c) {
            flush(&mut run, &mut out);
            out.push(c);
        } else {
            let mut units = [0u16; 2];
            run.extend_from_slice(c.encode_utf16(&mut units));
        }
    }
    flush(&mut run, &mut out);
    out
}

/// Modified UTF-7 back to text; `None` when it is not.
fn decode(text: &str) -> Option<String> {
    let mut out = String::with_capacity(text.len());
    let mut rest = text;
    while let Some(at) = rest.find('&') {
        out.push_str(&rest[..at]);
        let end = at + rest[at..].find('-')?;
        let run = &rest[at + 1..end];
        if run.is_empty() {
            out.push('&');
        } else {
            let mut bits = 0u32;
            let mut held = 0;
            let mut bytes = Vec::new();
            for b in run.bytes() {
                let v = BASE64.iter().position(|c| *c == b)? as u32;
                bits = bits << 6 | v;
                held += 6;
                if held >= 8 {
                    held -= 8;
                    bytes.push((bits >> held) as u8);
                    bits &= (1 << held) - 1;
                }
            }
            if bytes.len() % 2 != 0 {
                return None;
            }
            let units: Vec<u16> = bytes
                .chunks(2)
                .map(|p| u16::from_be_bytes([p[0], p[1]]))
                .collect();
            out.push_str(&String::from_utf16(&units).ok()?);
        }
        rest = &rest[end + 1..];
    }
    out.push_str(rest);
    Some(out)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn labels_and_keywords_both_ways() {
        for (label, keyword) in [
            ("Work", "Work"),
            ("Projets/Été", "Projets/&AMk-t&AOk-"),
            ("Plus tard/2026-12-03", "Plus&ACA-tard/2026-12-03"),
            ("Marqué important", "Marqu&AOkAIA-important"),
            ("say \"hi\"", "say&ACAAIg-hi&ACI-"),
            ("A & B", "A&ACA-&-&ACA-B"),
            ("a/b/c", "a/b/c"),
        ] {
            assert_eq!(label_keyword(label), keyword, "{label}");
            assert_eq!(keyword_label(keyword), label, "{keyword}");
        }
        assert_eq!(keyword_label("a&b"), "a&b", "not modified UTF-7: kept");
    }

    #[test]
    fn labels_as_the_client_reads_them() {
        assert_eq!(for_client("Plus tard/Été", false), "Plus tard/&AMk-t&AOk-");
        assert_eq!(for_client("Plus tard/Été", true), "Plus tard/Été");
        assert_eq!(from_client("Projets/&AMk-t&AOk-", false), "Projets/Été");
        assert_eq!(from_client("Projets/&AMk-t", true), "Projets/&AMk-t");
    }
}
