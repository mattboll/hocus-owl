//! The SMTP guard (writing.md section 12): every line the connection
//! writes is read, in every build, against the outbox record the session
//! was opened for, and every answer the server gives is read too (SMTP goes
//! one command at a time, so the guard knows what each answers). A line
//! refused is never written, nor anything after it: the connection is done.
//!
//! | Line | Only when |
//! |---|---|
//! | `EHLO`, `AUTH XOAUTH2`/`PLAIN`, `NOOP`, `RSET`, `QUIT` | always (the AUTH line's secret skipped); before TLS, all but `AUTH` |
//! | `STARTTLS` | before TLS only |
//! | `MAIL FROM:<a>` | `a` the record's, `SIZE=` its size; once |
//! | `RCPT TO:<r>` | after `MAIL` was accepted; `r` one of the record's recipients, each once |
//! | `DATA` | after at least one accepted `RCPT`; once |
//! | the message | its bytes hash to the record's blob |
//!
//! A probe (a server tried before it shows or is kept, opening.md section
//! 3.3) has no record: `EHLO`, `STARTTLS`, `NOOP`, `RSET` and `QUIT` only,
//! never `AUTH` nor a transaction.
//!
//! `MAIL`, `RCPT` and `DATA` go only once the answer before them came. The
//! message is held here whole until its final dot, then let through only
//! when it is the record's. Once `STARTTLS` is answered `220`, nothing more
//! is written in clear, and a byte the server sends in clear before the
//! handshake (an answer slipped in ahead of TLS) ends the connection: TLS
//! never begins on it.

use owl_types::{BlobHash, Wire};
use sha2::{Digest, Sha256};

/// A server's line longer than this is not kept whole (lettre refuses it
/// anyway); a client's, refused.
const MAX_LINE: usize = 64 * 1024;

/// What one submission may send: the outbox record's envelope, its size and
/// its blob's hash (writing.md, sections 6 and 13).
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Submission {
    /// The account's address, `MAIL FROM`'s.
    pub from: String,
    /// Every recipient, Bcc included, each `RCPT TO` once.
    pub recipients: Vec<String>,
    /// The message's bytes, as recorded.
    pub size: u64,
    /// The SHA-256 of those bytes: the record's blob.
    pub blob: BlobHash,
}

/// What a connection is opened for: the guard's whole allowance.
#[derive(Debug, Clone, PartialEq, Eq)]
enum Purpose {
    /// One outbox record's submission.
    Submit(Submission),
    /// A server tried: what it offers is read, nothing is given to it.
    Probe,
}

/// A line the guard would not write: its verb, as far as it could be read
/// (`SMTP VRFY`), and why.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Refusal {
    pub verb: String,
    pub why: &'static str,
}

/// What the client writes next.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum Expect {
    Command,
    /// After `AUTH` answered `334`: one SASL response, skipped.
    Sasl,
    /// After `DATA` answered `354`: the message, up to its final dot.
    Message,
}

/// The command whose answer is awaited.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum Awaiting {
    /// `EHLO`; `true` until its answer's first line, which replaces what an
    /// earlier `EHLO` was told.
    Ehlo(bool),
    StartTls,
    Auth,
    Mail,
    Rcpt,
    Data,
    Dot,
    Other,
}

/// Where the connection's TLS is.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum Tls {
    /// In clear (587, before `STARTTLS`).
    Plain,
    /// `STARTTLS` written, its answer not yet read.
    Asked,
    /// `STARTTLS` answered `220`: nothing more in clear, either way, until
    /// the handshake.
    Granted,
    /// Up: from the first byte (465), or after `STARTTLS`.
    Up,
}

/// How far the transaction went.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum Mail {
    NotYet,
    Written,
    Accepted,
    /// Refused, or its message done: no second one on this session.
    Over,
}

