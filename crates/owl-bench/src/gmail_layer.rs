//! The proxy's Gmail layer (copy.md, section 13): no Gmail server of our
//! own, but the bench's Dovecot seen through what Gmail's IMAP does
//! differently (spike 6), as much as this sprint's tests need.
//!
//! - `CAPABILITY` gains `X-GM-EXT-1` (and `AUTH=XOAUTH2` before login,
//!   `UTF8=ACCEPT` after); QRESYNC is hidden by Dovecot itself
//!   ([`crate::Sandbox::gmail_dovecot`]).
//! - `ENABLE UTF8=ACCEPT` is the layer's, whatever Dovecot's version: names
//!   then travel in UTF-8, as Gmail's do once a client enabled it (ours
//!   does).
//! - Special mailboxes get the account's localised names in `LIST` and
//!   `STATUS`, in UTF-8 or modified UTF-7 as the client enabled, and their
//!   Dovecot names back in commands; `\All` is Dovecot's virtual
//!   [`ALL_MAIL`], left out on demand. Other names go through as Dovecot
//!   gives them: the bench's are ASCII.
//! - `X-GM-MSGID`, `X-GM-THRID` and `X-GM-LABELS` in a `FETCH` become
//!   `X-GUID`, `FLAGS` and `X-MAILBOX`, and come back in the answer: the
//!   message id from the GUID ([`gmail_msgid`]), the thread from the test's
//!   map, the labels from keywords (a label is a keyword "the phone" sets)
//!   and from the mailbox (`\Inbox`, `\Draft`, `\Sent`). Keywords leave
//!   `FLAGS`, as on Gmail. Literals are copied untouched, so their lengths
//!   stay right.
//! - `AUTHENTICATE XOAUTH2` is checked against [`Tokens`]: accepted, it
//!   becomes a `LOGIN` to Dovecot; refused, Gmail's JSON challenge, then
//!   `NO`. A `LOGIN` as an address given an app password
//!   ([`Gmail::app_password`]) is checked against it the same way.
//! - Gmail's refusals and its bandwidth limit, on demand.
//!
//! The layer sits between the faults: a command meets the faults first, as
//! the client wrote it; an answer meets them last, as the client reads it.
//! So both combine.

use std::collections::HashMap;

use crate::dovecot::{ALL_MAIL, PASSWORD, USER};
use crate::goa::Tokens;
use crate::proxy::{Piece, Proxy};

/// The account's language, which names Gmail's special mailboxes.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Locale {
    English,
    /// `[Gmail]/Tous les messages`: the test account's (spike 6).
    French,
    /// `[Google Mail]/…`, Gmail's names in Germany.
    German,
}

impl Locale {
    /// Each Dovecot mailbox and Gmail's name for it, in UTF-8 and in
    /// modified UTF-7.
    fn names(self) -> [(&'static str, &'static str, &'static str); 6] {
        match self {
            Locale::English => [
                ("Virtual", "[Gmail]", "[Gmail]"),
                (ALL_MAIL, "[Gmail]/All Mail", "[Gmail]/All Mail"),
                ("Drafts", "[Gmail]/Drafts", "[Gmail]/Drafts"),
                ("Sent", "[Gmail]/Sent Mail", "[Gmail]/Sent Mail"),
                ("Junk", "[Gmail]/Spam", "[Gmail]/Spam"),
                ("Trash", "[Gmail]/Trash", "[Gmail]/Trash"),
            ],
            Locale::French => [
                ("Virtual", "[Gmail]", "[Gmail]"),
                (
                    ALL_MAIL,
                    "[Gmail]/Tous les messages",
                    "[Gmail]/Tous les messages",
                ),
                ("Drafts", "[Gmail]/Brouillons", "[Gmail]/Brouillons"),
                (
                    "Sent",
                    "[Gmail]/Messages envoyés",
                    "[Gmail]/Messages envoy&AOk-s",
                ),
                ("Junk", "[Gmail]/Spam", "[Gmail]/Spam"),
                ("Trash", "[Gmail]/Corbeille", "[Gmail]/Corbeille"),
            ],
            Locale::German => [
                ("Virtual", "[Google Mail]", "[Google Mail]"),
                (
                    ALL_MAIL,
                    "[Google Mail]/Alle Nachrichten",
                    "[Google Mail]/Alle Nachrichten",
                ),
                (
                    "Drafts",
                    "[Google Mail]/Entwürfe",
                    "[Google Mail]/Entw&APw-rfe",
                ),
                ("Sent", "[Google Mail]/Gesendet", "[Google Mail]/Gesendet"),
                ("Junk", "[Google Mail]/Spam", "[Google Mail]/Spam"),
                (
                    "Trash",
                    "[Google Mail]/Papierkorb",
                    "[Google Mail]/Papierkorb",
                ),
            ],
        }
    }

    /// Gmail's name for Dovecot's `mailbox`, when it is a special one, as a
    /// client that enabled `UTF8=ACCEPT` reads it: ours does, Gmail
    /// offering it.
    pub fn name(self, mailbox: &str) -> Option<&'static str> {
        self.names()
            .into_iter()
            .find(|(dovecot, _, _)| *dovecot == mailbox)
            .map(|(_, utf8, _)| utf8)
    }

    /// [`Locale::name`] in modified UTF-7, as a client that did not enable
    /// `UTF8=ACCEPT` reads it.
    pub fn name_utf7(self, mailbox: &str) -> Option<&'static str> {
        self.names()
            .into_iter()
            .find(|(dovecot, _, _)| *dovecot == mailbox)
            .map(|(_, _, utf7)| utf7)
    }

    /// Gmail's name for All Mail in this language.
    pub fn all_mail(self) -> &'static str {
        self.name(ALL_MAIL).expect("All Mail has a name")
    }
}

/// The layer a proxy starts with ([`Proxy::gmail`]).
#[derive(Debug, Clone)]
pub struct Gmail {
    locale: Locale,
    tokens: Tokens,
    app_passwords: Vec<(String, String)>,
}

impl Gmail {
    /// The layer for an account in `locale`. It takes no token until given
    /// some ([`Gmail::tokens`]).
    pub fn new(locale: Locale) -> Gmail {
        Gmail {
            locale,
            tokens: Tokens::default(),
            app_passwords: Vec::new(),
        }
    }

