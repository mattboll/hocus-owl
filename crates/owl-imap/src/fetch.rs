//! What a `UID FETCH` asks for, and what it gives back: Gmail's items
//! included. Only items that leave `\Seen` as it is can be named.

use async_imap::imap_proto::{AttributeValue, MessageSection, SectionPath};

use crate::utf7;

/// One item of a fetch. `UID` is always asked.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum Item {
    Flags,
    InternalDate,
    /// `RFC822.SIZE`.
    Size,
    /// CONDSTORE's `MODSEQ`.
    ModSeq,
    GmMsgId,
    GmThrId,
    GmLabels,
    /// `BODY.PEEK[HEADER.FIELDS (…)]`.
    HeaderFields(Vec<String>),
    /// `BODY.PEEK[HEADER]`.
    Header,
    /// `BODY.PEEK[]`: the whole message.
    Message,
}

impl Item {
    pub(crate) fn wire(&self) -> Option<String> {
        Some(match self {
            Item::Flags => "FLAGS".to_owned(),
            Item::InternalDate => "INTERNALDATE".to_owned(),
            Item::Size => "RFC822.SIZE".to_owned(),
            Item::ModSeq => "MODSEQ".to_owned(),
            Item::GmMsgId => "X-GM-MSGID".to_owned(),
            Item::GmThrId => "X-GM-THRID".to_owned(),
            Item::GmLabels => "X-GM-LABELS".to_owned(),
            Item::Header => "BODY.PEEK[HEADER]".to_owned(),
            Item::Message => "BODY.PEEK[]".to_owned(),
            Item::HeaderFields(names) => {
                let ok = |n: &String| {
                    !n.is_empty() && n.bytes().all(|b| b.is_ascii_alphanumeric() || b == b'-')
                };
                if names.is_empty() || !names.iter().all(ok) {
                    return None;
                }
                format!("BODY.PEEK[HEADER.FIELDS ({})]", names.join(" "))
            }
        })
    }

    pub(crate) fn is_gmail(&self) -> bool {
        matches!(self, Item::GmMsgId | Item::GmThrId | Item::GmLabels)
    }
}

/// One message's answer. What was not asked, or not given, is `None`.
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct Fetched {
    pub uid: u32,
    /// `\Recent` left out: it is the server's, never a client's.
    pub flags: Option<Vec<String>>,
    pub internal_date: Option<InternalDate>,
    pub size: Option<u32>,
    pub modseq: Option<u64>,
    pub gm_msgid: Option<u64>,
    pub gm_thrid: Option<u64>,
    /// Gmail's labels, decoded: `\Inbox`, `\Important`, `Projets/Été`.
    pub gm_labels: Option<Vec<String>>,
    /// The header, whole or its fields.
    pub header: Option<Vec<u8>>,
    pub message: Option<Vec<u8>>,
}

/// INTERNALDATE: the instant, and the offset the server gave it with.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct InternalDate {
    /// Seconds since the epoch, UTC.
    pub unix: i64,
    /// The server's offset, in minutes east of UTC.
    pub offset_minutes: i32,
}