/// The guard of one SMTP connection.
#[derive(Debug)]
pub struct Guard {
    wire: Wire,
    purpose: Purpose,
    tls: Tls,
    /// The server sent bytes in clear after its `220` to `STARTTLS`.
    slipped_in: bool,
    expect: Expect,
    awaiting: Option<Awaiting>,
    /// The client's line being written, then the message's.
    line: Vec<u8>,
    /// The server's line being read.
    answer: Vec<u8>,
    mail: Mail,
    /// The record's recipients written so far.
    written: Vec<bool>,
    accepted: u32,
    data: bool,
    /// The message as written (dot-stuffed), held until its final dot.
    held: Vec<u8>,
    /// The same, its stuffing undone: what is hashed.
    content: Vec<u8>,
    /// The final dot was let through: the server may have the message.
    dot: bool,
    /// What the last `EHLO`'s answer offered: `SIZE`, `STARTTLS`, `AUTH`'s
    /// mechanisms (in capitals).
    size: Option<u64>,
    starttls: bool,
    mechanisms: Vec<String>,
    refused: Option<Refusal>,
}

impl Guard {
    /// The guard of a connection opened for `record`, counting in `wire`;
    /// `tls` when TLS is up from the first byte, else it comes by
    /// `STARTTLS` ([`Guard::tls_up`]).
    pub fn new(wire: Wire, record: Submission, tls: bool) -> Guard {
        Guard::of(wire, Purpose::Submit(record), tls)
    }

    /// The guard of a probe: what the server offers is read, and nothing
    /// is given to it, no `AUTH`, no transaction.
    pub fn probing(wire: Wire, tls: bool) -> Guard {
        Guard::of(wire, Purpose::Probe, tls)
    }

    fn of(wire: Wire, purpose: Purpose, tls: bool) -> Guard {
        let written = match &purpose {
            Purpose::Submit(record) => vec![false; record.recipients.len()],
            Purpose::Probe => Vec::new(),
        };
        Guard {
            wire,
            purpose,
            tls: if tls { Tls::Up } else { Tls::Plain },
            slipped_in: false,
            expect: Expect::Command,
            awaiting: None,
            line: Vec::new(),
            answer: Vec::new(),
            mail: Mail::NotYet,
            written,
            accepted: 0,
            data: false,
            held: Vec::new(),
            content: Vec::new(),
            dot: false,
            size: None,
            starttls: false,
            mechanisms: Vec::new(),
            refused: None,
        }
    }

    /// Whether, and why, this connection refused a line.
    pub fn refusal(&self) -> Option<&Refusal> {
        self.refused.as_ref()
    }

    /// Whether the last `EHLO`'s answer offered `STARTTLS`.
    pub fn offers_starttls(&self) -> bool {
        self.starttls
    }

    /// Whether the last `EHLO`'s answer offered `AUTH` by `mechanism`
    /// (`PLAIN`, `XOAUTH2`).
    pub fn offers_auth(&self, mechanism: &str) -> bool {
        self.mechanisms
            .iter()
            .any(|m| m.eq_ignore_ascii_case(mechanism))
    }

    /// The handshake after `STARTTLS` may begin: its `220` read, and
    /// nothing in clear after it. Whether TLS is up now; once refused, the
    /// connection is done.
    pub fn tls_up(&mut self) -> bool {
        if self.tls != Tls::Granted || self.slipped_in || self.refused.is_some() {
            return false;
        }
        self.tls = Tls::Up;
        // What the server offered in clear is not to be trusted: the next
        // `EHLO`'s answer says it again.
        self.size = None;
        self.starttls = false;
        self.mechanisms.clear();
        true
    }

    /// Whether the message's final dot was let through: from then on the
    /// server may have it, whatever comes next (SYNC-20).
    pub fn dot_written(&self) -> bool {
        self.dot
    }

    /// The `SIZE` the server announced in its answer to `EHLO`.
    pub fn size(&self) -> Option<u64> {
        self.size
    }

    /// Takes `bytes` the client writes, and gives back those that may go to
    /// the server now. A line not yet ended, and the message until its
    /// final dot, wait for the rest.
    pub fn write(&mut self, bytes: &[u8]) -> Result<Vec<u8>, Refusal> {
        if let Some(refusal) = &self.refused {
            return Err(refusal.clone());
        }
        let mut out = Vec::new();
        for &b in bytes {
            self.line.push(b);
            if b != b'\n' {
                if self.line.len() > MAX_LINE {
                    let verb = self.verb_now();
                    return Err(self.refuse(verb, "a line too long"));
                }
                continue;
            }
            let line = std::mem::take(&mut self.line);
            let done = match self.expect {
                Expect::Message => self.message_line(&line, &mut out),
                Expect::Sasl => self.sasl(&line).map(|()| out.extend_from_slice(&line)),
                Expect::Command => self.command(&line).map(|()| out.extend_from_slice(&line)),
            };
            if let Err((verb, why)) = done {
                return Err(self.refuse(verb, why));
            }
        }
        Ok(out)
    }

