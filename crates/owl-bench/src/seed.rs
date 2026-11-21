//! Many messages at once, and a look at the whole server, over an IMAP
//! connection of the bench's own straight to Dovecot (no proxy, no client
//! of ours): `doveadm` takes one message a process, too slow for the
//! thousands a copy's tests need, and cannot set INTERNALDATE.

use std::collections::BTreeMap;
use std::io::{BufRead, BufReader, Read, Write};
use std::net::TcpStream;
use std::time::Duration;

use crate::dovecot::{Dovecot, PASSWORD, USER};

/// Long enough under load; a seeding that waits this long has failed.
const PATIENCE: Duration = Duration::from_secs(30);

/// APPENDs written before their answers are read: few enough that
/// neither side's buffers fill.
const AT_ONCE: usize = 50;

/// Every mailbox's HIGHESTMODSEQ and every message's flags, as Dovecot
/// has them: a read-only client leaves both as they were (copy.md
/// section 3).
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Snapshot {
    pub modseqs: BTreeMap<String, u64>,
    /// By mailbox and UID, sorted; `\Recent` left out.
    pub flags: BTreeMap<(String, u32), Vec<String>>,
}

impl Dovecot<'_> {
    /// Appends each message, with its INTERNALDATE (seconds since the
    /// epoch, UTC), to `mailbox`, in order; their UIDs.
    pub fn append(&self, mailbox: &str, messages: &[(&[u8], i64)]) -> Vec<u32> {
        let mut imap = Imap::login(self);
        let mut uids = Vec::with_capacity(messages.len());
        for chunk in messages.chunks(AT_ONCE) {
            let mut tags = Vec::with_capacity(chunk.len());
            for (raw, date) in chunk {
                let tag = imap.tag();
                let head = format!(
                    "{tag} APPEND \"{mailbox}\" () \"{}\" {{{}+}}\r\n",
                    internal_date(*date),
                    raw.len()
                );
                imap.write(head.as_bytes());
                imap.write(raw);
                imap.write(b"\r\n");
                tags.push(tag);
            }
            for tag in tags {
                let lines = imap.answer(&tag);
                let done = lines.last().expect("a tagged line");
                // `aN OK [APPENDUID validity uid] …`
                let uid = done
                    .split_once("[APPENDUID ")
                    .and_then(|(_, rest)| rest.split(']').next())
                    .and_then(|codes| codes.split_whitespace().nth(1))
                    .and_then(|uid| uid.parse().ok())
                    .unwrap_or_else(|| panic!("no APPENDUID: {done}"));
                uids.push(uid);
            }
        }
        imap.logout();
        uids
    }

    /// Every mailbox's HIGHESTMODSEQ and every message's flags, read on a
    /// connection of its own with `STATUS` and `EXAMINE`, which change
    /// neither.
    pub fn snapshot(&self) -> Snapshot {
        let mut imap = Imap::login(self);
        let tag = imap.tag();
        let listed = imap.command(&tag, "LIST \"\" \"*\"");
        let mut mailboxes: Vec<String> = listed
            .iter()
            .filter(|l| l.starts_with("* LIST ") && !l.contains("\\Noselect"))
            .filter_map(|l| {
                let name = l.rsplit_once(' ')?.1;
                Some(name.trim_matches('"').to_owned())
            })
            .collect();
        mailboxes.sort();
        let mut modseqs = BTreeMap::new();
        let mut flags = BTreeMap::new();
        for mailbox in mailboxes {
            let tag = imap.tag();
            let lines = imap.command(&tag, &format!("STATUS \"{mailbox}\" (HIGHESTMODSEQ)"));
            let modseq = lines
                .iter()
                .find_map(|l| {
                    let at = l.find("HIGHESTMODSEQ ")?;
                    l[at + 14..].trim_end_matches(')').parse().ok()
                })
                .unwrap_or_else(|| panic!("no HIGHESTMODSEQ for {mailbox}: {lines:?}"));
            modseqs.insert(mailbox.clone(), modseq);
            let tag = imap.tag();
            imap.command(&tag, &format!("EXAMINE \"{mailbox}\""));
            let tag = imap.tag();
            for line in imap.command(&tag, "UID FETCH 1:* (FLAGS)") {
                let Some((uid, mut f)) = fetched_flags(&line) else {
                    continue;
                };
                f.sort();
                flags.insert((mailbox.clone(), uid), f);
            }
        }
        imap.logout();
        Snapshot { modseqs, flags }
    }
}

/// `* 3 FETCH (UID 7 FLAGS (\Seen $Label))`, in either order.
fn fetched_flags(line: &str) -> Option<(u32, Vec<String>)> {
    if !line.starts_with("* ") || !line.contains(" FETCH ") {
        return None;
    }
    let uid = line
        .split_once("UID ")?
        .1
        .split([' ', ')'])
        .next()?
        .parse()
        .ok()?;
    let inner = line.split_once("FLAGS (")?.1.split(')').next()?;
    let flags = inner
        .split_whitespace()
        .filter(|f| !f.eq_ignore_ascii_case("\\Recent"))
        .map(str::to_owned)
        .collect();
    Some((uid, flags))
}