/// Reads one FETCH's attributes. `None` when it has no UID: an unsolicited
/// flag change, which a `UID FETCH` does not answer with. `Err` when the
/// labels were asked and could not be read.
pub(crate) fn fetched(
    attributes: &[AttributeValue<'_>],
    labels_asked: bool,
    utf8: bool,
) -> Result<Option<Fetched>, ()> {
    let mut out = Fetched::default();
    let mut uid = None;
    let mut unknown = false;
    for attribute in attributes {
        match attribute {
            AttributeValue::Uid(n) => uid = Some(*n),
            AttributeValue::Flags(flags) => {
                out.flags = Some(
                    flags
                        .iter()
                        .filter(|f| !f.eq_ignore_ascii_case("\\Recent"))
                        .map(|f| f.to_string())
                        .collect(),
                );
            }
            AttributeValue::InternalDate(text) => out.internal_date = internal_date(text),
            AttributeValue::Rfc822Size(n) => out.size = Some(*n),
            AttributeValue::ModSeq(n) => out.modseq = Some(*n),
            AttributeValue::GmailMsgId(n) => out.gm_msgid = Some(*n),
            AttributeValue::GmailThrId(n) => out.gm_thrid = Some(*n),
            AttributeValue::GmailLabels(labels) => {
                out.gm_labels = Some(labels.iter().map(|l| label(l, utf8)).collect());
            }
            AttributeValue::BodySection {
                section: None,
                data,
                ..
            } => out.message = data.as_deref().map(<[u8]>::to_vec),
            AttributeValue::BodySection {
                section: Some(SectionPath::Full(MessageSection::Header)),
                data,
                ..
            }
            | AttributeValue::Rfc822Header(data) => {
                out.header = data.as_deref().map(<[u8]>::to_vec);
            }
            AttributeValue::Unknown => unknown = true,
            _ => {}
        }
    }
    let Some(uid) = uid else {
        return Ok(None);
    };
    // The parser gives up on a label list it cannot read (a literal in it)
    // and calls the whole item unknown: taking that for "no labels" would
    // lose them.
    if labels_asked && out.gm_labels.is_none() && unknown {
        return Err(());
    }
    out.uid = uid;
    Ok(Some(out))
}

/// A label as Gmail sent it: unescaped, then decoded from modified UTF-7
/// unless UTF8=ACCEPT is on. One that does not decode is kept as sent: an
/// unknown label is never an error (copy.md section 2).
fn label(raw: &str, utf8: bool) -> String {
    let text = unescape(raw);
    if utf8 {
        return text;
    }
    utf7::decode(&text).unwrap_or(text)
}

/// The parser keeps a quoted string's escapes (`"\\Inbox"` gives
/// `\\Inbox`); IMAP has two, `\\` and `\"`.
pub(crate) fn unescape(raw: &str) -> String {
    if !raw.contains('\\') {
        return raw.to_owned();
    }
    let mut out = String::with_capacity(raw.len());
    let mut chars = raw.chars();
    while let Some(c) = chars.next() {
        if c == '\\' {
            match chars.next() {
                Some(next @ ('\\' | '"')) => out.push(next),
                Some(next) => {
                    out.push('\\');
                    out.push(next);
                }
                None => out.push('\\'),
            }
        } else {
            out.push(c);
        }
    }
    out
}

/// `21-Nov-2026 10:00:00 +0100`, the day maybe padded with a space.
pub(crate) fn internal_date(text: &str) -> Option<InternalDate> {
    let mut words = text.split_whitespace();
    let (date, time, zone) = (words.next()?, words.next()?, words.next()?);
    let mut date = date.split('-');
    let day: u32 = date.next()?.parse().ok()?;
    let month = date.next()?;
    let month = MONTHS.iter().position(|m| m.eq_ignore_ascii_case(month))? as u32 + 1;
    let year: i64 = date.next()?.parse().ok()?;
    let mut time = time.split(':');
    let hour: i64 = time.next()?.parse().ok()?;
    let minute: i64 = time.next()?.parse().ok()?;
    let second: i64 = time.next()?.parse().ok()?;
    let (sign, digits) = match zone.as_bytes().first()? {
        b'+' => (1, &zone[1..]),
        b'-' => (-1, &zone[1..]),
        _ => return None,
    };
    if digits.len() != 4 || !(1..=31).contains(&day) || hour > 23 || minute > 59 || second > 60 {
        return None;
    }
    // The server's bytes: four of them may not be four digits, nor cut
    // where a character ends.
    let offset: i32 =
        digits.get(..2)?.parse::<i32>().ok()? * 60 + digits.get(2..)?.parse::<i32>().ok()?;
    let offset = sign * offset;
    let local = days_from_civil(year, month, day) * 86_400 + hour * 3600 + minute * 60 + second;
    Some(InternalDate {
        unix: local - i64::from(offset) * 60,
        offset_minutes: offset,
    })
}

const MONTHS: [&str; 12] = [
    "Jan", "Feb", "Mar", "Apr", "May", "Jun", "Jul", "Aug", "Sep", "Oct", "Nov", "Dec",
];

/// Days from 1970-01-01 to a proleptic Gregorian date (Howard Hinnant's
/// `days_from_civil`, public domain).
fn days_from_civil(year: i64, month: u32, day: u32) -> i64 {
    let y = if month <= 2 { year - 1 } else { year };
    let era = y.div_euclid(400);
    let yoe = y - era * 400;
    let m = i64::from(month);
    let doy = (153 * (if m > 2 { m - 3 } else { m + 9 }) + 2) / 5 + i64::from(day) - 1;
    let doe = yoe * 365 + yoe / 4 - yoe / 100 + doy;
    era * 146_097 + doe - 719_468
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn internal_dates_read() {
        let d = internal_date("21-Nov-2026 10:00:00 +0100").unwrap();
        assert_eq!(d.unix, 1_795_251_600);
        assert_eq!(d.offset_minutes, 60);
        assert_eq!(internal_date(" 1-Jan-1970 00:00:00 +0000").unwrap().unix, 0);
        assert_eq!(
            internal_date("29-Feb-2024 23:59:59 -0230").unwrap().unix,
            1_709_251_199 + 2 * 3600 + 30 * 60
        );
        assert_eq!(internal_date("32-Jan-2026 00:00:00 +0000"), None);
        assert_eq!(internal_date("1-Foo-2026 00:00:00 +0000"), None);
        // A zone of four bytes cut inside a character: refused, no panic.
        assert_eq!(internal_date("1-Jan-2026 00:00:00 +1é1"), None);
    }

    #[test]
    fn escapes_are_undone() {
        assert_eq!(unescape(r"\\Inbox"), r"\Inbox");
        assert_eq!(unescape(r#"say \"hi\""#), r#"say "hi""#);
        assert_eq!(unescape(r"\Inbox"), r"\Inbox");
        assert_eq!(unescape(r"a\\\\b"), r"a\\b");
    }
}