    /// Takes `bytes` the server sent: each whole answer tells what the
    /// command before it did.
    pub fn read(&mut self, bytes: &[u8]) {
        for &b in bytes {
            if self.tls == Tls::Granted {
                // In clear after the go-ahead: not the server's to send.
                self.slipped_in = true;
                return;
            }
            if self.answer.len() < MAX_LINE {
                self.answer.push(b);
            }
            if b != b'\n' {
                continue;
            }
            let line = std::mem::take(&mut self.answer);
            self.answered(&line);
        }
    }

    fn refuse(&mut self, verb: String, why: &'static str) -> Refusal {
        self.wire.refused(&verb);
        let refusal = Refusal { verb, why };
        self.refused = Some(refusal.clone());
        refusal
    }

    fn verb_now(&self) -> String {
        match self.expect {
            Expect::Message => "SMTP MESSAGE".to_owned(),
            Expect::Sasl => "SMTP AUTH".to_owned(),
            Expect::Command => verb_of(&self.line),
        }
    }

    /// One command line, with its end.
    fn command(&mut self, line: &[u8]) -> Result<(), (String, &'static str)> {
        let verb = verb_of(line);
        let refuse = |why| Err((verb.clone(), why));
        if self.tls == Tls::Granted {
            // Between STARTTLS's go-ahead and the handshake.
            return refuse("a line in clear after STARTTLS");
        }
        let Some(text) = line.strip_suffix(b"\r\n") else {
            return refuse("a line without its CRLF");
        };
        if text.iter().any(|b| !(b' '..=b'~').contains(b)) {
            return refuse("a line with a byte no command of ours holds");
        }
        let text = String::from_utf8_lossy(text);
        let (word, args) = text.split_once(' ').unwrap_or((&text, ""));
        let tls = self.tls == Tls::Up;
        let awaiting = match word.to_ascii_uppercase().as_str() {
            "EHLO" if !args.is_empty() && !args.contains(' ') => Awaiting::Ehlo(true),
            "STARTTLS" if args.is_empty() => {
                if self.tls != Tls::Plain || self.awaiting.is_some() {
                    return refuse("a STARTTLS once TLS is up or asked for");
                }
                self.tls = Tls::Asked;
                Awaiting::StartTls
            }
            "NOOP" | "RSET" | "QUIT" if args.is_empty() => Awaiting::Other,
            "AUTH" => {
                if self.purpose == Purpose::Probe {
                    return refuse("an AUTH on a probe");
                }
                if !tls {
                    return refuse("AUTH before TLS");
                }
                let (mechanism, initial) = args.split_once(' ').unwrap_or((args, ""));
                let base64 = initial
                    .bytes()
                    .all(|b| b.is_ascii_alphanumeric() || b"+/=".contains(&b));
                if !["XOAUTH2", "PLAIN"].contains(&mechanism.to_ascii_uppercase().as_str())
                    || !base64
                {
                    return refuse("an AUTH of another mechanism");
                }
                Awaiting::Auth
            }
            "MAIL" => {
                let record = self.transaction_step(&verb)?;
                if self.mail != Mail::NotYet {
                    return refuse("a second MAIL on one session");
                }
                let (from, parameters) =
                    path(args, "FROM:").ok_or((verb.clone(), "an unreadable MAIL"))?;
                if from != record.from {
                    return refuse("a MAIL FROM other than the record's");
                }
                let size = format!("SIZE={}", record.size);
                if !(parameters.is_empty() || parameters.eq_ignore_ascii_case(&size)) {
                    return refuse("a MAIL with parameters other than the record's SIZE");
                }
                self.mail = Mail::Written;
                Awaiting::Mail
            }
            "RCPT" => {
                let record = self.transaction_step(&verb)?;
                if self.mail != Mail::Accepted || self.data {
                    return refuse("a RCPT outside its transaction");
                }
                let (to, parameters) =
                    path(args, "TO:").ok_or((verb.clone(), "an unreadable RCPT"))?;
                if !parameters.is_empty() {
                    return refuse("a RCPT with parameters");
                }
                let unwritten = record
                    .recipients
                    .iter()
                    .zip(&self.written)
                    .position(|(r, written)| *r == to && !written);
                let Some(i) = unwritten else {
                    return refuse("a RCPT TO not among the record's, or twice");
                };
                if let Some(written) = self.written.get_mut(i) {
                    *written = true;
                }
                Awaiting::Rcpt
            }
            "DATA" if args.is_empty() => {
                self.transaction_step(&verb)?;
                if self.mail != Mail::Accepted || self.accepted == 0 || self.data {
                    return refuse("a DATA before an accepted RCPT, or twice");
                }
                self.data = true;
                Awaiting::Data
            }
            _ => return refuse("a verb Hocus Owl never sends"),
        };
        if !tls
            && !matches!(
                awaiting,
                Awaiting::Ehlo(_) | Awaiting::StartTls | Awaiting::Other
            )
        {
            return refuse("a transaction before TLS");
        }
        self.awaiting = Some(awaiting);
        self.wire.sent(&verb);
        Ok(())
    }

