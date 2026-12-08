//! What a gesture touches (triage.md, section 2): the messages each kind
//! changes in the conversations it names, each with the attributes it
//! changes as they were, which is its undo.

use std::collections::{BTreeMap, BTreeSet, HashMap, HashSet};
use std::fmt;
use std::num::NonZeroU32;

use owl_types::{
    ConversationId, GestureKind, GmMsgId, IMPORTANT_KEYWORD, LocalId, Uid, UidValidity, later_day,
    later_label,
};
use rusqlite::{Connection, OptionalExtension, Transaction, params};
use serde_json::{Map, Value};

use super::view::Waiting;
use super::{INBOX, RecordId, SEEN, bad_row};
use crate::error::StoreError;
use crate::reading::members;

/// What a gesture changes of a message: each one delta on the server.
#[derive(Debug, Clone, PartialEq, Eq, PartialOrd, Ord, Hash)]
pub enum Attribute {
    /// `\Seen`.
    Seen,
    /// In the inbox: Gmail's `\Inbox` label, or a place in INBOX.
    Inbox,
    /// In the Trash.
    Trash,
    /// In `\Junk`: Spam (spam.md, section 4).
    Junk,
    /// A Gmail label; elsewhere, the keyword (the mark's `$Important`) or
    /// the folder (a Plus tard day's) of that name.
    Label(String),
}

impl Attribute {
    /// Its key in a target's JSON.
    fn key(&self) -> String {
        match self {
            Attribute::Seen => "seen".to_owned(),
            Attribute::Inbox => "inbox".to_owned(),
            Attribute::Trash => "trash".to_owned(),
            Attribute::Junk => "junk".to_owned(),
            Attribute::Label(name) => format!("label:{name}"),
        }
    }

    fn parse(key: &str) -> Option<Attribute> {
        match key {
            "seen" => Some(Attribute::Seen),
            "inbox" => Some(Attribute::Inbox),
            "trash" => Some(Attribute::Trash),
            "junk" => Some(Attribute::Junk),
            _ => key
                .strip_prefix("label:")
                .map(|name| Attribute::Label(name.to_owned())),
        }
    }
}

impl fmt::Display for Attribute {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.write_str(&self.key())
    }
}

/// What a gesture changes of one message: each attribute as it was. The
/// gesture sets each to the other value; its undo puts it back.
pub type Before = BTreeMap<Attribute, bool>;

/// A target's outcome (section 3).
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum TargetState {
    /// Not sent yet, or sent without an answer seen.
    Waiting,
    Done,
    /// Nothing to do: the message was not where it had to be (SYNC-05).
    Moot,
    /// The server said no, in its words.
    Refused,
}

impl TargetState {
    const ALL: [TargetState; 4] = [
        TargetState::Waiting,
        TargetState::Done,
        TargetState::Moot,
        TargetState::Refused,
    ];

    pub fn as_str(self) -> &'static str {
        match self {
            TargetState::Waiting => "waiting",
            TargetState::Done => "done",
            TargetState::Moot => "moot",
            TargetState::Refused => "refused",
        }
    }

    pub(super) fn parse(s: &str) -> Option<TargetState> {
        TargetState::ALL.into_iter().find(|t| t.as_str() == s)
    }
}

/// A message a record touches, by its stable identity (SYNC-41).
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Target {
    pub message: LocalId,
    pub gm_msgid: Option<GmMsgId>,
    pub before: Before,
    pub state: TargetState,
    /// Where it was sent: resolved at sending, never recorded earlier.
    pub sent_to: Option<Uid>,
    pub modseq: Option<u64>,
    pub words: Option<String>,
}

impl Target {
    /// A target not sent yet; none when it changes nothing.
    pub(super) fn waiting(
        message: LocalId,
        gm_msgid: Option<GmMsgId>,
        before: Before,
    ) -> Option<Target> {
        (!before.is_empty()).then_some(Target {
            message,
            gm_msgid,
            before,
            state: TargetState::Waiting,
            sent_to: None,
            modseq: None,
            words: None,
        })
    }
}