    /// `LOGIN` as `address` takes `password`, and is refused as Gmail
    /// refuses any other; a `LOGIN` as another user goes to Dovecot as it
    /// is.
    pub fn app_password(mut self, address: &str, password: &str) -> Gmail {
        self.app_passwords
            .push((address.to_owned(), password.to_owned()));
        self
    }

    /// `AUTHENTICATE XOAUTH2` takes the tokens of `tokens`: a
    /// [`crate::FakeGoa`]'s, or a test's own.
    pub fn tokens(mut self, tokens: &Tokens) -> Gmail {
        self.tokens = tokens.clone();
        self
    }

    pub(crate) fn settings(self) -> Settings {
        Settings {
            locale: self.locale,
            tokens: self.tokens,
            app_passwords: self.app_passwords,
            threads: HashMap::new(),
            hide_all_mail: false,
            refusal: None,
            limited: Vec::new(),
        }
    }
}

/// How Gmail refuses a login, on demand ([`GmailControl::refuse_logins`]).
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Refusal {
    TooManyConnections,
    ImapDisabled,
    AppPasswordRequired,
}

impl Refusal {
    /// Gmail's own words, after `NO`.
    pub fn text(self) -> &'static str {
        match self {
            Refusal::TooManyConnections => "[ALERT] Too many simultaneous connections. (Failure)",
            Refusal::ImapDisabled => {
                "[ALERT] Your account is not enabled for IMAP use. Please visit your Gmail \
                 settings page and enable your account for IMAP access. (Failure)"
            }
            Refusal::AppPasswordRequired => {
                "[ALERT] Application-specific password required: \
                 https://support.google.com/accounts/answer/185833 (Failure)"
            }
        }
    }
}

/// Gmail's answer to a command over its bandwidth or command limit, after
/// `NO`, then its goodbye.
pub const LIMITED: &str = "[ALERT] Account exceeded command or bandwidth limits. (Failure)";
const LIMITED_BYE: &str = "* BYE [ALERT] Account exceeded command or bandwidth limits.";

/// What Gmail's XOAUTH2 challenge to a refused token holds, base64 on the
/// wire, as Gmail answered the test account (not the older words of its
/// documentation, `"401"` and `"bearer mac"`). The client answers it with
/// an empty line.
pub const XOAUTH2_CHALLENGE: &str =
    r#"{"status":"400","schemes":"Bearer","scope":"https://mail.google.com/"}"#;
/// Then `NO` with these words.
pub const XOAUTH2_REFUSED: &str = "[AUTHENTICATIONFAILED] Invalid credentials (Failure)";

/// The layer's settings, shared by the proxy's connections; the test
/// changes them through [`GmailControl`].
#[derive(Debug)]
pub(crate) struct Settings {
    locale: Locale,
    tokens: Tokens,
    /// Address and app password.
    app_passwords: Vec<(String, String)>,
    threads: HashMap<u64, u64>,
    hide_all_mail: bool,
    refusal: Option<Refusal>,
    /// Commands to answer with the bandwidth limit, once each.
    limited: Vec<String>,
}

/// The test's hold on a running proxy's layer ([`Proxy::gmail_layer`]).
#[derive(Debug)]
pub struct GmailControl<'p> {
    pub(crate) proxy: &'p Proxy,
}

impl GmailControl<'_> {
    /// The message `msgid` is in the conversation `thrid`. A message is in
    /// its own by default: its `X-GM-THRID` is its `X-GM-MSGID`.
    pub fn thread(&self, msgid: u64, thrid: u64) {
        self.proxy.with_gmail(|s| {
            s.threads.insert(msgid, thrid);
        });
    }

    /// All Mail left out of `LIST` and `STATUS`, and unknown by its name,
    /// as when the user unticks "Show in IMAP" (SYNC-30).
    pub fn hide_all_mail(&self, hide: bool) {
        self.proxy.with_gmail(|s| s.hide_all_mail = hide);
    }

    /// Every `LOGIN` and `AUTHENTICATE` refused with `refusal`'s words from
    /// now on; `None` to take them again.
    pub fn refuse_logins(&self, refusal: Option<Refusal>) {
        self.proxy.with_gmail(|s| s.refusal = refusal);
    }

    /// Every session signed in with a token that has ended is closed, as
    /// Gmail closes them (SYNC-60); how many. Gmail does it on its own; a
    /// test calls this as often as it wants it done.
    pub fn close_expired(&self) -> usize {
        self.proxy.cut_where(|settings, session| {
            session
                .token
                .as_ref()
                .is_some_and(|(user, token)| !settings.tokens.accepts(user, token))
        })
    }

    /// The next `command` (`"UID FETCH"`…), on any connection, gets Gmail's
    /// bandwidth limit, `NO` then `BYE`, and the connection is closed; the
    /// command never reaches the server.
    pub fn limit_next(&self, command: &str) {
        let command = command.to_ascii_uppercase();
        self.proxy.with_gmail(|s| s.limited.push(command));
    }
}

/// Where the layer sends what a command became.
#[derive(Debug, PartialEq, Eq)]
pub(crate) enum Out {
    Server(Vec<u8>),
    /// An answer of the layer's own.
    Client(Vec<u8>),
    /// The connection ends, as Gmail closes it.
    Close,
}

/// One connection's state in the layer.
#[derive(Debug, Default)]
pub(crate) struct Session {
    sasl: Sasl,
    /// Commands sent whose answer the layer reads, by tag.
    pending: Vec<(String, Pending)>,
    /// Dovecot's name of the mailbox selected.
    selected: Option<String>,
    /// An answer from the server, gathered until it ends (literals and
    /// all), so that it is rewritten whole and reaches the client in one
    /// piece.
    gathering: Vec<u8>,
    /// Who signed in with which token, by XOAUTH2: Gmail ends the session
    /// when the token does.
    token: Option<(String, String)>,
    /// Names travel in UTF-8: the client enabled `UTF8=ACCEPT`.
    utf8: bool,
}

#[derive(Debug, Default)]
enum Sasl {
    #[default]
    None,
    /// `AUTHENTICATE XOAUTH2` without an initial response: the next line
    /// is the client's.
    Response { tag: String },
    /// The token refused and the challenge sent: the next line is the
    /// client's empty answer, then `NO`.
    Refused { tag: String },
}