/// INTERNALDATE's form, in UTC.
fn internal_date(unix: i64) -> String {
    const MONTHS: [&str; 12] = [
        "Jan", "Feb", "Mar", "Apr", "May", "Jun", "Jul", "Aug", "Sep", "Oct", "Nov", "Dec",
    ];
    let (days, secs) = (unix.div_euclid(86_400), unix.rem_euclid(86_400));
    // Howard Hinnant's `civil_from_days`, public domain.
    let z = days + 719_468;
    let era = z.div_euclid(146_097);
    let doe = z - era * 146_097;
    let yoe = (doe - doe / 1460 + doe / 36_524 - doe / 146_096) / 365;
    let doy = doe - (365 * yoe + yoe / 4 - yoe / 100);
    let mp = (5 * doy + 2) / 153;
    let day = doy - (153 * mp + 2) / 5 + 1;
    let month = if mp < 10 { mp + 3 } else { mp - 9 };
    let year = yoe + era * 400 + i64::from(month <= 2);
    format!(
        "{day:02}-{}-{year} {:02}:{:02}:{:02} +0000",
        MONTHS[(month - 1) as usize],
        secs / 3600,
        secs % 3600 / 60,
        secs % 60
    )
}

/// The bench's own connection.
struct Imap {
    writer: TcpStream,
    reader: BufReader<TcpStream>,
    next: u32,
}

impl Imap {
    fn login(dovecot: &Dovecot<'_>) -> Imap {
        let writer = TcpStream::connect(dovecot.addr()).expect("Dovecot listens");
        writer.set_read_timeout(Some(PATIENCE)).expect("a timeout");
        let reader = BufReader::new(writer.try_clone().expect("a second handle"));
        let mut imap = Imap {
            writer,
            reader,
            next: 0,
        };
        let greeting = imap.line();
        assert!(greeting.starts_with("* OK"), "{greeting}");
        let tag = imap.tag();
        imap.command(&tag, &format!("LOGIN {USER} {PASSWORD}"));
        imap
    }

    fn tag(&mut self) -> String {
        self.next += 1;
        format!("b{}", self.next)
    }

    fn write(&mut self, bytes: &[u8]) {
        self.writer
            .write_all(bytes)
            .unwrap_or_else(|e| panic!("cannot write to Dovecot: {e}"));
    }

    fn command(&mut self, tag: &str, text: &str) -> Vec<String> {
        self.write(format!("{tag} {text}\r\n").as_bytes());
        self.answer(tag)
    }

    /// The lines up to `tag`'s, which must be `OK`; literals skipped.
    fn answer(&mut self, tag: &str) -> Vec<String> {
        let mut lines = Vec::new();
        loop {
            let line = self.line();
            if let Some(len) = literal(&line) {
                let mut skip = vec![0; len];
                self.reader
                    .read_exact(&mut skip)
                    .unwrap_or_else(|e| panic!("Dovecot's literal: {e}"));
            }
            let done = line.starts_with(&format!("{tag} "));
            lines.push(line);
            if done {
                let last = lines.last().expect("pushed");
                assert!(
                    last.starts_with(&format!("{tag} OK")),
                    "Dovecot refused: {last}"
                );
                return lines;
            }
        }
    }

    fn line(&mut self) -> String {
        let mut line = String::new();
        let n = self
            .reader
            .read_line(&mut line)
            .unwrap_or_else(|e| panic!("Dovecot did not answer: {e}"));
        assert!(n > 0, "Dovecot closed the connection");
        line.trim_end().to_owned()
    }

    fn logout(mut self) {
        let tag = self.tag();
        self.command(&tag, "LOGOUT");
    }
}

fn literal(line: &str) -> Option<usize> {
    let inner = line.strip_suffix('}')?;
    let open = inner.rfind('{')?;
    inner[open + 1..].parse().ok()
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn dates_in_internaldate_s_form() {
        assert_eq!(internal_date(0), "01-Jan-1970 00:00:00 +0000");
        assert_eq!(internal_date(1_795_251_600), "21-Nov-2026 09:00:00 +0000");
        assert_eq!(internal_date(1_709_251_199), "29-Feb-2024 23:59:59 +0000");
    }

    #[test]
    fn flags_of_a_fetch_line() {
        assert_eq!(
            fetched_flags("* 3 FETCH (UID 7 FLAGS (\\Seen \\Recent $Label))"),
            Some((7, vec!["\\Seen".to_owned(), "$Label".to_owned()]))
        );
        assert_eq!(
            fetched_flags("* 3 FETCH (FLAGS () UID 9)"),
            Some((9, vec![]))
        );
        assert_eq!(fetched_flags("b3 OK done"), None);
    }
}