pub(super) fn before_json(before: &Before) -> String {
    let map: Map<String, Value> = before
        .iter()
        .map(|(a, was)| (a.key(), Value::Bool(*was)))
        .collect();
    Value::Object(map).to_string()
}

pub(super) fn parse_before(json: &str) -> Result<Before, StoreError> {
    let bad = bad_row("reading a target's attributes");
    let Value::Object(map) = serde_json::from_str(json).map_err(|e| bad(e.to_string()))? else {
        return Err(bad(json.to_owned()));
    };
    map.into_iter()
        .map(|(key, was)| {
            let attribute = Attribute::parse(&key).ok_or_else(|| bad(key.clone()))?;
            let was = was.as_bool().ok_or_else(|| bad(key))?;
            Ok((attribute, was))
        })
        .collect()
}

pub(super) fn insert_targets(
    tx: &Transaction<'_>,
    record: RecordId,
    targets: &[Target],
) -> Result<(), StoreError> {
    let mut statement = tx
        .prepare_cached(
            "INSERT INTO journal_targets (record, message, gm_msgid, before, state)
             VALUES (?1, ?2, ?3, ?4, ?5)",
        )
        .map_err(StoreError::sqlite("writing a record's targets"))?;
    for t in targets {
        statement
            .execute(params![
                record.0,
                t.message.0,
                t.gm_msgid.map(|g| g.0 as i64),
                before_json(&t.before),
                t.state.as_str(),
            ])
            .map_err(StoreError::sqlite("writing a record's targets"))?;
    }
    Ok(())
}

pub(super) fn read_targets(db: &Connection, record: RecordId) -> Result<Vec<Target>, StoreError> {
    let mut statement = db
        .prepare_cached(
            "SELECT message, gm_msgid, before, state, mailbox, uidvalidity, uid, modseq, words
             FROM journal_targets WHERE record = ?1 ORDER BY message",
        )
        .map_err(StoreError::sqlite("reading a record's targets"))?;
    type Row = (
        i64,
        Option<i64>,
        String,
        String,
        Option<String>,
        Option<i64>,
        Option<i64>,
        Option<i64>,
        Option<String>,
    );
    let rows: Vec<Row> = statement
        .query_map(params![record.0], |r| {
            Ok((
                r.get(0)?,
                r.get(1)?,
                r.get(2)?,
                r.get(3)?,
                r.get(4)?,
                r.get(5)?,
                r.get(6)?,
                r.get(7)?,
                r.get(8)?,
            ))
        })
        .and_then(|rows| rows.collect())
        .map_err(StoreError::sqlite("reading a record's targets"))?;
    rows.into_iter()
        .map(
            |(message, gm, before, state, mailbox, validity, uid, modseq, words)| {
                let sent_to = match (mailbox, validity, uid) {
                    (Some(mailbox), Some(validity), Some(uid)) => Some(uid_of(
                        mailbox,
                        validity,
                        uid,
                        "reading a record's targets",
                    )?),
                    _ => None,
                };
                Ok(Target {
                    message: LocalId(message),
                    gm_msgid: gm.map(|g| GmMsgId(g as u64)),
                    before: parse_before(&before)?,
                    state: TargetState::parse(&state)
                        .ok_or_else(|| bad_row("reading a record's targets")(state.clone()))?,
                    sent_to,
                    modseq: modseq.map(|m| m as u64),
                    words,
                })
            },
        )
        .collect()
}

/// A message as a gesture sees it when it is recorded: the server's state
/// with the records not yet done applied (foundations' rule 9).
#[derive(Debug, Clone)]
pub(super) struct Member {
    pub id: LocalId,
    pub gm_msgid: Option<GmMsgId>,
    /// Its conversation's key, `coalesce(thread, -id)`.
    pub conversation: i64,
    pub(super) date: i64,
    /// Gone from the server, kept here (SYNC-01): nothing to send it.
    gone: bool,
    pub(super) seen: bool,
    pub(super) inbox: bool,
    trash: bool,
    spam: bool,
    pub(super) sent: bool,
    draft: bool,
    /// The names it carries: Gmail's labels, keywords and folders, but the
    /// system's (`\Inbox`, `\Sent`…), which the fields above say. A Plus
    /// tard folder by its label's name ([`later_label`]).
    pub(super) labels: BTreeSet<String>,
}

