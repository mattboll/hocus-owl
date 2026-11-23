//! The wire guard (copy.md section 3, the second wall): every byte the
//! client writes goes through it, in every build. It reads each command
//! line (its tag, its verb, `UID`'s verb, a fetch's items), skips literals
//! and SASL lines, and lets through only the verbs that change nothing on a
//! server. A refused line is never written, and nothing after it: the
//! connection is done.
//!
//! A gesture connection's guard ([`Guard::gestures`], triage.md section 12)
//! lets through, besides, the few changing commands a gesture sends, read
//! argument by argument ([`Rules`]); the copy's connection keeps the
//! read-only one.

use std::collections::BTreeMap;
use std::sync::{Arc, Mutex, MutexGuard};

mod gestures;

pub use gestures::Rules;
pub(crate) use gestures::is_day;

/// A line longer than this, still without its end, is refused: no command
/// of ours comes near it, and a guard must not buffer without bound.
const MAX_LINE: usize = 1 << 20;

/// The verbs a read-only session may send (copy.md section 3).
const ALLOWED: [&str; 13] = [
    "CAPABILITY",
    "ID",
    "ENABLE",
    "AUTHENTICATE",
    "LOGIN",
    "LIST",
    "STATUS",
    "EXAMINE",
    "UNSELECT",
    "NOOP",
    "IDLE",
    "GETQUOTAROOT",
    "LOGOUT",
];

/// The verbs sent and refused, by connection and across them: what
/// `hocus-owl status --wire` shows. Clones share the same counts.
#[derive(Debug, Clone, Default)]
pub struct Wire(Arc<Mutex<WireCounts>>);

/// What went over the wire so far. Verbs only: never an argument.
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct WireCounts {
    /// Command lines written, by verb (`UID FETCH`, `EXAMINE`…).
    pub sent: BTreeMap<String, u64>,
    /// Command lines refused, by verb, as far as it could be read.
    pub refused: BTreeMap<String, u64>,
    /// Bytes read from servers.
    pub received: u64,
    /// Connections open now, and the most open at once (SYNC-51: two per
    /// account at most).
    pub open: u64,
    pub most_open: u64,
    /// When a server last sent anything, UTC seconds: for people ("checked
    /// at 9:41"), never for timing.
    pub last_received: Option<i64>,
}

impl Wire {
    pub fn counts(&self) -> WireCounts {
        self.lock().clone()
    }

    fn lock(&self) -> MutexGuard<'_, WireCounts> {
        // A panic elsewhere while counting leaves counts still worth reading.
        self.0.lock().unwrap_or_else(|e| e.into_inner())
    }

    fn sent(&self, verb: &str) {
        *self.lock().sent.entry(verb.to_owned()).or_default() += 1;
    }

    fn refused(&self, verb: &str) {
        *self.lock().refused.entry(verb.to_owned()).or_default() += 1;
    }

    pub(crate) fn opened(&self) {
        let mut counts = self.lock();
        counts.open += 1;
        counts.most_open = counts.most_open.max(counts.open);
    }

    pub(crate) fn closed(&self) {
        let mut counts = self.lock();
        counts.open = counts.open.saturating_sub(1);
    }

    pub(crate) fn received(&self, bytes: usize) {
        let now = std::time::SystemTime::now()
            .duration_since(std::time::UNIX_EPOCH)
            .map_or(0, |d| d.as_secs() as i64);
        let mut counts = self.lock();
        counts.received += bytes as u64;
        counts.last_received = Some(now);
    }
}

/// A line the guard would not write: its verb, as far as it could be
/// read, and why.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Refusal {
    pub verb: String,
    pub why: &'static str,
}

/// What the guard expects next from the client.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum Expect {
    /// A tagged command line.
    Command,
    /// After `AUTHENTICATE`: SASL responses (base64, no space), until a
    /// command line comes again.
    Sasl,
    /// After `IDLE`: `DONE`, or a command line.
    Done,
    /// The bytes of a literal, then the rest of the same command.
    Literal { left: u64 },
    /// The rest of a command, after one of its literals.
    Continuation,
}

/// The guard of one connection.
#[derive(Debug)]
pub struct Guard {
    wire: Wire,
    expect: Expect,
    line: Vec<u8>,
    /// Once refused, nothing more is written.
    refused: Option<Refusal>,
    /// A gesture connection's: `None` on a read-only one.
    gestures: Option<gestures::State>,
}

