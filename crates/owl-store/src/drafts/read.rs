//! What readers show of drafts and the outbox (writing.md, sections 8 and
//! 9): the store with them applied. A draft saved here shows at once in
//! Brouillons and on its conversation; a `\Draft` written elsewhere shows
//! as one too; a send shows from Envoyer on, in its conversation, until
//! the copy brings its message.

use std::collections::HashSet;

use owl_types::{
    Actor, ConversationId, DraftId, DraftMode, DraftState, GmMsgId, LocalId, OutboxId, OutboxState,
    SentCopy, Uid, UidValidity, VersionState, Written,
};
use rusqlite::{Connection, OptionalExtension, Row, params};

use super::{Base, Draft, DraftAttachment, DraftAttachmentId, DraftFields, DraftVersion};
use crate::drafts::OutboxEntry;
use crate::error::StoreError;
use crate::reading::Person;
use crate::store::SNIPPET_CHARS;

/// A draft's conversation's key now, from its stable identity: Gmail's
/// conversation, else the message its root Message-ID names.
const KEY: &str = "CASE
    WHEN d.conversation_gm_thrid IS NOT NULL THEN
        (SELECT t.id FROM threads t WHERE t.gm_thrid = d.conversation_gm_thrid)
    WHEN d.conversation_root IS NOT NULL THEN
        (SELECT coalesce(x.thread, -x.id) FROM messages x
         WHERE x.message_id = d.conversation_root AND x.draft = 0 ORDER BY x.id LIMIT 1)
    END";

/// The message a draft answers, from its stable identity.
const ANSWERED: &str = "CASE
    WHEN d.answered_gm_msgid IS NOT NULL THEN
        (SELECT x.id FROM messages x WHERE x.gm_msgid = d.answered_gm_msgid)
    WHEN d.answered_message_id IS NOT NULL THEN
        (SELECT x.id FROM messages x
         WHERE x.message_id = d.answered_message_id AND x.draft = 0 ORDER BY x.id LIMIT 1)
    END";

/// A `\Draft` message written elsewhere (the phone, the web page), not one
/// of our versions, still on the server and out of its Trash.
pub(super) const ELSEWHERE: &str = "m.draft = 1 AND m.draft_id IS NULL AND m.state = 'present'
    AND NOT EXISTS (SELECT 1 FROM locations l JOIN mailboxes b ON b.id = l.mailbox
                    WHERE l.message = m.id AND b.special_use = '\\Trash')";

fn corrupt(doing: &'static str) -> impl Fn(String) -> StoreError {
    move |what| StoreError::Corrupt { doing, what }
}

fn people(text: &str) -> Result<Vec<Person>, StoreError> {
    serde_json::from_str(text).map_err(|e| corrupt("reading a draft's recipients")(e.to_string()))
}

/// The key of `draft`'s conversation now.
pub(crate) fn key_of(db: &Connection, draft: DraftId) -> Result<Option<i64>, StoreError> {
    db.query_row(
        &format!("SELECT {KEY} FROM drafts d WHERE d.id = ?1"),
        params![draft.0],
        |r| r.get(0),
    )
    .optional()
    .map(Option::flatten)
    .map_err(StoreError::sqlite("reading a draft's conversation"))
}

/// The conversations holding one of our drafts the user sees: a row's
/// chip ("brouillon en cours"), on its third line, which opens it. A
/// draft written elsewhere has no chip yet (the MVP cut: its chips wait
/// for drafts on the server).
pub(crate) fn drafted_conversations(db: &Connection) -> Result<HashSet<i64>, StoreError> {
    let sql = format!(
        "SELECT {KEY} FROM drafts d
         WHERE d.state IN ('open', 'closed', 'conflict', 'gone_elsewhere')"
    );
    let keys: Vec<Option<i64>> = db
        .prepare_cached(&sql)
        .and_then(|mut s| s.query_map([], |r| r.get(0))?.collect())
        .map_err(StoreError::sqlite("reading the conversations with a draft"))?;
    Ok(keys.into_iter().flatten().collect())
}

/// A base, or a version's place, from its columns.
fn base(
    gm: Option<i64>,
    mailbox: Option<String>,
    validity: Option<i64>,
    uid: Option<i64>,
) -> Option<Base> {
    if let Some(gm) = gm {
        return Some(Base::Gmail(GmMsgId(gm as u64)));
    }
    let validity = std::num::NonZeroU32::new(u32::try_from(validity?).ok()?)?;
    Some(Base::Place(Uid {
        mailbox: mailbox?,
        validity: UidValidity(validity),
        uid: std::num::NonZeroU32::new(u32::try_from(uid?).ok()?)?,
    }))
}