impl Member {
    pub(super) fn get(&self, attribute: &Attribute) -> bool {
        match attribute {
            Attribute::Seen => self.seen,
            Attribute::Inbox => self.inbox,
            Attribute::Trash => self.trash,
            Attribute::Junk => self.spam,
            Attribute::Label(name) => self.labels.contains(name),
        }
    }

    /// Mail a gesture acts on: on the server, not spam, not a draft
    /// (Sprint 7's).
    fn usable(&self) -> bool {
        !self.gone && !self.spam && !self.draft
    }

    /// The mark's names it carries: on Gmail (an X-GM-MSGID) its labels
    /// among `labels`, elsewhere the keyword `$Important`; never a plain
    /// server's folder of that name.
    fn mark<'a>(&'a self, labels: &'a [String]) -> impl Iterator<Item = &'a str> + 'a {
        let gmail = self.gm_msgid.is_some();
        labels
            .iter()
            .map(String::as_str)
            .filter(move |_| gmail)
            .chain((!gmail).then_some(IMPORTANT_KEYWORD))
            .filter(|name| self.labels.contains(*name))
    }

    /// Mail a gesture other than the Trash's acts on: out of the Trash.
    pub(super) fn live(&self) -> bool {
        self.usable() && !self.trash
    }

    /// Mail "Pas un spam" acts on: in Spam, on the server, not a draft.
    pub(super) fn in_spam(&self) -> bool {
        !self.gone && !self.draft && !self.trash && self.spam
    }

    fn target(&self, before: Before) -> Option<Target> {
        Target::waiting(self.id, self.gm_msgid, before)
    }
}

/// The messages a gesture names: those given, and every message of the
/// conversations given, each once, in order. `Err` names the first that
/// is not in the store.
pub(super) fn named(
    db: &Connection,
    messages: &[LocalId],
    conversations: &[ConversationId],
) -> Result<Result<Vec<LocalId>, Missing>, StoreError> {
    let mut seen = HashSet::new();
    let mut all = Vec::new();
    let mut exists = db
        .prepare_cached("SELECT 1 FROM messages WHERE id = ?1")
        .map_err(StoreError::sqlite("finding a gesture's messages"))?;
    for id in messages {
        let found = exists
            .query_row(params![id.0], |_| Ok(()))
            .optional()
            .map_err(StoreError::sqlite("finding a gesture's messages"))?;
        if found.is_none() {
            return Ok(Err(Missing::Message(*id)));
        }
        if seen.insert(*id) {
            all.push(*id);
        }
    }
    for c in conversations {
        let list = members(db, *c)?;
        if list.is_empty() {
            return Ok(Err(Missing::Conversation(*c)));
        }
        all.extend(list.into_iter().filter(|id| seen.insert(*id)));
    }
    Ok(Ok(all))
}

pub(super) enum Missing {
    Message(LocalId),
    Conversation(ConversationId),
}

