//! The gesture connection's half of the guard (triage.md section 12): on
//! top of Sprint 3's reading verbs, the few changing commands a gesture
//! sends, each read argument by argument against what the server and the
//! account allow. A form not named here is refused.
//!
//! Changing commands never carry a literal: ours quote every name, so a
//! literal there is not ours. One exception, writing.md section 12's
//! `APPEND`: a draft's version to `\Drafts` with `(\Draft \Seen)`, or a
//! sent message's copy to a plain server's Sent with `(\Seen)`, as its one
//! literal, of at most the server's limit.

use std::collections::BTreeSet;

use super::{Refusal, literal, split_word, verb_of};

/// What a gesture connection may change, known once its server answered
/// `CAPABILITY` and `LIST`. Names are on the wire: in modified UTF-7, or
/// in UTF-8 once UTF8=ACCEPT is enabled.
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct Rules {
    /// `X-GM-EXT-1`: labels by `X-GM-LABELS`, never `\Deleted`; `DELETE` of
    /// an empty Plus tard label.
    pub gmail: bool,
    /// The server's `MOVE`. Without it (and on a plain server only), a move
    /// is a copy, then `\Deleted` and `UID EXPUNGE` of exactly the same UIDs.
    pub moves: bool,
    /// UIDPLUS: `UID EXPUNGE` and `COPYUID`.
    pub uidplus: bool,
    /// Where `UID MOVE` and `UID COPY` may go besides INBOX and Plus tard:
    /// `\All`, `\Trash`, `\Archive`, the archive folder.
    pub destinations: BTreeSet<String>,
    /// The special-use mailboxes but INBOX (`\Trash`, `\Junk`, `\All`…): a
    /// label of one of their names would move mail there.
    pub special: BTreeSet<String>,
    /// Plus tard's roots with the server's delimiter (`Plus tard/`): a name
    /// of one of them followed by a day (`2026-12-03`) is Plus tard's.
    pub later: Vec<String>,
    /// Names besides Plus tard's that `CREATE` may make: the archive folder,
    /// the mark's label.
    pub creatable: BTreeSet<String>,
    /// The Plus tard labels hocus-owl created: the only names `DELETE` may
    /// remove.
    pub created: BTreeSet<String>,
    /// The `\Trash` mailboxes.
    pub trash: BTreeSet<String>,
    /// The `\Junk` mailboxes (spam.md, section 7): mail goes there from
    /// anywhere but the Trash, and out of one only to INBOX, `\All`, or on
    /// a plain server where a gesture took it from (`returns`); never a
    /// `STORE` in one, never a copy to or from one.
    pub junk: BTreeSet<String>,
    /// Gmail's `\All`.
    pub all: BTreeSet<String>,
    /// A plain server's mailboxes mail may go back to out of the Trash,
    /// besides the destinations: the user's folders, `\Sent`, `\Archive`
    /// (what a Trash gesture took it from). Only from a `\Trash` selected.
    pub returns: BTreeSet<String>,
    /// The one mailbox `APPEND` may go to: a plain server's Sent, when the
    /// account appends its own copy of what it sends (`ClientSaves`). Never
    /// on Gmail, which files its own.
    pub sent: Option<String>,
    /// The `\Drafts` mailbox a draft's version may be appended to: set
    /// only where drafts go on the server (a `\Drafts` and a `\Trash`
    /// announced, UIDPLUS; writing.md section 4).
    pub drafts: Option<String>,
    /// The largest message `APPEND` may carry: the server's `APPENDLIMIT`,
    /// else 35 MB.
    pub append_limit: u64,
}

/// What `APPEND` may carry when the server names no limit (writing.md
/// section 12).
pub const APPEND_LIMIT: u64 = 35 * 1024 * 1024;

impl Rules {
    /// The day a Plus tard name holds (`2026-12-03`), if it is one.
    pub fn later_day<'n>(&self, name: &'n str) -> Option<&'n str> {
        self.later.iter().find_map(|root| {
            let day = name.strip_prefix(root.as_str())?;
            is_day(day).then_some(day)
        })
    }

    /// Whether a move or a copy from `selected` may go to `name`.
    fn is_destination(&self, selected: Option<&str>, name: &str) -> bool {
        let from = |set: &BTreeSet<String>| selected.is_some_and(|s| set.contains(s));
        if from(&self.junk) {
            return name.eq_ignore_ascii_case("INBOX")
                || self.all.contains(name)
                || (!self.gmail && self.returns.contains(name));
        }
        if self.junk.contains(name) {
            return selected.is_some() && !from(&self.trash);
        }
        name.eq_ignore_ascii_case("INBOX")
            || self.destinations.contains(name)
            || self.later_day(name).is_some()
            || (selected.is_some_and(|s| self.trash.contains(s)) && self.returns.contains(name))
    }
}