pub(crate) fn draft(db: &Connection, id: DraftId) -> Result<Option<Draft>, StoreError> {
    let sql = format!(
        "SELECT d.origin, d.edited_by_user, d.mode, {KEY}, {ANSWERED}, d.from_name,
                d.from_address, d.to_list, d.cc_list, d.bcc_list, d.subject, d.text,
                d.in_reply_to, d.reference_list, d.base_gm_msgid, d.base_mailbox,
                d.base_uidvalidity, d.base_uid, d.changed_since_base, d.state, d.created_at,
                d.saved_at, d.uploaded_at, d.signed, d.formats
         FROM drafts d WHERE d.id = ?1"
    );
    let mut statement = db
        .prepare_cached(&sql)
        .map_err(StoreError::sqlite("reading a draft"))?;
    let draft = statement
        .query_row(params![id.0], |r| Ok(draft_of(id, r)))
        .optional()
        .map_err(StoreError::sqlite("reading a draft"))?;
    let Some(draft) = draft else {
        return Ok(None);
    };
    let mut draft = draft?;
    draft.attachments = attachments(db, id)?;
    Ok(Some(draft))
}

fn draft_of(id: DraftId, r: &Row<'_>) -> Result<Draft, StoreError> {
    let get = |e: rusqlite::Error| StoreError::Sqlite {
        doing: "reading a draft",
        error: e,
    };
    let bad = corrupt("reading a draft");
    let origin: String = r.get(0).map_err(get)?;
    let mode: String = r.get(2).map_err(get)?;
    let state: String = r.get(19).map_err(get)?;
    let references: String = r.get(13).map_err(get)?;
    Ok(Draft {
        id,
        origin: Actor::try_from(origin.clone()).map_err(|_| bad(origin))?,
        edited_by_user: r.get(1).map_err(get)?,
        mode: DraftMode::parse(&mode).ok_or_else(|| bad(mode))?,
        conversation: r
            .get::<_, Option<i64>>(3)
            .map_err(get)?
            .map(ConversationId::from_key),
        answered: r.get::<_, Option<i64>>(4).map_err(get)?.map(LocalId),
        from: Person {
            name: r.get(5).map_err(get)?,
            address: r.get(6).map_err(get)?,
        },
        fields: DraftFields {
            to: people(&r.get::<_, String>(7).map_err(get)?)?,
            cc: people(&r.get::<_, String>(8).map_err(get)?)?,
            bcc: people(&r.get::<_, String>(9).map_err(get)?)?,
            subject: r.get(10).map_err(get)?,
            text: r.get(11).map_err(get)?,
            signed: r.get(23).map_err(get)?,
            formats: r.get(24).map_err(get)?,
        },
        in_reply_to: r.get(12).map_err(get)?,
        references: serde_json::from_str(&references).map_err(|e| bad(e.to_string()))?,
        base: base(
            r.get(14).map_err(get)?,
            r.get(15).map_err(get)?,
            r.get(16).map_err(get)?,
            r.get(17).map_err(get)?,
        ),
        changed_since_base: r.get(18).map_err(get)?,
        state: DraftState::parse(&state).ok_or_else(|| bad(state))?,
        created_at: r.get(20).map_err(get)?,
        saved_at: r.get(21).map_err(get)?,
        uploaded_at: r.get(22).map_err(get)?,
        attachments: Vec::new(),
    })
}

fn attachments(db: &Connection, draft: DraftId) -> Result<Vec<DraftAttachment>, StoreError> {
    db.prepare_cached(
        "SELECT id, name, type, size, blob FROM draft_attachments
         WHERE draft = ?1 ORDER BY position",
    )
    .and_then(|mut s| {
        s.query_map(params![draft.0], |r| {
            Ok(DraftAttachment {
                id: DraftAttachmentId(r.get(0)?),
                name: r.get(1)?,
                mime_type: r.get(2)?,
                size: r.get::<_, i64>(3)? as u64,
                blob: r.get(4)?,
            })
        })?
        .collect()
    })
    .map_err(StoreError::sqlite("reading a draft's attachments"))
}