/// Each message as a gesture sees it.
pub(super) fn snapshot(db: &Connection, ids: &[LocalId]) -> Result<Vec<Member>, StoreError> {
    let waiting = Waiting::read(db)?;
    let mut row = db
        .prepare_cached(
            "SELECT gm_msgid, coalesce(thread, -id), internal_date, state, flags
             FROM messages WHERE id = ?1",
        )
        .map_err(StoreError::sqlite("reading a gesture's messages"))?;
    let mut labels = db
        .prepare_cached("SELECT label FROM labels WHERE message = ?1")
        .map_err(StoreError::sqlite("reading a gesture's messages"))?;
    let mut places = db
        .prepare_cached(
            "SELECT b.name, b.special_use FROM locations l JOIN mailboxes b ON b.id = l.mailbox
             WHERE l.message = ?1",
        )
        .map_err(StoreError::sqlite("reading a gesture's messages"))?;
    let mut out = Vec::with_capacity(ids.len());
    for id in ids {
        let Some((gm, conversation, date, state, flags)) = row
            .query_row(params![id.0], |r| {
                Ok((
                    r.get::<_, Option<i64>>(0)?,
                    r.get::<_, i64>(1)?,
                    r.get::<_, i64>(2)?,
                    r.get::<_, String>(3)?,
                    r.get::<_, String>(4)?,
                ))
            })
            .optional()
            .map_err(StoreError::sqlite("reading a gesture's messages"))?
        else {
            continue;
        };
        let mut m = Member {
            id: *id,
            gm_msgid: gm.map(|g| GmMsgId(g as u64)),
            conversation,
            date,
            gone: state == "deleted_on_server",
            seen: false,
            inbox: false,
            trash: false,
            spam: false,
            sent: false,
            draft: false,
            labels: BTreeSet::new(),
        };
        for flag in flags.split(' ').filter(|f| !f.is_empty()) {
            match flag {
                SEEN => m.seen = true,
                "\\Draft" => m.draft = true,
                f if f.starts_with('\\') => {}
                keyword => {
                    m.labels.insert(keyword.to_owned());
                }
            }
        }
        let names: Vec<String> = labels
            .query_map(params![id.0], |r| r.get(0))
            .and_then(|rows| rows.collect())
            .map_err(StoreError::sqlite("reading a gesture's messages"))?;
        for label in names {
            match label.as_str() {
                INBOX => m.inbox = true,
                "\\Trash" => m.trash = true,
                "\\Spam" => m.spam = true,
                "\\Sent" => m.sent = true,
                "\\Draft" => m.draft = true,
                l if l.starts_with('\\') => {}
                _ => {
                    m.labels.insert(label);
                }
            }
        }
        let boxes: Vec<(String, Option<String>)> = places
            .query_map(params![id.0], |r| Ok((r.get(0)?, r.get(1)?)))
            .and_then(|rows| rows.collect())
            .map_err(StoreError::sqlite("reading a gesture's messages"))?;
        for (name, special_use) in boxes {
            match special_use.as_deref() {
                Some("\\Trash") => m.trash = true,
                Some("\\Junk") => m.spam = true,
                Some("\\Sent") => m.sent = true,
                Some("\\Drafts") => m.draft = true,
                Some(_) => {}
                None if name.eq_ignore_ascii_case("INBOX") => m.inbox = true,
                None => {
                    m.labels.insert(later_label(&name).unwrap_or(name));
                }
            }
        }
        waiting.apply(&mut m);
        out.push(m);
    }
    Ok(out)
}

impl Waiting {
    fn apply(&self, m: &mut Member) {
        if let Some(v) = self.seen.get(&m.id) {
            m.seen = *v;
        }
        if let Some(v) = self.inbox.get(&m.id) {
            m.inbox = *v;
        }
        if let Some(v) = self.trash.get(&m.id) {
            m.trash = *v;
        }
        if let Some(v) = self.spam.get(&m.id) {
            m.spam = *v;
        }
        for (name, on) in self.labels.get(&m.id).into_iter().flatten() {
            if *on {
                m.labels.insert(name.clone());
            } else {
                m.labels.remove(name);
            }
        }
    }
}

/// What a gesture of `kind` needs besides its targets.
#[derive(Debug, Clone, Copy)]
pub(super) struct Fields<'a> {
    /// The label of `add_label`, `remove_label`, `later` and the mark.
    pub label: Option<&'a str>,
    /// `mark_read`, `mark_unread`: on the mail in Spam instead of the
    /// mail out of it (spam.md, section 3).
    pub spam: bool,
}