/// `YYYY-MM-DD`, a real month and a day it could have.
pub(crate) fn is_day(text: &str) -> bool {
    let b = text.as_bytes();
    if !matches!(b, [_, _, _, _, b'-', _, _, b'-', _, _]) {
        return false;
    }
    let digits = |r: std::ops::Range<usize>| -> Option<u32> {
        let part = &text[r];
        part.bytes()
            .all(|c| c.is_ascii_digit())
            .then(|| part.parse().ok())
            .flatten()
    };
    match (digits(0..4), digits(5..7), digits(8..10)) {
        (Some(_), Some(month), Some(day)) => (1..=12).contains(&month) && (1..=31).contains(&day),
        _ => false,
    }
}

/// One gesture connection's state, beside the guard's.
#[derive(Debug, Default)]
pub(super) struct State {
    /// `None` until the server is known: every changing command refused.
    rules: Option<Rules>,
    /// The name the line just before asked `STATUS` of: a `DELETE` comes
    /// right after its `STATUS`.
    status: Option<String>,
    /// The UIDs a `+FLAGS (\Deleted)` just marked: the next line expunges
    /// exactly them, or takes the mark back.
    deleted: Option<String>,
    /// The mailbox the last `SELECT` opened, until `UNSELECT` or `EXAMINE`:
    /// mail goes back to where a Trash gesture took it from only out of the
    /// Trash.
    selected: Option<String>,
    /// An `APPEND`'s literal is under way: the command ends with it.
    appending: bool,
}

impl State {
    /// Sets the rules, once.
    pub(super) fn set_rules(&mut self, rules: Rules) -> bool {
        if self.rules.is_some() {
            return false;
        }
        self.rules = Some(rules);
        true
    }

    /// `APPEND` may go to `wire`, a plain server's Sent, from now on;
    /// `None`: to nowhere again. Whether the rules took it.
    pub(super) fn sent(&mut self, wire: Option<&str>) -> bool {
        match &mut self.rules {
            Some(rules) if !rules.gmail || wire.is_none() => {
                rules.sent = wire.map(str::to_owned);
                true
            }
            _ => false,
        }
    }

    /// The literal of the `APPEND` just written ended: what follows must
    /// end the command. Taken.
    pub(super) fn take_appending(&mut self) -> bool {
        std::mem::take(&mut self.appending)
    }

    /// A Plus tard label hocus-owl created since the rules were set.
    pub(super) fn own(&mut self, name: &str) {
        if let Some(rules) = &mut self.rules
            && rules.later_day(name).is_some()
        {
            rules.created.insert(name.to_owned());
        }
    }