pub(crate) fn versions(db: &Connection, draft: DraftId) -> Result<Vec<DraftVersion>, StoreError> {
    type Fields = (
        u32,
        String,
        String,
        i64,
        i64,
        u32,
        String,
        (Option<i64>, Option<String>, Option<i64>, Option<i64>),
        String,
        Option<i64>,
        Option<i64>,
    );
    let rows: Vec<Fields> = db
        .prepare_cached(
            "SELECT v.number, v.message_id, v.blob, v.size, v.saved_at, v.words, v.written,
                    v.gm_msgid, v.mailbox, v.uidvalidity, v.uid, v.state, v.record,
                    (SELECT m.id FROM messages m WHERE m.draft_id = v.draft
                       AND m.message_id IN (v.message_id, '<' || v.message_id || '>')
                     ORDER BY m.id LIMIT 1)
             FROM draft_versions v WHERE v.draft = ?1 ORDER BY v.number",
        )
        .and_then(|mut s| {
            s.query_map(params![draft.0], |r| {
                Ok((
                    r.get(0)?,
                    r.get(1)?,
                    r.get(2)?,
                    r.get(3)?,
                    r.get(4)?,
                    r.get(5)?,
                    r.get(6)?,
                    (r.get(7)?, r.get(8)?, r.get(9)?, r.get(10)?),
                    r.get(11)?,
                    r.get(12)?,
                    r.get(13)?,
                ))
            })?
            .collect()
        })
        .map_err(StoreError::sqlite("reading a draft's versions"))?;
    let bad = corrupt("reading a draft's versions");
    rows.into_iter()
        .map(
            |(
                number,
                message_id,
                blob,
                size,
                saved_at,
                words,
                written,
                place,
                state,
                record,
                m,
            )| {
                Ok(DraftVersion {
                    number,
                    message_id,
                    blob,
                    size: size as u64,
                    saved_at,
                    words,
                    written: Written::parse(&written).ok_or_else(|| bad(written.clone()))?,
                    server: base(place.0, place.1, place.2, place.3),
                    state: VersionState::parse(&state).ok_or_else(|| bad(state.clone()))?,
                    record: record.map(crate::RecordId),
                    message: m.map(LocalId),
                })
            },
        )
        .collect()
}

/// Which draft a row of Brouillons is.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub enum DraftRef {
    Ours(DraftId),
    /// A `\Draft` written on the phone or the web page: "écrit ailleurs".
    Elsewhere(LocalId),
}

/// A row of Brouillons, or a draft of a conversation: what its chip and
/// its lines say.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct DraftRow {
    pub draft: DraftRef,
    /// Ours: the user, or the agent that prepared it ("brouillon d'un
    /// agent"); `None` written elsewhere.
    pub origin: Option<Actor>,
    pub edited_by_user: bool,
    /// Ours: a reply's is "accroché à sa conversation", a new message's
    /// "nouveau message".
    pub mode: Option<DraftMode>,
    /// Ours: `conflict` is "changé ailleurs".
    pub state: Option<DraftState>,
    pub conversation: Option<ConversationId>,
    pub to: Vec<Person>,
    pub subject: String,
    /// The text's start, white space as single spaces.
    pub start: String,
    /// When it was saved, seconds since the epoch.
    pub saved_at: i64,
}

fn start_of(text: &str) -> String {
    text.split_whitespace()
        .flat_map(|word| [" ", word])
        .skip(1)
        .flat_map(str::chars)
        .take(SNIPPET_CHARS)
        .collect()
}

/// Our drafts the user sees and those written elsewhere, newest first; of
/// one conversation only when asked.
pub(crate) fn drafts(
    db: &Connection,
    conversation: Option<ConversationId>,
) -> Result<Vec<DraftRow>, StoreError> {
    let key = conversation.map(ConversationId::key);
    type Ours = (
        i64,
        String,
        bool,
        String,
        String,
        Option<i64>,
        String,
        String,
        String,
        i64,
    );
    let ours: Vec<Ours> = db
        .prepare_cached(&format!(
            "SELECT * FROM (
                 SELECT d.id, d.origin, d.edited_by_user, d.mode, d.state, {KEY} AS c,
                        d.to_list, d.subject, d.text, d.saved_at
                 FROM drafts d
                 WHERE d.state IN ('open', 'closed', 'conflict', 'gone_elsewhere'))
             WHERE ?1 IS NULL OR c = ?1"
        ))
        .and_then(|mut s| {
            s.query_map(params![key], |r| {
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
                    r.get(9)?,
                ))
            })?
            .collect()
        })
        .map_err(StoreError::sqlite("listing the drafts"))?;
    let bad = corrupt("listing the drafts");
    let mut rows = Vec::with_capacity(ours.len());
    for (id, origin, edited, mode, state, c, to, subject, text, saved_at) in ours {
        rows.push(DraftRow {
            draft: DraftRef::Ours(DraftId(id)),
            origin: Some(Actor::try_from(origin.clone()).map_err(|_| bad(origin))?),
            edited_by_user: edited,
            mode: Some(DraftMode::parse(&mode).ok_or_else(|| bad(mode.clone()))?),
            state: Some(DraftState::parse(&state).ok_or_else(|| bad(state.clone()))?),
            conversation: c.map(ConversationId::from_key),
            to: people(&to)?,
            subject,
            start: start_of(&text),
            saved_at,
        });
    }
    let elsewhere: Vec<(i64, i64, String, Option<String>, i64)> = db
        .prepare_cached(&format!(
            "SELECT m.id, coalesce(m.thread, -m.id), m.subject, m.snippet,
                    coalesce(m.date, m.internal_date)
             FROM messages m WHERE {ELSEWHERE} AND (?1 IS NULL OR coalesce(m.thread, -m.id) = ?1)"
        ))
        .and_then(|mut s| {
            s.query_map(params![key], |r| {
                Ok((r.get(0)?, r.get(1)?, r.get(2)?, r.get(3)?, r.get(4)?))
            })?
            .collect()
        })
        .map_err(StoreError::sqlite("listing the drafts written elsewhere"))?;
    let mut to_of = db
        .prepare_cached(
            "SELECT name, address FROM addresses WHERE message = ?1 AND role = 'to'
             ORDER BY rowid",
        )
        .map_err(StoreError::sqlite("reading a draft's recipients"))?;
    for (id, c, subject, snippet, saved_at) in elsewhere {
        let to = to_of
            .query_map(params![id], |r| {
                Ok(Person {
                    name: r.get(0)?,
                    address: r.get(1)?,
                })
            })
            .and_then(|rows| rows.collect())
            .map_err(StoreError::sqlite("reading a draft's recipients"))?;
        rows.push(DraftRow {
            draft: DraftRef::Elsewhere(LocalId(id)),
            origin: None,
            edited_by_user: false,
            mode: None,
            state: None,
            conversation: Some(ConversationId::from_key(c)),
            to,
            subject,
            start: snippet.unwrap_or_default(),
            saved_at,
        });
    }
    rows.sort_by_key(|row| std::cmp::Reverse(row.saved_at));
    Ok(rows)
}