    /// `MAIL`, `RCPT` and `DATA` wait for the answer before them, and for
    /// TLS, on a submission only: its record.
    fn transaction_step(&self, verb: &str) -> Result<&Submission, (String, &'static str)> {
        let Purpose::Submit(record) = &self.purpose else {
            return Err((verb.to_owned(), "a transaction on a probe"));
        };
        if self.tls != Tls::Up {
            return Err((verb.to_owned(), "a transaction before TLS"));
        }
        if self.awaiting.is_some() {
            return Err((verb.to_owned(), "a command before the last one's answer"));
        }
        Ok(record)
    }

    /// The client's answer to a `334`: base64 or nothing, never logged.
    fn sasl(&mut self, line: &[u8]) -> Result<(), (String, &'static str)> {
        let text = line.strip_suffix(b"\r\n").unwrap_or(line);
        let base64 = text
            .iter()
            .all(|&b| b.is_ascii_alphanumeric() || b"+/=".contains(&b));
        if !base64 && text != b"*" {
            return Err(("SMTP AUTH".to_owned(), "not a SASL response"));
        }
        self.expect = Expect::Command;
        self.awaiting = Some(Awaiting::Auth);
        Ok(())
    }

    /// One line of the message: held, its stuffing undone into what is
    /// hashed; at the final dot, all of it let through, or nothing.
    fn message_line(
        &mut self,
        line: &[u8],
        out: &mut Vec<u8>,
    ) -> Result<(), (String, &'static str)> {
        let refuse = |why| Err(("SMTP MESSAGE".to_owned(), why));
        // Only after `DATA`, which a probe never writes.
        let Purpose::Submit(record) = &self.purpose else {
            return refuse("a message on a probe");
        };
        let size = record.size;
        if line == b".\r\n" {
            if !self.is_the_record() {
                return refuse("bytes other than the record's");
            }
            out.append(&mut self.held);
            out.extend_from_slice(line);
            self.content = Vec::new();
            self.dot = true;
            self.expect = Expect::Command;
            self.awaiting = Some(Awaiting::Dot);
            self.wire.sent("SMTP MESSAGE");
            return Ok(());
        }
        let unstuffed = line.strip_prefix(b".").unwrap_or(line);
        // The terminator's CRLF ends a message that had none.
        if (self.content.len() + unstuffed.len()) as u64 > size + 2 {
            return refuse("a message longer than the record's");
        }
        self.held.extend_from_slice(line);
        self.content.extend_from_slice(unstuffed);
        Ok(())
    }