#[derive(Debug)]
enum Pending {
    Select(String),
    Unselect,
    Fetch(Ask),
    /// An `ENABLE` that asked for `UTF8=ACCEPT` too, which Dovecot is not
    /// asked: the layer adds it to Dovecot's `* ENABLED`, or says it
    /// before the tagged answer when Dovecot gave none.
    Enable {
        announced: bool,
    },
}

/// What a client's `FETCH` asked for.
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq)]
struct Ask {
    msgid: bool,
    thrid: bool,
    labels: bool,
    /// Items the layer may add for its own use, kept in the answer only
    /// when the client asked for them too.
    flags: bool,
    guid: bool,
    mailbox: bool,
}

impl Ask {
    /// For an answer no `FETCH` asked for: everything kept, keywords out of
    /// `FLAGS`.
    const UNSOLICITED: Ask = Ask {
        msgid: false,
        thrid: false,
        labels: false,
        flags: true,
        guid: true,
        mailbox: true,
    };
}

impl Settings {
    /// Dovecot's name for Gmail's `name`, in UTF-8 or not, when it is a
    /// special mailbox shown. In UTF-8, the modified UTF-7 name is no
    /// mailbox's, as on Gmail.
    fn dovecot_name(&self, name: &str, utf8: bool) -> Option<&'static str> {
        self.locale
            .names()
            .into_iter()
            .find(|(dovecot, in_utf8, in_utf7)| {
                (if utf8 { *in_utf8 } else { *in_utf7 }) == name && !self.hidden(dovecot)
            })
            .map(|(dovecot, _, _)| dovecot)
    }

    /// Gmail's name for Dovecot's `mailbox`, as the client reads names.
    fn gmail_name(&self, mailbox: &str, utf8: bool) -> Option<&'static str> {
        if utf8 {
            self.locale.name(mailbox)
        } else {
            self.locale.name_utf7(mailbox)
        }
    }

    fn hidden(&self, dovecot: &str) -> bool {
        self.hide_all_mail && dovecot == ALL_MAIL
    }

    /// A command line with Gmail's mailbox names put back to Dovecot's.
    fn to_dovecot(&self, line: &[u8], utf8: bool) -> Vec<u8> {
        let mut out = Vec::with_capacity(line.len());
        let mut at = 0;
        while at < line.len() {
            let byte = line[at];
            if matches!(byte, b' ' | b'(' | b')' | b'\r' | b'\n') {
                out.push(byte);
                at += 1;
                continue;
            }
            let end = if byte == b'"' {
                quoted_end(line, at)
            } else {
                word_end(line, at)
            }
            .unwrap_or(line.len());
            let token = &line[at..end];
            match astring(token).and_then(|name| self.dovecot_name(&name, utf8)) {
                Some(dovecot) => out.extend_from_slice(&quote(dovecot)),
                None => out.extend_from_slice(token),
            }
            at = end;
        }
        out
    }
}

/// A piece of a command, past the faults: what goes on to Dovecot, and
/// what the layer answers itself.
pub(crate) fn up(settings: &mut Settings, session: &mut Session, piece: Piece) -> Vec<Out> {
    if piece.literal {
        return vec![Out::Server(piece.bytes)];
    }
    if !piece.starts_line {
        return vec![Out::Server(settings.to_dovecot(&piece.bytes, session.utf8))];
    }
    match std::mem::take(&mut session.sasl) {
        Sasl::None => {}
        Sasl::Response { tag } => {
            let text = String::from_utf8_lossy(&piece.bytes).into_owned();
            return xoauth2(settings, session, &tag, text.trim());
        }
        Sasl::Refused { tag } => return vec![answer(&tag, "NO", XOAUTH2_REFUSED)],
    }
    let Some((tag, command)) = crate::proxy::command(&piece.bytes) else {
        return vec![Out::Server(settings.to_dovecot(&piece.bytes, session.utf8))];
    };
    if let Some(i) = settings.limited.iter().position(|c| *c == command) {
        settings.limited.remove(i);
        let mut bytes = line(&format!("{tag} NO {LIMITED}"));
        bytes.extend(line(LIMITED_BYE));
        return vec![Out::Client(bytes), Out::Close];
    }
    let text = String::from_utf8_lossy(&piece.bytes).into_owned();
    let words: Vec<&str> = text.split_ascii_whitespace().collect();
    match (command.as_str(), settings.refusal) {
        ("LOGIN" | "AUTHENTICATE", Some(refusal)) => vec![answer(&tag, "NO", refusal.text())],
        ("LOGIN", None) => match login(settings, &piece.bytes) {
            Some(true) => vec![Out::Server(line(&format!("{tag} LOGIN {USER} {PASSWORD}")))],
            Some(false) => vec![answer(&tag, "NO", XOAUTH2_REFUSED)],
            None => vec![Out::Server(piece.bytes)],
        },
        ("AUTHENTICATE", None)
            if words
                .get(2)
                .is_some_and(|m| m.eq_ignore_ascii_case("XOAUTH2")) =>
        {
            match words.get(3) {
                Some(initial) => xoauth2(settings, session, &tag, initial),
                None => {
                    session.sasl = Sasl::Response { tag };
                    vec![Out::Client(line("+ "))]
                }
            }
        }
        ("SELECT" | "EXAMINE", _) => {
            let bytes = settings.to_dovecot(&piece.bytes, session.utf8);
            // A failed SELECT leaves none selected.
            session.selected = None;
            if let Some(name) = mailbox_argument(&bytes) {
                session.pending.push((tag, Pending::Select(name)));
            }
            vec![Out::Server(bytes)]
        }
        ("ENABLE", _) => {
            let (utf8, others): (Vec<&str>, Vec<&str>) = words[2..]
                .iter()
                .partition(|w| w.eq_ignore_ascii_case("UTF8=ACCEPT"));
            if utf8.is_empty() {
                return vec![Out::Server(piece.bytes)];
            }
            session.utf8 = true;
            if others.is_empty() {
                let mut bytes = line("* ENABLED UTF8=ACCEPT");
                bytes.extend(line(&format!("{tag} OK Success")));
                return vec![Out::Client(bytes)];
            }
            session
                .pending
                .push((tag.clone(), Pending::Enable { announced: false }));
            vec![Out::Server(line(&format!(
                "{tag} ENABLE {}",
                others.join(" ")
            )))]
        }
        ("UNSELECT" | "CLOSE", _) => {
            session.pending.push((tag, Pending::Unselect));
            vec![Out::Server(piece.bytes)]
        }
        ("FETCH" | "UID FETCH", _) => {
            let all_mail = session.selected.as_deref() == Some(ALL_MAIL);
            match fetch_command(&piece.bytes, all_mail) {
                Some((bytes, ask)) => {
                    session.pending.push((tag, Pending::Fetch(ask)));
                    vec![Out::Server(bytes)]
                }
                None => vec![Out::Server(piece.bytes)],
            }
        }
        _ => vec![Out::Server(settings.to_dovecot(&piece.bytes, session.utf8))],
    }
}

