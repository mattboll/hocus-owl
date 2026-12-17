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
//! - Gmail's writes: labels stored on All Mail's UIDs, the Trash and Spam
//!   and back ([`writes`]).
//! - Drafts ([`drafts`]): an `APPEND` to Drafts threaded by its
//!   references, `UID SEARCH X-GM-RAW "rfc822msgid:…"`, an expunge in
//!   Drafts that leaves the draft, "the phone" replacing a draft as Gmail's
//!   web page does.
//!
//! The layer sits between the faults: a command meets the faults first, as
//! the client wrote it; an answer meets them last, as the client reads it.
//! So both combine.

use std::collections::HashMap;

use crate::dovecot::{ALL_MAIL, Dovecot, PASSWORD, USER};
use crate::proxy::{Piece, Proxy};
use crate::tokens::Tokens;

mod answers;
mod backstage;
mod codec;
mod drafts;
mod labels;
mod lexer;
mod writes;

use answers::rewrite;

pub use answers::APPENDLIMIT;
pub(crate) use codec::xoauth2_identity;
pub use codec::{base64_decode, base64_encode, gmail_msgid};
pub(crate) use drafts::file;
pub use labels::{keyword_label, label_keyword};
use lexer::{astring, quote, quoted_end, split_items, value_end, word_end};
pub(crate) use writes::{Job, act};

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
            moved: HashMap::new(),
            holds: Vec::new(),
            moving: None,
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
    /// All Mail's UIDs the layer's own moves made former, and the current
    /// one of each message ([`writes`]).
    moved: HashMap<u32, u32>,
    /// New messages whose thread is not set yet: answers wait meanwhile.
    holds: Vec<Hold>,
    /// The connection whose write is moving messages under All Mail:
    /// other connections' commands wait meanwhile, as Gmail's label change
    /// is one step to its other sessions (#189).
    moving: Option<u64>,
}

/// Who holds the layer's answers back while a new message's thread is set
/// (Gmail sets it as it stores the message; the layer can only after
/// Dovecot did). A connection's own answers never wait on its own hold: it
/// is waiting for its `APPEND`'s answer, which releases it.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(crate) enum Hold {
    /// The connection's `APPEND` to Drafts, from its last byte sent to
    /// Dovecot until its answer.
    Conn(u64),
    /// The bench's own filing: the SMTP responder's copy in Sent, "the
    /// phone"'s draft.
    Bench,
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

    /// The `X-GM-THRID` the layer gives the message `msgid`.
    pub fn thread_of(&self, msgid: u64) -> u64 {
        self.proxy.with_gmail(|s| s.thread_of(msgid))
    }

    /// "The phone" replaces the draft `uid` of Drafts with `message`, as
    /// Gmail's web page did in spike 7: a new message, `\Draft \Seen`,
    /// with a new `X-GM-MSGID` in the old one's thread, and the old one
    /// gone (expunged). Its UID in Drafts. No answer tells of the new one
    /// before its thread is set.
    pub fn replace_draft(&self, dovecot: &Dovecot<'_>, uid: u32, message: &[u8]) -> u32 {
        drafts::replace(&self.proxy.layer(), &dovecot.doveadm_handle(), uid, message)
            .unwrap_or_else(|e| panic!("the phone could not replace draft {uid}: {e}"))
    }

    /// "The phone" writes `message` as a draft of its own beside the draft
    /// `uid` of Drafts: a new message, `\Draft \Seen`, with a new
    /// `X-GM-MSGID` in the same thread, the old one left there. Its UID in
    /// Drafts.
    pub fn draft_beside(&self, dovecot: &Dovecot<'_>, uid: u32, message: &[u8]) -> u32 {
        drafts::beside(&self.proxy.layer(), &dovecot.doveadm_handle(), uid, message)
            .unwrap_or_else(|e| panic!("the phone could not write beside draft {uid}: {e}"))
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
    /// A write the layer does on its own connection ([`act`]), out of the
    /// proxy's lock; then what it gives goes on.
    Act(Job),
    /// The layer's `NOOP` for Dovecot ([`resync`]): what follows waits for
    /// its answer, as Dovecot delays a `NOOP`'s sync behind the commands
    /// that follow it.
    Resync(Vec<u8>),
}

/// What the layer makes of a piece of an answer: whole answers for the
/// client, and a write to do ([`act`]) once they are sent.
#[derive(Debug, Default)]
pub(crate) struct Down {
    pub(crate) pieces: Vec<Piece>,
    pub(crate) act: Option<Job>,
}