    /// The message is the record's: its bytes, or its bytes and the CRLF
    /// the final dot's line adds to a message that did not end with one.
    fn is_the_record(&self) -> bool {
        let Purpose::Submit(record) = &self.purpose else {
            return false;
        };
        let hash = |bytes: &[u8]| BlobHash(Sha256::digest(bytes).into());
        let content = &self.content[..];
        let size = record.size;
        // The record's bytes, and the line end the DATA's end may add.
        let before_end = content.len().checked_sub(2).and_then(|n| content.get(..n));
        (content.len() as u64 == size && hash(content) == record.blob)
            || (content.len() as u64 == size + 2
                && before_end
                    .is_some_and(|body| !body.ends_with(b"\r\n") && hash(body) == record.blob))
    }

    /// One line of the server's answer.
    fn answered(&mut self, line: &[u8]) {
        let text = String::from_utf8_lossy(line);
        let text = text.trim_end();
        let Some(code) = text.get(..3).and_then(|c| c.parse::<u16>().ok()) else {
            return;
        };
        let more = text.as_bytes().get(3) == Some(&b'-');
        match self.awaiting {
            // The first line names the server: what it offers follows.
            Some(Awaiting::Ehlo(true)) => {
                self.size = None;
                self.starttls = false;
                self.mechanisms.clear();
                self.awaiting = Some(Awaiting::Ehlo(false));
            }
            Some(Awaiting::Ehlo(false)) => self.offered(text.get(4..).unwrap_or("")),
            _ => {}
        }
        if more {
            return;
        }
        let Some(awaiting) = self.awaiting.take() else {
            // The greeting.
            return;
        };
        let positive = (200..300).contains(&code);
        match awaiting {
            Awaiting::StartTls => {
                self.tls = if code == 220 {
                    Tls::Granted
                } else {
                    Tls::Plain
                };
            }
            Awaiting::Auth if code == 334 => self.expect = Expect::Sasl,
            Awaiting::Mail => self.mail = if positive { Mail::Accepted } else { Mail::Over },
            Awaiting::Rcpt if positive => self.accepted += 1,
            Awaiting::Data if code == 354 => self.expect = Expect::Message,
            Awaiting::Dot => self.mail = Mail::Over,
            _ => {}
        }
    }

    /// One keyword of an `EHLO`'s answer: `SIZE 35882577`, `STARTTLS`,
    /// `AUTH PLAIN XOAUTH2` (or the older `AUTH=PLAIN`).
    fn offered(&mut self, keyword: &str) {
        let mut words = keyword.split_ascii_whitespace();
        let Some(first) = words.next() else { return };
        let (name, inline) = match first.split_once('=') {
            Some((name, value)) => (name, Some(value)),
            None => (first, None),
        };
        match name.to_ascii_uppercase().as_str() {
            "SIZE" => {
                if let Some(size) = words.next().and_then(|n| n.parse().ok()) {
                    self.size = Some(size);
                }
            }
            "STARTTLS" => self.starttls = true,
            "AUTH" => self.mechanisms.extend(
                inline
                    .into_iter()
                    .chain(words)
                    .filter(|m| !m.is_empty())
                    .map(str::to_ascii_uppercase),
            ),
            _ => {}
        }
    }
}

/// `<address>` after `FROM:` or `TO:`, and the parameters after it.
fn path<'a>(args: &'a str, what: &str) -> Option<(&'a str, &'a str)> {
    let head = args.get(..what.len())?;
    if !head.eq_ignore_ascii_case(what) {
        return None;
    }
    let (address, after) = args[what.len()..].strip_prefix('<')?.split_once('>')?;
    let parameters = match after {
        "" => "",
        after => after.strip_prefix(' ')?,
    };
    Some((address, parameters))
}

/// The verb of a line, for counts and logs: `SMTP ` and its first word's
/// letters only, so no argument can leak.
fn verb_of(line: &[u8]) -> String {
    let word: String = line
        .iter()
        .take_while(|&&b| b != b' ' && b != b'\r' && b != b'\n')
        .filter(|b| b.is_ascii_alphanumeric())
        .take(12)
        .map(|&b| char::from(b.to_ascii_uppercase()))
        .collect();
    if word.is_empty() {
        "SMTP ?".to_owned()
    } else {
        format!("SMTP {word}")
    }
}