/// A piece of an answer from Dovecot: what the client gets, whole answers
/// only.
pub(crate) fn down(settings: &Settings, session: &mut Session, piece: Piece) -> Vec<Piece> {
    session.gathering.extend_from_slice(&piece.bytes);
    if !piece.ends {
        return Vec::new();
    }
    let answer = std::mem::take(&mut session.gathering);
    rewrite(settings, session, answer)
        .map(Piece::whole)
        .into_iter()
        .collect()
}

fn xoauth2(settings: &Settings, session: &mut Session, tag: &str, initial: &str) -> Vec<Out> {
    let accepted = base64_decode(initial)
        .and_then(|bytes| {
            let text = String::from_utf8(bytes).ok()?;
            let mut user = None;
            let mut token = None;
            for field in text.split('\x01') {
                if let Some(u) = field.strip_prefix("user=") {
                    user = Some(u.to_owned());
                } else if let Some(t) = field.strip_prefix("auth=Bearer ") {
                    token = Some(t.to_owned());
                }
            }
            Some((user?, token?))
        })
        .filter(|(user, token)| settings.tokens.accepts(user, token));
    if let Some(signed_in) = accepted {
        session.token = Some(signed_in);
        vec![Out::Server(line(&format!("{tag} LOGIN {USER} {PASSWORD}")))]
    } else {
        session.sasl = Sasl::Refused {
            tag: tag.to_owned(),
        };
        let challenge = base64_encode(XOAUTH2_CHALLENGE.as_bytes());
        vec![Out::Client(line(&format!("+ {challenge}")))]
    }
}

/// Whether a `LOGIN` line's password is its user's app password; `None`
/// for a user given none.
fn login(settings: &Settings, bytes: &[u8]) -> Option<bool> {
    let mut args = Vec::new();
    let mut at = 0;
    while at < bytes.len() {
        if matches!(bytes[at], b' ' | b'\r' | b'\n') {
            at += 1;
            continue;
        }
        let end = if bytes[at] == b'"' {
            quoted_end(bytes, at)?
        } else {
            word_end(bytes, at)?
        };
        args.push(&bytes[at..end]);
        at = end;
    }
    // The tag, `LOGIN`, the user, the password.
    let [_, _, user, password] = args[..] else {
        return None;
    };
    let (user, password) = (astring(user)?, astring(password)?);
    let (_, kept) = settings
        .app_passwords
        .iter()
        .find(|(address, _)| address.eq_ignore_ascii_case(&user))?;
    Some(*kept == password)
}

fn answer(tag: &str, status: &str, text: &str) -> Out {
    Out::Client(line(&format!("{tag} {status} {text}")))
}

fn line(text: &str) -> Vec<u8> {
    format!("{text}\r\n").into_bytes()
}

/// A whole answer from Dovecot as Gmail would give it; `None` to leave it
/// out.
fn rewrite(settings: &Settings, session: &mut Session, answer: Vec<u8>) -> Option<Vec<u8>> {
    let head_end = answer
        .iter()
        .position(|b| *b == b'\n')
        .unwrap_or(answer.len());
    let head = String::from_utf8_lossy(&answer[..head_end]).into_owned();
    let mut words = head.split_ascii_whitespace();
    let first = words.next().unwrap_or_default();
    let second = words.next().unwrap_or_default().to_ascii_uppercase();
    let third = words.next().unwrap_or_default().to_ascii_uppercase();
    if first == "+" {
        return Some(answer);
    }
    if first != "*" {
        let mut before = Vec::new();
        if let Some(i) = session.pending.iter().position(|(tag, _)| tag == first) {
            let (_, pending) = session.pending.remove(i);
            let ok = second == "OK";
            match pending {
                Pending::Select(name) => session.selected = ok.then_some(name),
                Pending::Unselect if ok => session.selected = None,
                Pending::Enable { announced: false } => before = line("* ENABLED UTF8=ACCEPT"),
                Pending::Unselect | Pending::Fetch(_) | Pending::Enable { .. } => {}
            }
        }
        before.extend(capabilities(answer));
        return Some(before);
    }
    match (second.as_str(), third.as_str()) {
        ("LIST" | "LSUB", _) => {
            let name = list_name(&answer);
            rename(settings, answer, name, session.utf8)
        }
        ("STATUS", _) => rename(settings, answer, Some("* STATUS ".len()), session.utf8),
        ("ENABLED", _) => {
            let enable = session.pending.iter_mut().find_map(|(_, p)| match p {
                Pending::Enable { announced } => Some(announced),
                _ => None,
            });
            match enable {
                Some(announced) => {
                    *announced = true;
                    let text = String::from_utf8_lossy(&answer);
                    Some(line(&format!("{} UTF8=ACCEPT", text.trim_end())))
                }
                None => Some(answer),
            }
        }
        ("FLAGS", _) => Some(without_labels(answer, "* FLAGS (")),
        ("OK", _) => Some(capabilities(without_labels(answer, "[PERMANENTFLAGS ("))),
        (number, "FETCH") if number.parse::<u32>().is_ok() => {
            let ask = session
                .pending
                .iter()
                .find_map(|(_, p)| match p {
                    Pending::Fetch(ask) => Some(*ask),
                    _ => None,
                })
                .unwrap_or(Ask::UNSOLICITED);
            Some(fetch_answer(settings, session, ask, &answer).unwrap_or(answer))
        }
        _ => Some(capabilities(answer)),
    }
}