    /// Checks one command line: its verb, or why it may not go.
    pub(super) fn check(&mut self, text: &[u8]) -> Result<String, Refusal> {
        let status = self.status.take();
        if let Some(uids) = self.deleted.take() {
            return self.end_of_move(text, &uids);
        }
        let read = match super::check(text) {
            Ok(verb) => {
                if verb == "STATUS" {
                    self.status = status_name(text);
                }
                if matches!(verb.as_str(), "UNSELECT" | "EXAMINE") {
                    self.selected = None;
                }
                return Ok(verb);
            }
            Err(refusal) => refusal,
        };
        let Some(command) = Command::read(text) else {
            return Err(read);
        };
        if !command.changing() {
            return Err(read);
        }
        let refuse = |why| Refusal {
            verb: verb_of(text),
            why,
        };
        let Some(rules) = &self.rules else {
            return Err(refuse("a changing command before the server is known"));
        };
        if command.verb == "APPEND" {
            append(rules, command.args, text).map_err(refuse)?;
            self.appending = true;
            return Ok(command.verb);
        }
        if literal(text).is_some() {
            return Err(refuse("a literal in a changing command"));
        }
        let mut args = Args(command.args);
        let selected = self.selected.as_deref();
        let mut opened = None;
        match command.verb.as_str() {
            "SELECT" => {
                let name = args.name().ok_or(refuse("an unreadable mailbox"))?;
                if !args.done() && !args.rest_is(b"(CONDSTORE)") {
                    return Err(refuse("a SELECT with other parameters"));
                }
                opened = Some(name);
            }
            "CREATE" => {
                let name = args.name().ok_or(refuse("an unreadable mailbox"))?;
                if !args.done() {
                    return Err(refuse("a CREATE with parameters"));
                }
                if !rules.creatable.contains(&name) && rules.later_day(&name).is_none() {
                    return Err(refuse("a CREATE of a name Hocus Owl does not own"));
                }
            }
            "DELETE" => {
                let name = args.name().ok_or(refuse("an unreadable mailbox"))?;
                if !args.done() {
                    return Err(refuse("a DELETE with parameters"));
                }
                if !rules.gmail {
                    return Err(refuse("a DELETE on a plain server, where it deletes mail"));
                }
                if rules.later_day(&name).is_none() || !rules.created.contains(&name) {
                    return Err(refuse("a DELETE of a label Hocus Owl did not create"));
                }
                if status.as_deref() != Some(name.as_str()) {
                    return Err(refuse("a DELETE without its STATUS just before"));
                }
            }
            "UID MOVE" => {
                args.uids().ok_or(refuse("not a UID set of ours"))?;
                let to = args.name().ok_or(refuse("an unreadable mailbox"))?;
                if !args.done() {
                    return Err(refuse("a MOVE with something after"));
                }
                if !rules.moves {
                    return Err(refuse("a MOVE on a server without it"));
                }
                if !rules.is_destination(selected, &to) {
                    return Err(refuse("a MOVE elsewhere"));
                }
            }
            "UID COPY" => {
                args.uids().ok_or(refuse("not a UID set of ours"))?;
                let to = args.name().ok_or(refuse("an unreadable mailbox"))?;
                if !args.done() {
                    return Err(refuse("a COPY with something after"));
                }
                if rules.gmail || rules.moves || !rules.uidplus {
                    return Err(refuse("a COPY where it is not a move without MOVE"));
                }
                if rules.junk.contains(&to) || selected.is_some_and(|s| rules.junk.contains(s)) {
                    return Err(refuse("a COPY to or from Junk"));
                }
                if !rules.is_destination(selected, &to) {
                    return Err(refuse("a COPY elsewhere"));
                }
            }
            "UID STORE" => {
                let store = Store::read(&mut args).ok_or(refuse("an unreadable STORE"))?;
                // Opening a spam marks it read, as everywhere (spam.md,
                // section 3): `\Seen` both ways and nothing else in Junk.
                if selected.is_some_and(|s| rules.junk.contains(s)) && !store.only_seen() {
                    return Err(refuse("a STORE in Junk but \\Seen"));
                }
                if let Some(uids) = store.check(rules, selected).map_err(refuse)? {
                    self.deleted = Some(uids);
                }
            }
            // `UID EXPUNGE` comes only right after its `\Deleted`.
            _ => return Err(refuse("a changing verb")),
        }
        if opened.is_some() {
            self.selected = opened;
        }
        Ok(command.verb)
    }

    /// The line after a `+FLAGS (\Deleted)`: `UID EXPUNGE` of exactly those
    /// UIDs, or the mark taken back from them.
    fn end_of_move(&mut self, text: &[u8], uids: &str) -> Result<String, Refusal> {
        let refuse = || Refusal {
            verb: verb_of(text),
            why: "not the end of the move its \\Deleted began",
        };
        let command = Command::read(text).ok_or_else(refuse)?;
        if literal(text).is_some() {
            return Err(refuse());
        }
        let mut args = Args(command.args);
        let ends = match command.verb.as_str() {
            "UID EXPUNGE" => args.uids().as_deref() == Some(uids) && args.done(),
            "UID STORE" => Store::read(&mut args).is_some_and(|store| {
                store.uids == uids
                    && store.unchanged_since.is_none()
                    && store.item == Item::RemoveFlags
                    && matches!(store.list.as_slice(), [only] if only.is_flag("\\Deleted"))
            }),
            _ => false,
        };
        if ends {
            Ok(command.verb)
        } else {
            Err(refuse())
        }
    }
}

/// A command line read: its verb (`UID`'s joined to it) and arguments.
struct Command<'t> {
    verb: String,
    args: &'t [u8],
}