/// The outbox's entries still going (or `only` that one, whatever its
/// state), oldest first, each with its draft's conversation.
pub(crate) fn outbox(
    db: &Connection,
    only: Option<OutboxId>,
) -> Result<Vec<OutboxEntry>, StoreError> {
    type Fields = (
        i64,
        i64,
        String,
        Option<String>,
        Option<String>,
        i64,
        String,
        String,
        String,
        u32,
        Option<String>,
        (i64, Option<i64>, Option<i64>),
        String,
        (Option<i64>, Option<String>),
        Option<i64>,
    );
    let rows: Vec<Fields> = db
        .prepare_cached(&format!(
            "SELECT o.id, o.draft, o.message_id, o.blob, o.blob_with_bcc, o.size,
                    o.envelope_from, o.recipients, o.state, o.attempts, o.words, o.held_at,
                    o.accepted_at, o.sent_at, o.sent_copy, o.sent_message, {KEY},
                    COALESCE(o.copy_from, (SELECT a.address FROM addresses a
                     WHERE a.message = o.sent_message AND a.role = 'from' LIMIT 1))
             FROM outbox o JOIN drafts d ON d.id = o.draft
             WHERE (?1 IS NULL AND o.state NOT IN ('sent', 'cancelled')) OR o.id = ?1
             ORDER BY o.id"
        ))
        .and_then(|mut s| {
            s.query_map(params![only.map(|e| e.0)], |r| {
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
                    r.get(9)?,
                    r.get(10)?,
                    (r.get(11)?, r.get(12)?, r.get(13)?),
                    r.get(14)?,
                    (r.get(15)?, r.get(17)?),
                    r.get(16)?,
                ))
            })?
            .collect()
        })
        .map_err(StoreError::sqlite("reading the outbox"))?;
    let bad = corrupt("reading the outbox");
    rows.into_iter()
        .map(
            |(
                id,
                draft,
                message_id,
                blob,
                blob_with_bcc,
                size,
                from,
                recipients,
                state,
                attempts,
                words,
                (held_at, accepted_at, sent_at),
                sent_copy,
                (sent_message, copy_from),
                c,
            )| {
                Ok(OutboxEntry {
                    id: OutboxId(id),
                    draft: DraftId(draft),
                    message_id,
                    blob,
                    blob_with_bcc,
                    size: size as u64,
                    from,
                    recipients: serde_json::from_str(&recipients)
                        .map_err(|e| bad(e.to_string()))?,
                    state: OutboxState::parse(&state).ok_or_else(|| bad(state.clone()))?,
                    attempts,
                    words,
                    held_at,
                    accepted_at,
                    sent_at,
                    sent_copy: SentCopy::parse(&sent_copy).ok_or_else(|| bad(sent_copy.clone()))?,
                    sent_message: sent_message.map(LocalId),
                    copy_from,
                    conversation: c.map(ConversationId::from_key),
                })
            },
        )
        .collect()
}