/// One connection's state in the layer.
#[derive(Debug, Default)]
pub(crate) struct Session {
    /// The proxy's number for the connection.
    conn: u64,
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
    /// The client uses CONDSTORE: answers to a `STORE` give `MODSEQ`.
    condstore: bool,
    /// The tag of an `APPEND` to Drafts whose message is still being
    /// sent.
    appending: Option<String>,
    /// Another connection's write moved messages under All Mail since this
    /// session's last command ([`resync`]).
    stale: bool,
    /// `NOOP`s the layer sent for [`resync`], for their tags.
    resyncs: u32,
}

impl Session {
    pub(crate) fn new(conn: u64) -> Session {
        Session {
            conn,
            ..Session::default()
        }
    }

    /// The answer to a command the layer sent is read as `pending` says.
    pub(crate) fn expect(&mut self, tag: String, pending: Pending) {
        self.pending.push((tag, pending));
    }

    /// Another connection's write moved messages under All Mail.
    pub(crate) fn moved_elsewhere(&mut self) {
        self.stale = true;
    }

    /// Whether the layer's `NOOP` ([`resync`]) waits for its answer.
    pub(crate) fn resyncing(&self) -> bool {
        self.pending
            .iter()
            .any(|(_, p)| matches!(p, Pending::Resync))
    }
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
pub(crate) enum Pending {
    Select(String),
    Unselect,
    /// A `FETCH`, or a `STORE` whose answers are `FETCH`es, with All Mail's
    /// current UIDs to give back as the client named them (current,
    /// former).
    Fetch(Ask, Vec<(u32, u32)>),
    /// A `NOOP` in a write's place: once answered, the layer does the write
    /// ([`act`]).
    Sync(Job),
    /// The answer replaced by the layer's own.
    Replace(Vec<u8>),
    /// The layer's own `NOOP` before a client's command ([`resync`]): its
    /// tagged answer is the layer's only.
    Resync,
    /// A `UID MOVE`, the UIDs of its `COPYUID` to give back (current,
    /// former).
    Move(Vec<(u32, u32)>),
    /// An `ENABLE` that asked for `UTF8=ACCEPT` too, which Dovecot is not
    /// asked: the layer adds it to Dovecot's `* ENABLED`, or says it
    /// before the tagged answer when Dovecot gave none.
    Enable {
        announced: bool,
    },
    /// An `APPEND` to Drafts: once answered, the layer threads the new
    /// draft by its references ([`drafts`]). `holding` once its message
    /// is all sent ([`Hold::Conn`]).
    Append {
        holding: bool,
    },
}

/// What a client's `FETCH` asked for.
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq)]
pub(crate) struct Ask {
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

    fn thread_of(&self, msgid: u64) -> u64 {
        self.threads.get(&msgid).copied().unwrap_or(msgid)
    }

    /// The message `new` joins the thread of `reference`.
    pub(crate) fn join(&mut self, new: u64, reference: u64) {
        let thrid = self.thread_of(reference);
        self.threads.insert(new, thrid);
    }

    pub(crate) fn hold(&mut self, hold: Hold) {
        self.holds.push(hold);
    }

    /// One `hold` released.
    pub(crate) fn release(&mut self, hold: Hold) {
        if let Some(i) = self.holds.iter().position(|h| *h == hold) {
            self.holds.remove(i);
        }
    }

    /// Every `hold` released: its connection ended.
    pub(crate) fn release_all(&mut self, hold: Hold) {
        self.holds.retain(|h| *h != hold);
    }

    /// Whether answers to `conn` wait: someone else holds them.
    pub(crate) fn waits(&self, conn: u64) -> bool {
        !self.holds.is_empty() && !self.holds.contains(&Hold::Conn(conn))
    }

    /// Whether `conn`'s commands wait: another connection's write is
    /// moving messages under All Mail.
    pub(crate) fn moving_for(&self, conn: u64) -> bool {
        self.moving.is_some_and(|c| c != conn)
    }

    /// `conn`'s write starts moving messages under All Mail, or `None`
    /// once it is done.
    pub(crate) fn set_moving(&mut self, conn: Option<u64>) {
        self.moving = conn;
    }