impl<'t> Command<'t> {
    fn read(text: &'t [u8]) -> Option<Command<'t>> {
        let (_tag, rest) = split_word(text)?;
        let (verb, args) = split_word(rest).unwrap_or((rest, &[]));
        let mut verb = String::from_utf8_lossy(verb).to_ascii_uppercase();
        let mut args = args;
        if verb == "UID" {
            let (sub, rest) = split_word(args).unwrap_or((args, &[]));
            verb = format!("UID {}", String::from_utf8_lossy(sub).to_ascii_uppercase());
            args = rest;
        }
        Some(Command { verb, args })
    }

    fn changing(&self) -> bool {
        matches!(
            self.verb.as_str(),
            "SELECT"
                | "CREATE"
                | "DELETE"
                | "UID STORE"
                | "UID MOVE"
                | "UID COPY"
                | "UID EXPUNGE"
                | "APPEND"
        )
    }
}

/// An `APPEND` line (writing.md section 12): to `\Drafts` with `(\Draft
/// \Seen)`, or to the Sent the rules name with `(\Seen)`, an optional
/// date, then one synchronising literal of at most the server's limit,
/// which ends the line. Its bytes the guard skips; the line after them
/// must end the command ([`State::take_appending`]).
fn append(rules: &Rules, args: &[u8], text: &[u8]) -> Result<(), &'static str> {
    let mut args = Args(args);
    let name = args.name().ok_or("an unreadable mailbox")?;
    let draft = rules.drafts.as_deref() == Some(name.as_str());
    if !draft {
        let Some(sent) = rules.sent.as_deref().filter(|_| !rules.gmail) else {
            return Err("an APPEND elsewhere than Drafts where the account appends no copy");
        };
        if name != sent {
            return Err("an APPEND elsewhere than Drafts or Sent");
        }
    }
    let flags = args.list().ok_or("an APPEND without its flags")?;
    if draft {
        let has = |flag: &str| flags.iter().any(|f| f.is_flag(flag));
        if flags.len() != 2 || !has("\\Draft") || !has("\\Seen") {
            return Err("a draft's APPEND with other flags than \\Draft \\Seen");
        }
    } else if !matches!(flags.as_slice(), [only] if only.is_flag("\\Seen")) {
        return Err("an APPEND with other flags than \\Seen");
    }
    if args.peek() == Some(b'"') {
        let end = quoted_end(args.0).ok_or("an unreadable date")?;
        let (quoted, after) = args.0.split_at_checked(end).ok_or("an unreadable date")?;
        let date = unquote(quoted).ok_or("an unreadable date")?;
        if !is_date_time(&date) {
            return Err("an APPEND with something else than a date");
        }
        args.0 = after;
        args.space().ok_or("an APPEND without its message")?;
    }
    let size = match literal(text) {
        Some(super::Literal::Synchronising(size)) => size,
        _ => return Err("an APPEND without one synchronising literal"),
    };
    if args.0 != format!("{{{size}}}").as_bytes() {
        return Err("an APPEND with more than its message");
    }
    if size == 0 || size > rules.append_limit {
        return Err("an APPEND over the server's limit");
    }
    Ok(())
}

/// RFC 3501's `date-time`: `27-Nov-2026 10:00:00 +0100`, the day's first
/// digit possibly a space.
fn is_date_time(date: &str) -> bool {
    const MONTHS: [&str; 12] = [
        "Jan", "Feb", "Mar", "Apr", "May", "Jun", "Jul", "Aug", "Sep", "Oct", "Nov", "Dec",
    ];
    let &[
        d0,
        d1,
        b'-',
        _,
        _,
        _,
        b'-',
        y0,
        y1,
        y2,
        y3,
        b' ',
        h0,
        h1,
        b':',
        m0,
        m1,
        b':',
        s0,
        s1,
        b' ',
        sign,
        z0,
        z1,
        z2,
        z3,
    ] = date.as_bytes()
    else {
        return false;
    };
    (d0 == b' ' || d0.is_ascii_digit())
        && date.get(3..6).is_some_and(|month| MONTHS.contains(&month))
        && matches!(sign, b'+' | b'-')
        && [d1, y0, y1, y2, y3, h0, h1, m0, m1, s0, s1, z0, z1, z2, z3]
            .iter()
            .all(u8::is_ascii_digit)
}