/// The messages `kind` changes among `members`, each with the attributes
/// it changes as they are (section 2). A message it would not change is
/// not a target: archiving mail already archived touches nothing, and its
/// undo puts nothing back.
pub(super) fn select(
    db: &Connection,
    kind: GestureKind,
    fields: Fields<'_>,
    members: &[Member],
) -> Result<Vec<Target>, StoreError> {
    let label = || fields.label.map(|l| Attribute::Label(l.to_owned()));
    let side = |m: &Member| if fields.spam { m.in_spam() } else { m.live() };
    let mut targets = Vec::new();
    match kind {
        GestureKind::MarkRead => {
            for m in members.iter().filter(|m| side(m) && !m.seen) {
                targets.extend(m.target(BTreeMap::from([(Attribute::Seen, false)])));
            }
        }
        GestureKind::MarkUnread => {
            // The newest message received of each conversation, never one
            // the user sent (section 2): the phone shows the conversation
            // unread, and so does a plain server's INBOX.
            let mut newest: HashMap<i64, &Member> = HashMap::new();
            for m in members.iter().filter(|m| side(m) && !m.sent) {
                let slot = newest.entry(m.conversation).or_insert(m);
                if (m.date, m.id) > (slot.date, slot.id) {
                    *slot = m;
                }
            }
            for m in members.iter().filter(|m| m.seen) {
                if newest.get(&m.conversation).is_some_and(|n| n.id == m.id) {
                    targets.extend(m.target(BTreeMap::from([(Attribute::Seen, true)])));
                }
            }
        }
        GestureKind::Archive => {
            // Lire et ranger: read, and out of the inbox (confirmed).
            for m in members.iter().filter(|m| m.live()) {
                let mut before = Before::new();
                if m.inbox {
                    before.insert(Attribute::Inbox, true);
                }
                if !m.seen {
                    before.insert(Attribute::Seen, false);
                }
                targets.extend(m.target(before));
            }
        }
        GestureKind::MoveToInbox => {
            for m in members.iter().filter(|m| m.live()) {
                targets.extend(m.target(back_to_inbox(m)));
            }
        }
        GestureKind::Later => {
            let Some(day) = label() else {
                return Ok(targets);
            };
            // Those in the inbox; from outside it (Tout le courrier, a
            // search), the conversation's received mail (section 8).
            let in_inbox: HashSet<i64> = members
                .iter()
                .filter(|m| m.live() && m.inbox)
                .map(|m| m.conversation)
                .collect();
            for m in members.iter().filter(|m| m.live()) {
                let mut before = later_labels(m);
                before.remove(&day);
                let takes = if in_inbox.contains(&m.conversation) {
                    m.inbox
                } else {
                    !m.sent
                };
                if takes {
                    if !m.get(&day) {
                        before.insert(day.clone(), false);
                    }
                    if m.inbox {
                        before.insert(Attribute::Inbox, true);
                    }
                }
                targets.extend(m.target(before));
            }
        }
        GestureKind::AddLabel => {
            if let Some(label) = label() {
                for m in members.iter().filter(|m| m.live() && !m.get(&label)) {
                    targets.extend(m.target(BTreeMap::from([(label.clone(), false)])));
                }
            }
        }
        GestureKind::RemoveLabel => {
            if let Some(label) = label() {
                for m in members.iter().filter(|m| m.live() && m.get(&label)) {
                    targets.extend(m.target(BTreeMap::from([(label.clone(), true)])));
                }
            }
        }
        // The mark's name is the account's; a message carrying the mark
        // under another of its names (the other language's, after a
        // reinstall) is marked already, and "Pas important" takes every
        // one away, or the dot would stay (section 9).
        GestureKind::MarkImportant => {
            if let Some(label) = label() {
                let names = mark_names(db, fields.label)?;
                for m in members.iter().filter(|m| m.live()) {
                    if m.mark(&names).next().is_none() {
                        targets.extend(m.target(BTreeMap::from([(label.clone(), false)])));
                    }
                }
            }
        }
        GestureKind::UnmarkImportant => {
            let names = mark_names(db, fields.label)?;
            for m in members.iter().filter(|m| m.live()) {
                let before: Before = m
                    .mark(&names)
                    .map(|name| (Attribute::Label(name.to_owned()), true))
                    .collect();
                targets.extend(m.target(before));
            }
        }
        GestureKind::Trash => {
            // The record keeps a trashed message's place in the inbox and
            // its other labels (SYNC-03), though Gmail keeps those in the
            // Trash (spike 6).
            for m in members.iter().filter(|m| m.live()) {
                let mut before = BTreeMap::from([(Attribute::Trash, false)]);
                if m.inbox {
                    before.insert(Attribute::Inbox, true);
                }
                for name in &m.labels {
                    before.insert(Attribute::Label(name.clone()), true);
                }
                targets.extend(m.target(before));
            }
        }
        GestureKind::Untrash => {
            // "Remettre": out of the Trash, and back as the user's own
            // `trash` found it.
            for m in members.iter().filter(|m| m.usable() && m.trash) {
                let mut before = BTreeMap::from([(Attribute::Trash, true)]);
                for (attribute, was) in trashed_from(db, m.id)? {
                    if attribute != Attribute::Trash && m.get(&attribute) != was {
                        before.insert(attribute, !was);
                    }
                }
                targets.extend(m.target(before));
            }
        }
        GestureKind::Spam => {
            // Signaler comme spam (spam.md, section 4): the conversation's
            // mail but drafts and the user's own sent, wherever it is but
            // in the Trash or in Spam already. The record keeps its place
            // in the inbox and its labels: a move into Gmail's Spam takes
            // them all (SYNC-03).
            for m in members.iter().filter(|m| m.live() && !m.sent) {
                let mut before = BTreeMap::from([(Attribute::Junk, false)]);
                if m.inbox {
                    before.insert(Attribute::Inbox, true);
                }
                for name in &m.labels {
                    before.insert(Attribute::Label(name.clone()), true);
                }
                targets.extend(m.target(before));
            }
        }
        GestureKind::NotSpam => {
            // Pas un spam: out of Spam, into the inbox, its unread state
            // kept.
            for m in members.iter().filter(|m| m.in_spam()) {
                targets.extend(m.target(BTreeMap::from([
                    (Attribute::Junk, true),
                    (Attribute::Inbox, false),
                ])));
            }
        }
        // A draft's records name a draft, never messages.
        GestureKind::CreateDraft
        | GestureKind::UpdateDraft
        | GestureKind::SaveDraft
        | GestureKind::DiscardDraft => {}
    }
    Ok(targets)
}