    /// The layer's own moves gave All Mail's message `old` the UID `new`.
    pub(crate) fn moved(&mut self, moves: &[(u32, u32)]) {
        for (old, new) in moves {
            for current in self.moved.values_mut() {
                if current == old {
                    *current = *new;
                }
            }
            self.moved.insert(*old, *new);
        }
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
    let resync = resync(session, &piece);
    let mut outs = command_up(settings, session, piece);
    if let Some(noop) = resync {
        outs.insert(0, Out::Resync(noop));
    }
    outs
}

/// A `NOOP` for Dovecot before the client's command, when another
/// connection moved messages under All Mail since its last one (#189).
/// Dovecot's virtual All Mail shows a session the move's new UID before
/// that session can read it, and answers both UIDs empty until it syncs
/// whole; the `NOOP` syncs it, so the command finds the message at one of
/// them, as on Gmail, where the UID stays. Not Gmail's: the session hears
/// `EXPUNGE` and `EXISTS` (writes.rs).
fn resync(session: &mut Session, piece: &Piece) -> Option<Vec<u8>> {
    if !session.stale || piece.literal || !piece.starts_line {
        return None;
    }
    if !matches!(session.sasl, Sasl::None) {
        return None;
    }
    let (_, command) = crate::proxy::command(&piece.bytes)?;
    session.stale = false;
    if session.selected.as_deref() != Some(ALL_MAIL)
        || matches!(command.as_str(), "NOOP" | "SELECT" | "EXAMINE" | "LOGOUT")
    {
        return None;
    }
    session.resyncs += 1;
    let tag = format!("layer-resync{}", session.resyncs);
    session.pending.push((tag.clone(), Pending::Resync));
    Some(line(&format!("{tag} NOOP")))
}

fn command_up(settings: &mut Settings, session: &mut Session, piece: Piece) -> Vec<Out> {
    if piece.literal {
        return vec![Out::Server(piece.bytes)];
    }
    if !piece.starts_line {
        if piece.ends {
            drafts::append_sent(settings, session);
        }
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
    let upper = text.to_ascii_uppercase();
    if ["CONDSTORE", "QRESYNC", "MODSEQ", "CHANGEDSINCE"]
        .iter()
        .any(|w| upper.contains(w))
    {
        session.condstore = true;
    }
    let all_mail = session.selected.as_deref() == Some(ALL_MAIL);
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
        // Gmail keeps a draft expunged from Drafts, `\Deleted` (spike 7).
        ("EXPUNGE" | "UID EXPUNGE", _) if session.selected.as_deref() == Some("Drafts") => {
            vec![answer(&tag, "OK", "Success")]
        }
        ("CLOSE", _) if session.selected.as_deref() == Some("Drafts") => {
            session.pending.push((tag.clone(), Pending::Unselect));
            vec![Out::Server(line(&format!("{tag} UNSELECT")))]
        }
        ("UNSELECT" | "CLOSE", _) => {
            session.pending.push((tag, Pending::Unselect));
            vec![Out::Server(piece.bytes)]
        }
        ("APPEND", _) => {
            let bytes = settings.to_dovecot(&piece.bytes, session.utf8);
            if mailbox_argument(&bytes).as_deref() == Some("Drafts") {
                session
                    .pending
                    .push((tag.clone(), Pending::Append { holding: false }));
                session.appending = Some(tag);
            }
            vec![Out::Server(bytes)]
        }
        ("SEARCH" | "UID SEARCH", _) if upper.contains("X-GM-RAW") => {
            match drafts::raw_search(&piece.bytes) {
                Ok(bytes) => vec![Out::Server(settings.to_dovecot(&bytes, session.utf8))],
                Err(words) => vec![answer(&tag, "NO", &words)],
            }
        }
        ("FETCH" | "UID FETCH", _) => {
            let (bytes, back) = if all_mail && command == "UID FETCH" {
                current_uids(settings, &piece.bytes)
            } else {
                (piece.bytes, Vec::new())
            };
            match fetch_command(&bytes, all_mail) {
                Some((bytes, ask)) => {
                    session.pending.push((tag, Pending::Fetch(ask, back)));
                    vec![Out::Server(bytes)]
                }
                None => vec![Out::Server(bytes)],
            }
        }
        ("UID STORE", _) => {
            let store = writes::store_command(&piece.bytes, session.utf8);
            if !all_mail {
                if let writes::Store::Labels(_) = store {
                    let words = "[CANNOT] The bench's Gmail layer stores labels in All Mail only";
                    return vec![answer(&tag, "NO", words)];
                }
                // Read for its `[MODIFIED]` ([`modified_answer`]).
                session
                    .pending
                    .push((tag, Pending::Fetch(Ask::UNSOLICITED, Vec::new())));
                return vec![Out::Server(piece.bytes)];
            }
            let (bytes, back) = current_uids(settings, &piece.bytes);
            match store {
                writes::Store::Labels(labels) => {
                    let what = writes::What::Labels(labels);
                    let Some(job) = job(session, &tag, what, &bytes, back) else {
                        return vec![Out::Server(bytes)];
                    };
                    session.pending.push((tag.clone(), Pending::Sync(job)));
                    vec![Out::Server(line(&format!("{tag} NOOP")))]
                }
                writes::Store::Refused(words) => vec![answer(&tag, "NO", &words)],
                writes::Store::Dovecot => {
                    session
                        .pending
                        .push((tag, Pending::Fetch(Ask::UNSOLICITED, back)));
                    vec![Out::Server(bytes)]
                }
            }
        }
        ("UID SEARCH", _) if words.len() == 5 && words[3].eq_ignore_ascii_case("X-GM-MSGID") => {
            match (words[4].parse(), session.selected.clone()) {
                (Ok(msgid), Some(mailbox)) => vec![Out::Act(Job {
                    tag,
                    what: writes::What::Search { msgid, mailbox },
                    set: String::new(),
                    back: Vec::new(),
                    utf8: session.utf8,
                    condstore: session.condstore,
                })],
                _ => vec![Out::Server(piece.bytes)],
            }
        }
        ("UID MOVE", _) => {
            let bytes = settings.to_dovecot(&piece.bytes, session.utf8);
            let to = writes::move_destination(&bytes);
            match (session.selected.as_deref(), to.as_deref()) {
                // Dovecot's own move: the labels stay, as on Gmail, and
                // `COPYUID` names All Mail's UIDs, as Gmail's does.
                (Some(ALL_MAIL), Some("Trash" | "Junk")) => {
                    let (bytes, back) = current_uids(settings, &bytes);
                    session.pending.push((tag, Pending::Move(back)));
                    vec![Out::Server(bytes)]
                }
                (Some(from @ ("Trash" | "Junk")), Some(ALL_MAIL)) => {
                    let from = if from == "Junk" { "Junk" } else { "Trash" };
                    match job(
                        session,
                        &tag,
                        writes::What::Untrash { from },
                        &bytes,
                        Vec::new(),
                    ) {
                        Some(job) => vec![Out::Act(job)],
                        None => vec![Out::Server(bytes)],
                    }
                }
                _ => vec![Out::Server(bytes)],
            }
        }
        _ => vec![Out::Server(settings.to_dovecot(&piece.bytes, session.utf8))],
    }
}

/// A piece of an answer from Dovecot: what the client gets, whole answers
/// only, and a write to do when the answer is to a write's first `NOOP`.
pub(crate) fn down(settings: &mut Settings, session: &mut Session, piece: Piece) -> Down {
    session.gathering.extend_from_slice(&piece.bytes);
    if !piece.ends {
        return Down::default();
    }
    let answer = std::mem::take(&mut session.gathering);
    let answer = match drafts::answered(settings, session, answer) {
        Ok(job) => {
            return Down {
                pieces: Vec::new(),
                act: Some(job),
            };
        }
        Err(answer) => answer,
    };
    let synced = session.pending.iter().position(|(tag, pending)| {
        matches!(pending, Pending::Sync(_)) && crate::proxy::is_tagged(&answer, tag)
    });
    if let Some(i) = synced
        && let (_, Pending::Sync(job)) = session.pending.remove(i)
    {
        return Down {
            pieces: Vec::new(),
            act: Some(job),
        };
    }
    let answer = match modified_answer(session, answer) {
        Ok(job) => {
            return Down {
                pieces: Vec::new(),
                act: Some(job),
            };
        }
        Err(answer) => answer,
    };
    Down {
        pieces: rewrite(settings, session, answer)
            .map(Piece::whole)
            .into_iter()
            .collect(),
        act: None,
    }
}

/// Dovecot's tagged answer to a `UID STORE` that names UIDs in
/// `[MODIFIED]`, as RFC 7162 asks: a job that tells them as Gmail does
/// ([`writes::What::Modified`]). Any other answer back as it came.
fn modified_answer(session: &mut Session, answer: Vec<u8>) -> Result<Job, Vec<u8>> {
    let found = session.pending.iter().position(|(tag, pending)| {
        matches!(pending, Pending::Fetch(..)) && crate::proxy::is_tagged(&answer, tag)
    });
    let (Some(i), Some(mailbox)) = (found, session.selected.clone()) else {
        return Err(answer);
    };
    let Some(set) = writes::modified_set(&answer) else {
        return Err(answer);
    };
    let (tag, pending) = session.pending.remove(i);
    let Pending::Fetch(_, back) = pending else {
        session.pending.insert(i, (tag, pending));
        return Err(answer);
    };
    Ok(Job {
        tag,
        what: writes::What::Modified { mailbox, answer },
        set,
        back,
        utf8: session.utf8,
        condstore: session.condstore,
    })
}

/// A write for the layer to do on the UIDs of `line`, a `UID` command.
fn job(
    session: &Session,
    tag: &str,
    what: writes::What,
    line: &[u8],
    back: Vec<(u32, u32)>,
) -> Option<Job> {
    let (start, end) = writes::uid_set(line)?;
    Some(Job {
        tag: tag.to_owned(),
        what,
        set: String::from_utf8_lossy(&line[start..end]).into_owned(),
        back,
        utf8: session.utf8,
        condstore: session.condstore,
    })
}

/// A `UID` command in All Mail with the current UIDs of the former ones it
/// names ([`writes::substitute`]), and each current UID with the former.
fn current_uids(settings: &Settings, line: &[u8]) -> (Vec<u8>, Vec<(u32, u32)>) {
    let Some((start, end)) = writes::uid_set(line) else {
        return (line.to_vec(), Vec::new());
    };
    let set = String::from_utf8_lossy(&line[start..end]);
    let (set, back) = writes::substitute(&set, &settings.moved);
    (writes::with_set(line, &set), back)
}

fn xoauth2(settings: &Settings, session: &mut Session, tag: &str, initial: &str) -> Vec<Out> {
    let accepted =
        xoauth2_identity(initial).filter(|(user, token)| settings.tokens.accepts(user, token));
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

#[cfg(test)]
mod tests {
    use super::answers::{capabilities, expunged_meanwhile, fetch_answer};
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
        let out = fetch_answer(&s, &session, ask, &[], answer).unwrap();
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

    /// Dovecot's word for a message a move took out of All Mail while it
    /// was read (#189): left out, never passed on unreadable.
    #[test]
    fn a_message_expunged_under_a_fetch_is_left_out() {
        let gone = b"* 2 FETCH (UID 5 FLAGS (\\Seen) INTERNALDATE \"01-Jan-1970 00:00:00 +0000\" \
            RFC822.SIZE 0 MODSEQ (16) X-GUID  X-MAILBOX Archive BODY[HEADER.FIELDS (SUBJECT)] NIL)\r\n";
        assert!(expunged_meanwhile(gone));
        assert!(expunged_meanwhile(b"* 2 FETCH (UID 5 X-GUID )\r\n"));
        let mut session = Session {
            selected: Some(ALL_MAIL.to_owned()),
            ..Session::default()
        };
        assert_eq!(
            answers::rewrite(&settings(), &mut session, gone.to_vec()),
            None
        );
        let here = b"* 2 FETCH (UID 4 X-GUID 17.M1.host,S=2 FLAGS (\\Seen) X-MAILBOX INBOX)\r\n";
        assert!(!expunged_meanwhile(here));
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
            b"* CAPABILITY IMAP4rev1 CONDSTORE X-GM-EXT-1 UTF8=ACCEPT APPENDLIMIT=35651584\r\n"
        );
        // Dovecot 2.4's own UTF8=ACCEPT: not before login, once after.
        let out = capabilities(b"* CAPABILITY IMAP4rev1 UTF8=ACCEPT AUTH=PLAIN\r\n".to_vec());
        assert_eq!(
            out,
            b"* CAPABILITY IMAP4rev1 AUTH=PLAIN X-GM-EXT-1 AUTH=XOAUTH2\r\n"
        );
        // Dovecot's own APPENDLIMIT gives way to Gmail's.
        let out =
            capabilities(b"* CAPABILITY IMAP4rev1 UTF8=ACCEPT APPENDLIMIT=2147483647\r\n".to_vec());
        assert_eq!(
            out,
            b"* CAPABILITY IMAP4rev1 X-GM-EXT-1 UTF8=ACCEPT APPENDLIMIT=35651584\r\n"
        );
    }
}