/// `X-GM-EXT-1` in a capability list, whether `* CAPABILITY …` or a
/// `[CAPABILITY …]` code; `AUTH=XOAUTH2` too before login (a list with
/// `AUTH=` mechanisms), `UTF8=ACCEPT` after it only, as Gmail lists them.
fn capabilities(answer: Vec<u8>) -> Vec<u8> {
    let Ok(text) = std::str::from_utf8(&answer) else {
        return answer;
    };
    let (start, end) = if let Some(rest) = text.strip_prefix("* CAPABILITY ") {
        let start = text.len() - rest.len();
        (start, start + rest.trim_end().len())
    } else if let Some(open) = text.find("[CAPABILITY ") {
        let start = open + "[CAPABILITY ".len();
        match text[start..].find(']') {
            Some(close) => (start, start + close),
            None => return answer,
        }
    } else {
        return answer;
    };
    let mut list: Vec<&str> = text[start..end].split_ascii_whitespace().collect();
    if !list.contains(&"X-GM-EXT-1") {
        list.push("X-GM-EXT-1");
    }
    let before_login = list.iter().any(|c| c.starts_with("AUTH="));
    list.retain(|c| !c.eq_ignore_ascii_case("UTF8=ACCEPT"));
    if before_login {
        if !list.contains(&"AUTH=XOAUTH2") {
            list.push("AUTH=XOAUTH2");
        }
    } else {
        list.push("UTF8=ACCEPT");
    }
    format!("{}{}{}", &text[..start], list.join(" "), &text[end..]).into_bytes()
}

/// The flag list that follows `opening` with the labels left out: on
/// Gmail, keywords are not labels, and labels no flags.
fn without_labels(answer: Vec<u8>, opening: &str) -> Vec<u8> {
    let Ok(text) = std::str::from_utf8(&answer) else {
        return answer;
    };
    let Some(start) = text.find(opening).map(|at| at + opening.len()) else {
        return answer;
    };
    let Some(end) = text[start..].find(')').map(|at| start + at) else {
        return answer;
    };
    let flags: Vec<&str> = text[start..end]
        .split_ascii_whitespace()
        .filter(|f| !is_label(f))
        .collect();
    format!("{}{}{}", &text[..start], flags.join(" "), &text[end..]).into_bytes()
}

/// A keyword the layer takes for a label: neither a system flag nor a
/// `$` keyword.
fn is_label(flag: &str) -> bool {
    !flag.starts_with('\\') && !flag.starts_with('$')
}

/// Where the name starts in `* LIST (flags) "/" name …`.
fn list_name(answer: &[u8]) -> Option<usize> {
    let flags = answer.iter().position(|b| *b == b'(')?;
    let delimiter = value_end(answer, flags)? + 1;
    Some(value_end(answer, delimiter)? + 1)
}

/// The answer with the mailbox name at `at` in Gmail's words; `None` when
/// that mailbox is hidden. An answer the layer cannot read goes on as it
/// is.
fn rename(settings: &Settings, answer: Vec<u8>, at: Option<usize>, utf8: bool) -> Option<Vec<u8>> {
    let Some((at, end, name)) = at.and_then(|at| {
        let end = value_end(&answer, at)?;
        Some((at, end, astring(&answer[at..end])?))
    }) else {
        return Some(answer);
    };
    if settings.hidden(&name) {
        return None;
    }
    let Some(gmail) = settings.gmail_name(&name, utf8) else {
        return Some(answer);
    };
    let mut out = answer[..at].to_vec();
    out.extend_from_slice(&quote(gmail));
    out.extend_from_slice(&answer[end..]);
    Some(out)
}

/// The mailbox a `SELECT` or `EXAMINE` line names: its third word.
fn mailbox_argument(line: &[u8]) -> Option<String> {
    let mut at = 0;
    for _ in 0..2 {
        at = word_end(line, at)? + 1;
    }
    let end = value_end(line, at)?;
    astring(&line[at..end])
}

/// A `FETCH` or `UID FETCH` line with Gmail's items replaced by Dovecot's,
/// and what it asked for. `all_mail`: All Mail is selected, where a
/// message's own mailbox comes from `X-MAILBOX`.
fn fetch_command(line: &[u8], all_mail: bool) -> Option<(Vec<u8>, Ask)> {
    let text = std::str::from_utf8(line).ok()?;
    let body = text.trim_end_matches(['\r', '\n']);
    // The tag, `UID`, `FETCH` and the set.
    let uid = body
        .split_ascii_whitespace()
        .nth(1)?
        .eq_ignore_ascii_case("UID");
    let mut at = 0;
    for _ in 0..if uid { 4 } else { 3 } {
        at = word_end(body.as_bytes(), at)? + 1;
    }
    let head = &body[..at];
    let (items, tail) = if body[at..].starts_with('(') {
        let end = value_end(body.as_bytes(), at)?;
        (&body[at + 1..end - 1], &body[end..])
    } else {
        let end = word_end(body.as_bytes(), at)?;
        (&body[at..end], &body[end..])
    };
    let mut ask = Ask::default();
    let mut kept = Vec::new();
    for item in split_items(items) {
        let name = item.split('[').next().unwrap_or(item).to_ascii_uppercase();
        match name.as_str() {
            "X-GM-MSGID" => ask.msgid = true,
            "X-GM-THRID" => ask.thrid = true,
            "X-GM-LABELS" => ask.labels = true,
            other => {
                match other {
                    "FLAGS" | "ALL" | "FAST" | "FULL" => ask.flags = true,
                    "X-GUID" => ask.guid = true,
                    "X-MAILBOX" => ask.mailbox = true,
                    _ => {}
                }
                kept.push(item);
            }
        }
    }
    if (ask.msgid || ask.thrid) && !ask.guid {
        kept.push("X-GUID");
    }
    if ask.labels && !ask.flags {
        kept.push("FLAGS");
    }
    if ask.labels && all_mail && !ask.mailbox {
        kept.push("X-MAILBOX");
    }
    let rewritten = format!("{head}({}){tail}\r\n", kept.join(" "));
    Some((rewritten.into_bytes(), ask))
}

/// The items of a `FETCH`'s list, split at the spaces outside brackets and
/// parentheses.
fn split_items(items: &str) -> Vec<&str> {
    let mut out = Vec::new();
    let mut depth = 0i32;
    let mut start = 0;
    for (i, c) in items.char_indices() {
        match c {
            '(' | '[' => depth += 1,
            ')' | ']' => depth -= 1,
            ' ' if depth == 0 => {
                if i > start {
                    out.push(&items[start..i]);
                }
                start = i + 1;
            }
            _ => {}
        }
    }
    if start < items.len() {
        out.push(&items[start..]);
    }
    out
}