impl Guard {
    /// A read-only connection's guard (copy.md section 3).
    pub fn new(wire: Wire) -> Guard {
        Guard {
            wire,
            expect: Expect::Command,
            line: Vec::new(),
            refused: None,
            gestures: None,
        }
    }

    /// A gesture connection's guard: the read-only verbs, and the changing
    /// commands its [`Rules`] allow once they are set.
    pub fn gestures(wire: Wire) -> Guard {
        Guard {
            gestures: Some(gestures::State::default()),
            ..Guard::new(wire)
        }
    }

    /// Sets a gesture guard's rules, once: `false` on a read-only guard, or
    /// when they were set already.
    pub fn set_rules(&mut self, rules: Rules) -> bool {
        self.gestures
            .as_mut()
            .is_some_and(|gestures| gestures.set_rules(rules))
    }

    /// A Plus tard label hocus-owl created since the rules were set: one
    /// `DELETE` may remove.
    pub(crate) fn own(&mut self, wire_name: &str) {
        if let Some(gestures) = &mut self.gestures {
            gestures.own(wire_name);
        }
    }

    /// Whether, and why, this connection refused a line.
    pub fn refusal(&self) -> Option<&Refusal> {
        self.refused.as_ref()
    }

    /// Takes `bytes` the client writes, and gives back those that may go to
    /// the server now: whole lines checked, and literals' bytes. A line not
    /// yet ended waits for the rest.
    pub fn write(&mut self, bytes: &[u8]) -> Result<Vec<u8>, Refusal> {
        if let Some(refusal) = &self.refused {
            return Err(refusal.clone());
        }
        let mut out = Vec::with_capacity(bytes.len());
        let mut rest = bytes;
        while !rest.is_empty() {
            if let Expect::Literal { left } = self.expect {
                let n = rest.len().min(usize::try_from(left).unwrap_or(usize::MAX));
                out.extend_from_slice(&rest[..n]);
                rest = &rest[n..];
                let left = left - n as u64;
                self.expect = if left == 0 {
                    Expect::Continuation
                } else {
                    Expect::Literal { left }
                };
                continue;
            }
            match rest.iter().position(|&b| b == b'\n') {
                Some(end) => {
                    self.line.extend_from_slice(&rest[..=end]);
                    rest = &rest[end + 1..];
                    let line = std::mem::take(&mut self.line);
                    match self.line_done(&line) {
                        Ok(()) => out.extend_from_slice(&line),
                        Err(refusal) => return Err(self.refuse(refusal)),
                    }
                }
                None => {
                    self.line.extend_from_slice(rest);
                    rest = &[];
                    if self.line.len() > MAX_LINE {
                        let verb = verb_of(&self.line);
                        return Err(self.refuse(Refusal {
                            verb,
                            why: "a line too long",
                        }));
                    }
                }
            }
        }
        Ok(out)
    }

    fn refuse(&mut self, refusal: Refusal) -> Refusal {
        self.wire.refused(&refusal.verb);
        self.refused = Some(refusal.clone());
        refusal
    }

    /// Checks one whole line (its end included) and moves to what comes
    /// next.
    fn line_done(&mut self, line: &[u8]) -> Result<(), Refusal> {
        let text = strip_end(line);
        match self.expect {
            Expect::Continuation => {
                // Only commands whose arguments need no reading carry
                // literals (`check`; never a changing one), so the rest is
                // skipped like them.
                self.expect = after_literal(text, Expect::Command)?;
                Ok(())
            }
            Expect::Sasl if !text.contains(&b' ') => {
                if text.iter().all(|&b| is_base64(b)) || text == b"*" {
                    Ok(())
                } else {
                    Err(Refusal {
                        verb: "?".to_owned(),
                        why: "not a SASL response",
                    })
                }
            }
            Expect::Done if text.eq_ignore_ascii_case(b"DONE") => {
                self.wire.sent("DONE");
                self.expect = Expect::Command;
                Ok(())
            }
            _ => {
                let verb = match &mut self.gestures {
                    None => check(text)?,
                    Some(gestures) => gestures.check(text)?,
                };
                let next = match verb.as_str() {
                    "AUTHENTICATE" => Expect::Sasl,
                    "IDLE" => Expect::Done,
                    _ => Expect::Command,
                };
                self.expect = after_literal(text, next)?;
                self.wire.sent(&verb);
                Ok(())
            }
        }
    }
}