/// A `UID STORE`'s arguments.
struct Store {
    uids: String,
    unchanged_since: Option<u64>,
    item: Item,
    list: Vec<Value>,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum Item {
    AddFlags,
    RemoveFlags,
    AddLabels,
    RemoveLabels,
}

impl Store {
    fn read(args: &mut Args<'_>) -> Option<Store> {
        let uids = args.uids()?;
        let mut unchanged_since = None;
        if args.peek() == Some(b'(') {
            let inner = args.parenthesised()?;
            let (word, n) = split_word(inner)?;
            if !word.eq_ignore_ascii_case(b"UNCHANGEDSINCE")
                || n.is_empty()
                || !n.iter().all(u8::is_ascii_digit)
            {
                return None;
            }
            unchanged_since = Some(std::str::from_utf8(n).ok()?.parse().ok()?);
            args.space()?;
        }
        let item = args.word()?;
        let item = match item.to_ascii_uppercase().as_slice() {
            b"+FLAGS" => Item::AddFlags,
            b"-FLAGS" => Item::RemoveFlags,
            b"+X-GM-LABELS" => Item::AddLabels,
            b"-X-GM-LABELS" => Item::RemoveLabels,
            // The bare forms replace (SYNC-40); `.SILENT` is not ours.
            _ => return None,
        };
        args.space()?;
        let list = args.list()?;
        if !args.done() || list.is_empty() {
            return None;
        }
        Some(Store {
            uids,
            unchanged_since,
            item,
            list,
        })
    }

    /// Whether it only adds or takes away `\Seen`.
    fn only_seen(&self) -> bool {
        matches!(self.item, Item::AddFlags | Item::RemoveFlags)
            && self.list.iter().all(|v| v.is_flag("\\Seen"))
    }

    /// Whether the rules let it go: `Some(uids)` when it marks them
    /// `\Deleted`, the first half of a move without MOVE.
    fn check(&self, rules: &Rules, selected: Option<&str>) -> Result<Option<String>, &'static str> {
        match self.item {
            Item::AddFlags | Item::RemoveFlags => {
                if self.list.iter().any(|v| v.is_flag("\\Deleted")) {
                    let move_end = self.item == Item::AddFlags
                        && self.list.len() == 1
                        && self.unchanged_since.is_none()
                        && !rules.gmail
                        && !rules.moves
                        && rules.uidplus;
                    return if move_end {
                        Ok(Some(self.uids.clone()))
                    } else {
                        Err("\\Deleted outside a move without MOVE")
                    };
                }
                // A star carried to the draft's version kept (SYNC-13): added
                // in Drafts only, never taken away.
                let in_drafts = self.item == Item::AddFlags
                    && selected.is_some_and(|s| rules.drafts.as_deref() == Some(s));
                for value in &self.list {
                    let ok = value.is_flag("\\Seen")
                        || (!rules.gmail && value.is_flag("$Important"))
                        || (in_drafts && value.is_flag("\\Flagged"));
                    if !ok {
                        return Err("a flag gestures do not set");
                    }
                }
                Ok(None)
            }
            Item::AddLabels | Item::RemoveLabels => {
                if !rules.gmail {
                    return Err("labels on a plain server");
                }
                for value in &self.list {
                    let ok = match value {
                        Value::Atom(atom) => atom.eq_ignore_ascii_case("\\Inbox"),
                        Value::Quoted(name) => {
                            !name.is_empty()
                                && !name.starts_with('\\')
                                && !rules.special.contains(name)
                        }
                    };
                    if !ok {
                        return Err("a label gestures do not set");
                    }
                }
                Ok(None)
            }
        }
    }
}

/// One value of a parenthesised list: a bare atom (`\Seen`, `\Inbox`) or a
/// quoted string, unescaped.
#[derive(Debug)]
enum Value {
    Atom(String),
    Quoted(String),
}

impl Value {
    fn is_flag(&self, flag: &str) -> bool {
        matches!(self, Value::Atom(atom) if atom.eq_ignore_ascii_case(flag))
    }
}

/// A command's arguments, read from the left: each value is followed by
/// the end, or by one space and more.
struct Args<'t>(&'t [u8]);

impl<'t> Args<'t> {
    fn peek(&self) -> Option<u8> {
        self.0.first().copied()
    }

    fn done(&self) -> bool {
        self.0.is_empty()
    }

    fn rest_is(&self, rest: &[u8]) -> bool {
        self.0.eq_ignore_ascii_case(rest)
    }

    /// One space, then more.
    fn space(&mut self) -> Option<()> {
        let rest = self.0.strip_prefix(b" ")?;
        (!rest.is_empty()).then(|| self.0 = rest)
    }