/// One item of a `FETCH` answer: where its name starts, and where its value
/// starts and ends.
struct Item {
    name: String,
    start: usize,
    value: usize,
    end: usize,
}

/// `* N FETCH (…)` as Gmail would give it; `None` when it cannot be read.
fn fetch_answer(
    settings: &Settings,
    session: &Session,
    ask: Ask,
    answer: &[u8],
) -> Option<Vec<u8>> {
    let open = answer.iter().position(|b| *b == b'(')?;
    let mut items = Vec::new();
    let mut at = open + 1;
    let close = loop {
        match answer.get(at)? {
            b' ' => at += 1,
            b')' => break at,
            _ => {
                let name_end = word_end(answer, at)?;
                let value = name_end + 1;
                let end = value_end(answer, value)?;
                items.push(Item {
                    name: String::from_utf8_lossy(&answer[at..name_end]).to_ascii_uppercase(),
                    start: at,
                    value,
                    end,
                });
                at = end;
            }
        }
    };
    let mailbox = items
        .iter()
        .find(|i| i.name == "X-MAILBOX")
        .and_then(|i| astring(&answer[i.value..i.end]))
        .or_else(|| session.selected.clone());
    let mut parts: Vec<Vec<u8>> = Vec::new();
    for item in &items {
        let raw = &answer[item.start..item.end];
        let value = &answer[item.value..item.end];
        match item.name.as_str() {
            "X-GUID" => {
                let msgid = gmail_msgid(&astring(value)?);
                if ask.thrid {
                    let thrid = settings.threads.get(&msgid).copied().unwrap_or(msgid);
                    parts.push(format!("X-GM-THRID {thrid}").into_bytes());
                }
                if ask.msgid {
                    parts.push(format!("X-GM-MSGID {msgid}").into_bytes());
                }
                if ask.guid {
                    parts.push(raw.to_vec());
                }
            }
            "X-MAILBOX" if !ask.mailbox => {}
            "FLAGS" => {
                let flags = flag_list(value)?;
                let (keywords, flags): (Vec<&str>, Vec<&str>) =
                    flags.iter().map(String::as_str).partition(|f| is_label(f));
                if ask.labels {
                    let place = match mailbox.as_deref() {
                        // Gmail leaves `\Inbox` out of what INBOX shows
                        // (spike 6).
                        Some("INBOX") if session.selected.as_deref() == Some("INBOX") => None,
                        Some("INBOX") => Some("\\Inbox"),
                        Some("Drafts") => Some("\\Draft"),
                        Some("Sent") => Some("\\Sent"),
                        _ => None,
                    };
                    let labels: Vec<String> = place
                        .into_iter()
                        .chain(keywords)
                        .map(|l| String::from_utf8_lossy(&quote(l)).into_owned())
                        .collect();
                    parts.push(format!("X-GM-LABELS ({})", labels.join(" ")).into_bytes());
                }
                if ask.flags {
                    parts.push(format!("FLAGS ({})", flags.join(" ")).into_bytes());
                }
            }
            _ => parts.push(raw.to_vec()),
        }
    }
    let mut out = answer[..=open].to_vec();
    out.extend_from_slice(&parts.join(&b' '));
    out.extend_from_slice(&answer[close..]);
    Some(out)
}

/// The flags of a `FLAGS (…)` value.
fn flag_list(value: &[u8]) -> Option<Vec<String>> {
    let inner = value.strip_prefix(b"(")?.strip_suffix(b")")?;
    let text = std::str::from_utf8(inner).ok()?;
    Some(text.split_ascii_whitespace().map(str::to_owned).collect())
}

/// Where the value that starts at `at` ends: a parenthesised list, a quoted
/// string, a literal (`{N}`, `~{N}`) with its bytes, or an atom (with the
/// `[…]` section a fetch item has).
fn value_end(bytes: &[u8], at: usize) -> Option<usize> {
    match *bytes.get(at)? {
        b'(' => {
            let mut i = at + 1;
            loop {
                match *bytes.get(i)? {
                    b' ' => i += 1,
                    b')' => return Some(i + 1),
                    _ => i = value_end(bytes, i)?,
                }
            }
        }
        b'"' => quoted_end(bytes, at),
        b'{' | b'~' => {
            let open = if bytes[at] == b'~' { at + 1 } else { at };
            if bytes.get(open) != Some(&b'{') {
                return word_end(bytes, at);
            }
            let close = open + bytes[open..].iter().position(|b| *b == b'}')?;
            let digits = std::str::from_utf8(&bytes[open + 1..close]).ok()?;
            let len: usize = digits.trim_end_matches(['+', '-']).parse().ok()?;
            let start = close + 1 + bytes[close + 1..].iter().position(|b| *b == b'\n')? + 1;
            let end = start + len;
            (end <= bytes.len()).then_some(end)
        }
        _ => word_end(bytes, at),
    }
}

/// Where an atom that starts at `at` ends, its `[…]` section included.
fn word_end(bytes: &[u8], at: usize) -> Option<usize> {
    let mut i = at;
    let mut in_section = false;
    while let Some(&b) = bytes.get(i) {
        match b {
            b'\r' | b'\n' => break,
            b'[' => in_section = true,
            b']' => in_section = false,
            b' ' | b'(' | b')' if !in_section => break,
            _ => {}
        }
        i += 1;
    }
    (i > at).then_some(i)
}

fn quoted_end(bytes: &[u8], at: usize) -> Option<usize> {
    let mut i = at + 1;
    loop {
        match *bytes.get(i)? {
            b'\\' => i += 2,
            b'"' => return Some(i + 1),
            b'\r' | b'\n' => return None,
            _ => i += 1,
        }
    }
}

/// An astring's text: a quoted string unescaped, a literal's bytes, or an
/// atom.
fn astring(token: &[u8]) -> Option<String> {
    let bytes = match token.first()? {
        b'"' => {
            let inner = token.get(1..token.len().checked_sub(1)?)?;
            let mut out = Vec::with_capacity(inner.len());
            let mut escaped = false;
            for &b in inner {
                if escaped || b != b'\\' {
                    out.push(b);
                    escaped = false;
                } else {
                    escaped = true;
                }
            }
            out
        }
        b'{' | b'~' => {
            let start = token.iter().position(|b| *b == b'\n')? + 1;
            token[start..].to_vec()
        }
        _ => token.to_vec(),
    };
    String::from_utf8(bytes).ok()
}