/// What follows a line: a literal it announces, or `next`.
fn after_literal(text: &[u8], next: Expect) -> Result<Expect, Refusal> {
    match literal(text) {
        None => Ok(next),
        Some(Literal::Synchronising(n)) => Ok(if n == 0 {
            Expect::Continuation
        } else {
            Expect::Literal { left: n }
        }),
        // Whether the server takes its bytes as data depends on its
        // capabilities (LITERAL+, LITERAL-): one it refuses would read them
        // as commands. We never send one.
        Some(Literal::NonSynchronising) => Err(Refusal {
            verb: verb_of(text),
            why: "a non-synchronising literal",
        }),
    }
}

enum Literal {
    Synchronising(u64),
    NonSynchronising,
}

/// The literal a line announces at its end: `{12}`, `{12+}`, `~{12}`.
fn literal(text: &[u8]) -> Option<Literal> {
    let body = text.strip_suffix(b"}")?;
    let open = body.iter().rposition(|&b| b == b'{')?;
    let inside = &body[open + 1..];
    let (digits, plus) = match inside.strip_suffix(b"+") {
        Some(d) => (d, true),
        None => (inside, false),
    };
    if digits.is_empty() || !digits.iter().all(u8::is_ascii_digit) {
        return None;
    }
    if plus {
        return Some(Literal::NonSynchronising);
    }
    // Too many digits for a length is no literal we would send.
    let n = std::str::from_utf8(digits).ok()?.parse().ok()?;
    Some(Literal::Synchronising(n))
}

/// Reads a command line and gives its verb, or why it may not go.
fn check(text: &[u8]) -> Result<String, Refusal> {
    let refuse = |why| {
        Err(Refusal {
            verb: verb_of(text),
            why,
        })
    };
    let Some((tag, rest)) = split_word(text) else {
        return refuse("not a command");
    };
    if tag.is_empty() || !tag.iter().all(|&b| is_tag_char(b)) {
        return refuse("not a command");
    }
    let (verb, args) = split_word(rest).unwrap_or((rest, &[]));
    let verb = String::from_utf8_lossy(verb).to_ascii_uppercase();
    if verb == "UID" {
        let (sub, args) = split_word(args).unwrap_or((args, &[]));
        let sub = String::from_utf8_lossy(sub).to_ascii_uppercase();
        return match sub.as_str() {
            "FETCH" => {
                if literal(text).is_some() {
                    return refuse("a literal in a fetch");
                }
                match fetch_arguments(args) {
                    Ok(()) => Ok("UID FETCH".to_owned()),
                    Err(why) => refuse(why),
                }
            }
            "SEARCH" => Ok("UID SEARCH".to_owned()),
            _ => refuse("a changing verb"),
        };
    }
    if ALLOWED.contains(&verb.as_str()) {
        Ok(verb)
    } else {
        refuse("a changing verb")
    }
}

/// `UID FETCH`'s arguments: a UID set, the items, and the modifiers
/// `CHANGEDSINCE` and `VANISHED` (RFC 7162).
fn fetch_arguments(args: &[u8]) -> Result<(), &'static str> {
    let Some((set, rest)) = split_word(args) else {
        return Err("a fetch without items");
    };
    if set.is_empty()
        || !set
            .iter()
            .all(|&b| b.is_ascii_digit() || b":,*".contains(&b))
    {
        return Err("a fetch without a UID set");
    }
    let mut cursor = Cursor { text: rest, at: 0 };
    if cursor.peek() == Some(b'(') {
        cursor.at += 1;
        loop {
            match cursor.peek() {
                Some(b')') => {
                    cursor.at += 1;
                    break;
                }
                Some(b' ') => cursor.at += 1,
                Some(_) => fetch_item(&mut cursor)?,
                None => return Err("a fetch's items not closed"),
            }
        }
    } else {
        fetch_item(&mut cursor)?;
    }
    if cursor.peek().is_none() {
        return Ok(());
    }
    // The modifiers, in a list of their own.
    let modifiers = cursor.rest();
    let inner = modifiers
        .strip_prefix(b" (")
        .and_then(|m| m.strip_suffix(b")"))
        .ok_or("a fetch with something after its items")?;
    let words: Vec<&[u8]> = inner.split(|&b| b == b' ').collect();
    let mut i = 0;
    while i < words.len() {
        let word = words[i].to_ascii_uppercase();
        match word.as_slice() {
            b"CHANGEDSINCE" => {
                let n = words.get(i + 1).ok_or("CHANGEDSINCE without a value")?;
                if n.is_empty() || !n.iter().all(u8::is_ascii_digit) {
                    return Err("CHANGEDSINCE without a value");
                }
                i += 2;
            }
            b"VANISHED" => i += 1,
            _ => return Err("an unknown fetch modifier"),
        }
    }
    Ok(())
}