    /// After a value: the end, or one space then more.
    fn after_value(&mut self) -> Option<()> {
        if self.done() { Some(()) } else { self.space() }
    }

    /// The next word, up to a space or the end.
    fn word(&mut self) -> Option<&'t [u8]> {
        let end = self
            .0
            .iter()
            .position(|&b| b == b' ')
            .unwrap_or(self.0.len());
        let (word, rest) = self.0.split_at(end);
        self.0 = rest;
        (!word.is_empty()).then_some(word)
    }

    /// A UID set of ours: numbers and ranges, never `*` nor 0.
    fn uids(&mut self) -> Option<String> {
        let word = self.word()?;
        let number = |n: &[u8]| {
            !n.is_empty() && n.iter().all(u8::is_ascii_digit) && n.iter().any(|&b| b != b'0')
        };
        let ok = word.split(|&b| b == b',').all(|part| {
            let mut ends = part.split(|&b| b == b':');
            let first = ends.next().is_some_and(number);
            let second = ends.next().is_none_or(number);
            first && second && ends.next().is_none()
        });
        if !ok {
            return None;
        }
        self.after_value()?;
        Some(String::from_utf8_lossy(word).into_owned())
    }

    /// A quoted name, unescaped.
    fn name(&mut self) -> Option<String> {
        let end = quoted_end(self.0)?;
        let (quoted, rest) = self.0.split_at_checked(end)?;
        let name = unquote(quoted)?;
        self.0 = rest;
        self.after_value()?;
        Some(name)
    }

    /// `(…)`'s inside, without nesting nor quotes.
    fn parenthesised(&mut self) -> Option<&'t [u8]> {
        let rest = self.0.strip_prefix(b"(")?;
        let close = rest.iter().position(|&b| b == b')')?;
        let (inner, after) = rest.split_at(close);
        if inner.contains(&b'(') || inner.contains(&b'"') {
            return None;
        }
        self.0 = after.strip_prefix(b")")?;
        Some(inner)
    }

    /// A list of atoms and quoted strings, never empty: `(\Seen)`,
    /// `(\Inbox "Plus tard/2026-12-03")`.
    fn list(&mut self) -> Option<Vec<Value>> {
        let mut rest = self.0.strip_prefix(b"(")?;
        let mut values = Vec::new();
        loop {
            let end = if rest.first() == Some(&b'"') {
                let end = quoted_end(rest)?;
                values.push(Value::Quoted(unquote(rest.get(..end)?)?));
                end
            } else {
                let end = rest.iter().position(|&b| b == b' ' || b == b')')?;
                let atom = rest.get(..end)?;
                let ok = atom.len() >= 2
                    && atom.iter().enumerate().all(|(i, &b)| {
                        b.is_ascii_alphanumeric() || (i == 0 && (b == b'\\' || b == b'$'))
                    });
                if !ok {
                    return None;
                }
                values.push(Value::Atom(String::from_utf8_lossy(atom).into_owned()));
                end
            };
            match rest.get(end)? {
                b')' => {
                    self.0 = rest.get(end + 1..)?;
                    return self.after_value().map(|()| values);
                }
                b' ' => rest = rest.get(end + 1..)?,
                _ => return None,
            }
        }
    }
}

/// Where the quoted string at the start of `text` ends (past its closing
/// quote).
fn quoted_end(text: &[u8]) -> Option<usize> {
    if text.first() != Some(&b'"') {
        return None;
    }
    let mut i = 1;
    loop {
        match *text.get(i)? {
            b'"' => return Some(i + 1),
            b'\\' => i += 2,
            _ => i += 1,
        }
    }
}

/// A whole quoted string's text: only `\\` and `\"` escape, and no line
/// ends.
fn unquote(quoted: &[u8]) -> Option<String> {
    let inner = quoted.strip_prefix(b"\"")?.strip_suffix(b"\"")?;
    let mut out = Vec::with_capacity(inner.len());
    let mut bytes = inner.iter();
    while let Some(&b) = bytes.next() {
        match b {
            b'\\' => match bytes.next()? {
                &next @ (b'\\' | b'"') => out.push(next),
                _ => return None,
            },
            b'\r' | b'\n' | 0 => return None,
            b => out.push(b),
        }
    }
    String::from_utf8(out).ok()
}

/// The name a `STATUS` line asks of, when quoted.
fn status_name(text: &[u8]) -> Option<String> {
    let command = Command::read(text)?;
    Args(command.args).name()
}