/// `text` as a quoted string.
fn quote(text: &str) -> Vec<u8> {
    let mut out = Vec::with_capacity(text.len() + 2);
    out.push(b'"');
    for b in text.bytes() {
        if b == b'"' || b == b'\\' {
            out.push(b'\\');
        }
        out.push(b);
    }
    out.push(b'"');
    out
}

/// The `X-GM-MSGID` of a message whose Dovecot GUID is `guid`: the same in
/// every mailbox and across a UIDVALIDITY change, as Gmail's. FNV-1a, kept
/// below 2^63 so that a signed 64-bit integer holds it, never 0.
pub fn gmail_msgid(guid: &str) -> u64 {
    let mut hash: u64 = 0xcbf2_9ce4_8422_2325;
    for byte in guid.bytes() {
        hash ^= u64::from(byte);
        hash = hash.wrapping_mul(0x0000_0100_0000_01b3);
    }
    (hash >> 1).max(1)
}

const BASE64: &[u8; 64] = b"ABCDEFGHIJKLMNOPQRSTUVWXYZabcdefghijklmnopqrstuvwxyz0123456789+/";

/// Standard base64, padded, as SASL has it.
pub fn base64_encode(bytes: &[u8]) -> String {
    let mut out = String::with_capacity(bytes.len().div_ceil(3) * 4);
    for chunk in bytes.chunks(3) {
        let n = chunk
            .iter()
            .enumerate()
            .fold(0u32, |n, (i, b)| n | u32::from(*b) << (16 - 8 * i));
        for i in 0..4 {
            if i <= chunk.len() {
                out.push(char::from(BASE64[(n >> (18 - 6 * i) & 63) as usize]));
            } else {
                out.push('=');
            }
        }
    }
    out
}

/// `None` for anything but padded standard base64.
pub fn base64_decode(text: &str) -> Option<Vec<u8>> {
    let text = text.as_bytes();
    if !text.len().is_multiple_of(4) {
        return None;
    }
    let mut out = Vec::with_capacity(text.len() / 4 * 3);
    for chunk in text.chunks(4) {
        let pad = chunk.iter().rev().take_while(|b| **b == b'=').count();
        if pad > 2 {
            return None;
        }
        let mut n = 0u32;
        for (i, b) in chunk[..4 - pad].iter().enumerate() {
            let v = BASE64.iter().position(|c| c == b)? as u32;
            n |= v << (18 - 6 * i);
        }
        for i in 0..3 - pad {
            out.push((n >> (16 - 8 * i)) as u8);
        }
    }
    Some(out)
}

#[cfg(test)]
mod tests {
    use super::*;

    fn settings() -> Settings {
        Gmail::new(Locale::French).settings()
    }

    fn piece(text: &str) -> Piece {
        Piece::whole(text.as_bytes().to_vec())
    }

    fn sent(outs: Vec<Out>) -> String {
        match &outs[..] {
            [Out::Server(bytes)] => String::from_utf8(bytes.clone()).unwrap(),
            other => panic!("{other:?}"),
        }
    }

    #[test]
    fn base64_both_ways() {
        for text in ["", "f", "fo", "foo", "foob", "fooba", "foobar"] {
            let encoded = base64_encode(text.as_bytes());
            assert_eq!(base64_decode(&encoded).unwrap(), text.as_bytes());
        }
        assert_eq!(base64_encode(b"foobar"), "Zm9vYmFy");
        assert_eq!(base64_encode(b"fo"), "Zm8=");
        assert_eq!(base64_decode("Zm9v!mFy"), None);
        assert_eq!(base64_decode("Zm9"), None);
    }

    #[test]
    fn mailbox_names_go_back_to_dovecot() {
        let s = settings();
        let back = |line: &str| String::from_utf8(s.to_dovecot(line.as_bytes(), false)).unwrap();
        assert_eq!(
            back("a1 EXAMINE \"[Gmail]/Tous les messages\"\r\n"),
            "a1 EXAMINE \"Virtual/All\"\r\n"
        );
        assert_eq!(
            back("a2 STATUS [Gmail]/Spam (MESSAGES)\r\n"),
            "a2 STATUS \"Junk\" (MESSAGES)\r\n"
        );
        assert_eq!(
            back("a3 STATUS \"[Gmail]/Messages envoy&AOk-s\" (UIDNEXT)\r\n"),
            "a3 STATUS \"Sent\" (UIDNEXT)\r\n"
        );
        assert_eq!(back("a4 EXAMINE INBOX\r\n"), "a4 EXAMINE INBOX\r\n");
        // In UTF-8, as Gmail: the name in UTF-8 reaches Sent, the modified
        // UTF-7 one no mailbox.
        let back = |line: &str| String::from_utf8(s.to_dovecot(line.as_bytes(), true)).unwrap();
        assert_eq!(
            back("a5 STATUS \"[Gmail]/Messages envoyés\" (UIDNEXT)\r\n"),
            "a5 STATUS \"Sent\" (UIDNEXT)\r\n"
        );
        assert_eq!(
            back("a6 STATUS \"[Gmail]/Messages envoy&AOk-s\" (UIDNEXT)\r\n"),
            "a6 STATUS \"[Gmail]/Messages envoy&AOk-s\" (UIDNEXT)\r\n"
        );
    }