/// The mark's names on Gmail ([`crate::important::mark_labels`]) and the
/// one a record gives.
fn mark_names(db: &Connection, given: Option<&str>) -> Result<Vec<String>, StoreError> {
    let mut names = crate::important::mark_labels(db)?;
    if let Some(given) = given.filter(|g| *g != IMPORTANT_KEYWORD && !names.iter().any(|n| n == g))
    {
        names.push(given.to_owned());
    }
    Ok(names)
}

/// The Plus tard labels a message carries, each to remove.
/// What a message back in the inbox changes: its Plus tard labels off,
/// `\Inbox` on unless it is there or only sent.
pub(super) fn back_to_inbox(m: &Member) -> Before {
    let mut before = later_labels(m);
    if !m.inbox && !m.sent {
        before.insert(Attribute::Inbox, false);
    }
    before
}

pub(super) fn later_labels(m: &Member) -> Before {
    m.labels
        .iter()
        .filter(|l| later_day(l).is_some())
        .map(|l| (Attribute::Label(l.clone()), true))
        .collect()
}

/// What the user's last `trash` done on `message` found it with, if one
/// is: what "Remettre" puts back.
fn trashed_from(db: &Connection, message: LocalId) -> Result<Before, StoreError> {
    let before: Option<String> = db
        .query_row(
            "SELECT t.before FROM journal_targets t JOIN journal j ON j.id = t.record
             WHERE t.message = ?1 AND j.kind = 'trash' AND j.actor = 'user'
               AND j.state = 'done' AND t.state = 'done'
             ORDER BY j.id DESC LIMIT 1",
            params![message.0],
            |r| r.get(0),
        )
        .optional()
        .map_err(StoreError::sqlite("reading what a trash found"))?;
    before.map_or(Ok(Before::new()), |b| parse_before(&b))
}

/// A UID from its row's columns; a zero one is a damaged row.
pub(super) fn uid_of(
    mailbox: String,
    validity: i64,
    uid: i64,
    doing: &'static str,
) -> Result<Uid, StoreError> {
    let bad = bad_row(doing);
    Ok(Uid {
        mailbox,
        validity: UidValidity(
            NonZeroU32::new(validity as u32).ok_or_else(|| bad(validity.to_string()))?,
        ),
        uid: NonZeroU32::new(uid as u32).ok_or_else(|| bad(uid.to_string()))?,
    })
}