struct Cursor<'a> {
    text: &'a [u8],
    at: usize,
}

impl Cursor<'_> {
    fn peek(&self) -> Option<u8> {
        self.text.get(self.at).copied()
    }

    fn rest(&self) -> &[u8] {
        &self.text[self.at..]
    }
}

/// One fetch item: a name, its `[section]` if any (spaces and parentheses
/// inside), its `<partial>` if any. Only items that leave `\Seen` as it is.
fn fetch_item(cursor: &mut Cursor<'_>) -> Result<(), &'static str> {
    let start = cursor.at;
    while let Some(b) = cursor.peek() {
        if b.is_ascii_alphanumeric() || b == b'.' || b == b'-' {
            cursor.at += 1;
        } else {
            break;
        }
    }
    let name = cursor.text[start..cursor.at].to_ascii_uppercase();
    let mut section = false;
    if cursor.peek() == Some(b'[') {
        section = true;
        let close = cursor.rest().iter().position(|&b| b == b']');
        let close = close.ok_or("a fetch section not closed")?;
        cursor.at += close + 1;
    }
    let mut partial = false;
    if cursor.peek() == Some(b'<') {
        partial = true;
        let close = cursor.rest().iter().position(|&b| b == b'>');
        let close = close.ok_or("a fetch partial not closed")?;
        cursor.at += close + 1;
    }
    match cursor.peek() {
        None | Some(b' ') | Some(b')') => {}
        Some(_) => return Err("an unreadable fetch item"),
    }
    let plain = !section && !partial;
    let allowed = match name.as_slice() {
        b"UID" | b"FLAGS" | b"INTERNALDATE" | b"RFC822.SIZE" | b"RFC822.HEADER" | b"ENVELOPE"
        | b"BODYSTRUCTURE" | b"MODSEQ" | b"X-GM-MSGID" | b"X-GM-THRID" | b"X-GM-LABELS"
        | b"FAST" | b"ALL" | b"FULL" => plain,
        // `BODY` alone is the structure; `BODY[…]` sets `\Seen`.
        b"BODY" => plain,
        b"BODY.PEEK" | b"BINARY.PEEK" => section,
        b"BINARY.SIZE" => section && !partial,
        _ => false,
    };
    if allowed {
        Ok(())
    } else {
        Err("a fetch item that sets \\Seen, or one we do not know")
    }
}

/// The verb of a line, as far as it reads, for counts and logs: letters,
/// digits and a few signs only, so no argument can leak.
fn verb_of(text: &[u8]) -> String {
    let text = strip_end(text);
    let Some((_, rest)) = split_word(text) else {
        return "?".to_owned();
    };
    let (verb, args) = split_word(rest).unwrap_or((rest, &[]));
    let mut verb = clean(verb);
    if verb == "UID" {
        let (sub, _) = split_word(args).unwrap_or((args, &[]));
        verb = format!("UID {}", clean(sub));
    }
    verb
}

fn clean(word: &[u8]) -> String {
    let word: String = word
        .iter()
        .filter(|b| b.is_ascii_alphanumeric() || b"-.=".contains(b))
        .take(24)
        .map(|&b| char::from(b.to_ascii_uppercase()))
        .collect();
    if word.is_empty() {
        "?".to_owned()
    } else {
        word
    }
}

fn split_word(text: &[u8]) -> Option<(&[u8], &[u8])> {
    let space = text.iter().position(|&b| b == b' ')?;
    Some((&text[..space], &text[space + 1..]))
}

fn strip_end(line: &[u8]) -> &[u8] {
    let line = line.strip_suffix(b"\n").unwrap_or(line);
    line.strip_suffix(b"\r").unwrap_or(line)
}

/// A tag: ASTRING-CHAR but `+`, and none of the response's own markers.
fn is_tag_char(b: u8) -> bool {
    b.is_ascii_graphic() && !b"(){%*\"\\+]".contains(&b)
}

fn is_base64(b: u8) -> bool {
    b.is_ascii_alphanumeric() || b"+/=".contains(&b)
}