    #[test]
    fn utf8_accept_is_the_layer_s() {
        let mut s = settings();
        let mut session = Session::default();
        // Dovecot enables the rest; the layer adds UTF8=ACCEPT to its words.
        assert_eq!(
            sent(up(
                &mut s,
                &mut session,
                piece("e1 ENABLE UTF8=ACCEPT CONDSTORE QRESYNC\r\n")
            )),
            "e1 ENABLE CONDSTORE QRESYNC\r\n"
        );
        assert!(session.utf8);
        let out = rewrite(&s, &mut session, b"* ENABLED CONDSTORE\r\n".to_vec()).unwrap();
        assert_eq!(out, b"* ENABLED CONDSTORE UTF8=ACCEPT\r\n");
        let out = rewrite(&s, &mut session, b"e1 OK Enabled.\r\n".to_vec()).unwrap();
        assert_eq!(out, b"e1 OK Enabled.\r\n");
        let out = rewrite(
            &s,
            &mut session,
            b"* LIST (\\HasNoChildren \\Sent) \"/\" Sent\r\n".to_vec(),
        )
        .unwrap();
        assert_eq!(
            String::from_utf8(out).unwrap(),
            "* LIST (\\HasNoChildren \\Sent) \"/\" \"[Gmail]/Messages envoyés\"\r\n"
        );
        // Asked alone, the layer answers it.
        let mut session = Session::default();
        let outs = up(&mut s, &mut session, piece("e2 ENABLE UTF8=ACCEPT\r\n"));
        assert_eq!(
            outs,
            [Out::Client(
                b"* ENABLED UTF8=ACCEPT\r\ne2 OK Success\r\n".to_vec()
            )]
        );
        // Dovecot said no `* ENABLED`: the layer says it before the end.
        let mut session = Session::default();
        sent(up(
            &mut s,
            &mut session,
            piece("e3 ENABLE UTF8=ACCEPT CONDSTORE\r\n"),
        ));
        let out = rewrite(&s, &mut session, b"e3 OK Enabled.\r\n".to_vec()).unwrap();
        assert_eq!(out, b"* ENABLED UTF8=ACCEPT\r\ne3 OK Enabled.\r\n");
    }

    #[test]
    fn a_fetch_asks_dovecot_for_what_it_knows() {
        let (line, ask) = fetch_command(
            b"a1 UID FETCH 1:* (UID X-GM-MSGID X-GM-THRID X-GM-LABELS \
              BODY.PEEK[HEADER.FIELDS (SUBJECT FROM)] MODSEQ) (CHANGEDSINCE 4)\r\n",
            true,
        )
        .unwrap();
        assert_eq!(
            String::from_utf8(line).unwrap(),
            "a1 UID FETCH 1:* (UID BODY.PEEK[HEADER.FIELDS (SUBJECT FROM)] MODSEQ X-GUID FLAGS \
             X-MAILBOX) (CHANGEDSINCE 4)\r\n"
        );
        assert!(ask.msgid && ask.thrid && ask.labels && !ask.flags);
        let (line, _) = fetch_command(b"a2 fetch 1 x-gm-labels\r\n", false).unwrap();
        assert_eq!(String::from_utf8(line).unwrap(), "a2 fetch 1 (FLAGS)\r\n");
    }

    #[test]
    fn a_fetch_answer_gets_gmail_items_and_keeps_literals() {
        let s = settings();
        let session = Session {
            selected: Some(ALL_MAIL.to_owned()),
            ..Session::default()
        };
        let ask = Ask {
            msgid: true,
            thrid: true,
            labels: true,
            ..Ask::default()
        };
        let answer = b"* 2 FETCH (UID 4 MODSEQ (7) BODY[HEADER.FIELDS (SUBJECT)] {12}\r\n\
            Subject: x\r\n X-GUID 17.M1.host,S=2 FLAGS (\\Seen Projets/&AMk-t&AOk- $Forwarded) \
            X-MAILBOX INBOX)\r\n";
        let out = fetch_answer(&s, &session, ask, answer).unwrap();
        let id = gmail_msgid("17.M1.host,S=2");
        assert_eq!(
            String::from_utf8(out).unwrap(),
            format!(
                "* 2 FETCH (UID 4 MODSEQ (7) BODY[HEADER.FIELDS (SUBJECT)] {{12}}\r\n\
                 Subject: x\r\n X-GM-THRID {id} X-GM-MSGID {id} \
                 X-GM-LABELS (\"\\\\Inbox\" \"Projets/&AMk-t&AOk-\"))\r\n"
            )
        );
    }

    #[test]
    fn xoauth2_refused_then_no() {
        let mut s = settings();
        let mut session = Session::default();
        let ir = base64_encode(b"user=ada@example.com\x01auth=Bearer nope\x01\x01");
        let outs = up(
            &mut s,
            &mut session,
            piece(&format!("a1 AUTHENTICATE XOAUTH2 {ir}\r\n")),
        );
        let [Out::Client(challenge)] = &outs[..] else {
            panic!("{outs:?}")
        };
        let challenge = String::from_utf8_lossy(challenge);
        let json = base64_decode(challenge.trim().strip_prefix("+ ").unwrap()).unwrap();
        assert_eq!(json, XOAUTH2_CHALLENGE.as_bytes());
        let outs = up(&mut s, &mut session, piece("\r\n"));
        assert_eq!(
            outs,
            [Out::Client(
                b"a1 NO [AUTHENTICATIONFAILED] Invalid credentials (Failure)\r\n".to_vec()
            )]
        );
        // What comes next is a command again.
        assert_eq!(
            sent(up(&mut s, &mut session, piece("a2 NOOP\r\n"))),
            "a2 NOOP\r\n"
        );
    }

    #[test]
    fn capabilities_gain_gmail_s() {
        let out =
            capabilities(b"* OK [CAPABILITY IMAP4rev1 SASL-IR AUTH=PLAIN] ready\r\n".to_vec());
        assert_eq!(
            out,
            b"* OK [CAPABILITY IMAP4rev1 SASL-IR AUTH=PLAIN X-GM-EXT-1 AUTH=XOAUTH2] ready\r\n"
        );
        let out = capabilities(b"* CAPABILITY IMAP4rev1 CONDSTORE\r\n".to_vec());
        assert_eq!(
            out,
            b"* CAPABILITY IMAP4rev1 CONDSTORE X-GM-EXT-1 UTF8=ACCEPT\r\n"
        );
        // Dovecot 2.4's own UTF8=ACCEPT: not before login, once after.
        let out = capabilities(b"* CAPABILITY IMAP4rev1 UTF8=ACCEPT AUTH=PLAIN\r\n".to_vec());
        assert_eq!(
            out,
            b"* CAPABILITY IMAP4rev1 AUTH=PLAIN X-GM-EXT-1 AUTH=XOAUTH2\r\n"
        );
        let out = capabilities(b"* CAPABILITY IMAP4rev1 UTF8=ACCEPT\r\n".to_vec());
        assert_eq!(out, b"* CAPABILITY IMAP4rev1 X-GM-EXT-1 UTF8=ACCEPT\r\n");
    }
}
