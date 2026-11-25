//! A `mailto:` link read (daily-use.md, section 6.1; CONT-14), the one
//! rule for both ways a link comes: a mail's, and the desktop's. It fills
//! To, Cc, the subject and the text, and nothing else: never a file, a
//! Bcc, a sender or another header; what it asked of those is named by
//! kind, so the composer says it. It never sends.

use owl_types::{LeftOut, address};

use crate::Mailbox;

/// A subject from a link, at most this many characters.
pub const SUBJECT_MOST: usize = 250;
/// A text from a link, at most this many bytes.
pub const BODY_MOST: usize = 64 * 1024;

/// What a link fills.
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct Mailto {
    /// The addresses before `?`, then each `to=`'s. Those that do not
    /// parse stay, for the composer to show them incomplete.
    pub to: Vec<Mailbox>,
    pub cc: Vec<Mailbox>,
    /// One line.
    pub subject: String,
    /// Its new lines kept, as `\n`.
    pub body: String,
    /// What it asked and does not get, each kind once, in the line's order.
    pub left_out: Vec<LeftOut>,
}

/// A link that is not a `mailto:` one, or does not decode as UTF-8: refused
/// whole.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct Malformed;

impl std::fmt::Display for Malformed {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.write_str("not a well-formed mailto: link")
    }
}

impl std::error::Error for Malformed {}

/// Whether `link` is a `mailto:` one, by its scheme alone.
pub fn is_mailto(link: &str) -> bool {
    link.trim()
        .get(..7)
        .is_some_and(|scheme| scheme.eq_ignore_ascii_case("mailto:"))
}

/// `link` read: RFC 6068's form, percent-decoded as UTF-8 (`+` is a plus).
pub fn mailto(link: &str) -> Result<Mailto, Malformed> {
    let link = link.trim();
    if !is_mailto(link) {
        return Err(Malformed);
    }
    let rest = &link[7..];
    // A fragment is no part of the address.
    let rest = rest.split_once('#').map_or(rest, |(before, _)| before);
    let (to, query) = rest.split_once('?').unwrap_or((rest, ""));
    let mut read = Mailto {
        to: people(&decoded(to)?),
        ..Mailto::default()
    };
    let (mut subject, mut body) = (None, None);
    for field in query.split('&').filter(|f| !f.is_empty()) {
        let (name, value) = field.split_once('=').unwrap_or((field, ""));
        let (name, value) = (decoded(name)?.to_ascii_lowercase(), decoded(value)?);
        match name.as_str() {
            "to" => read.to.extend(people(&value)),
            "cc" => read.cc.extend(people(&value)),
            "subject" => {
                subject.get_or_insert(value);
            }
            "body" => {
                body.get_or_insert(value);
            }
            _ if value.trim().is_empty() || name.is_empty() => {}
            "attach" | "attachment" => read.left_out.push(LeftOut::Attachment),
            "bcc" => read.left_out.push(LeftOut::Bcc),
            "from" => read.left_out.push(LeftOut::From),
            _ => read.left_out.push(LeftOut::Headers),
        }
    }
    read.subject = one_line(subject.as_deref().unwrap_or_default());
    read.body = text(body.as_deref().unwrap_or_default());
    read.left_out.sort_by_key(|kind| {
        LeftOut::ALL
            .iter()
            .position(|k| k == kind)
            .unwrap_or(usize::MAX)
    });
    read.left_out.dedup();
    Ok(read)
}

/// `%XX` decoded, the result UTF-8; a `%` without two hex digits refuses.
fn decoded(text: &str) -> Result<String, Malformed> {
    let bytes = text.as_bytes();
    let mut out = Vec::with_capacity(bytes.len());
    let mut at = 0;
    while at < bytes.len() {
        if bytes[at] == b'%' {
            let hex = text.get(at + 1..at + 3).ok_or(Malformed)?;
            out.push(u8::from_str_radix(hex, 16).map_err(|_| Malformed)?);
            at += 3;
        } else {
            out.push(bytes[at]);
            at += 1;
        }
    }
    String::from_utf8(out).map_err(|_| Malformed)
}

fn people(text: &str) -> Vec<Mailbox> {
    address::split_list(text)
        .into_iter()
        .map(|w| Mailbox {
            name: w.name,
            address: w.address,
        })
        .collect()
}

/// A subject: its line breaks dropped, no other control character, at most
/// [`SUBJECT_MOST`] characters.
fn one_line(subject: &str) -> String {
    let line = subject
        .split(['\r', '\n'])
        .map(str::trim)
        .filter(|piece| !piece.is_empty())
        .collect::<Vec<_>>()
        .join(" ");
    line.chars()
        .map(|c| if c.is_control() { ' ' } else { c })
        .take(SUBJECT_MOST)
        .collect()
}

/// A text: `\r\n` and `\r` as `\n`, no other control character but a tab,
/// at most [`BODY_MOST`] bytes, cut between two characters.
fn text(body: &str) -> String {
    let body = body.replace("\r\n", "\n").replace('\r', "\n");
    let mut kept = String::with_capacity(body.len().min(BODY_MOST));
    for c in body
        .chars()
        .filter(|c| !c.is_control() || matches!(c, '\n' | '\t'))
    {
        if kept.len() + c.len_utf8() > BODY_MOST {
            break;
        }
        kept.push(c);
    }
    kept
}
