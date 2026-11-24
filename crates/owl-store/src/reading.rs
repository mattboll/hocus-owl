//! What readers show beyond a search's list (search-mcp.md, sections 3, 5
//! and 6): a conversation's messages, what a result says of its
//! conversation, attachments by query or by conversation, and the messages
//! a change names. Whether a conversation is set apart for the audience is
//! decided in the SQL, with the search's own `apart`; what a stub hides is
//! the caller's to leave out.

use std::collections::{BTreeSet, HashMap};

use owl_query::Query;
use owl_types::{ConversationId, LocalId};
use rusqlite::types::Value;
use rusqlite::{Connection, OptionalExtension, params, params_from_iter};

use crate::error::StoreError;
use crate::journal::{View, views};
use crate::query::{self, Audience, Built, Filter};
use crate::read::MessageState;
use crate::store::{AttachmentId, TextStatus};

/// Attachments a page holds at most (search-mcp.md, section 6).
pub const MAX_ATTACHMENTS: u32 = 200;
/// Labels and attachments' names a result lists at most, and people.
const LISTED: usize = 20;

/// A name and an address, as a mail's header gives them.
#[derive(Debug, Clone, PartialEq, Eq, PartialOrd, Ord, serde::Serialize, serde::Deserialize)]
pub struct Person {
    pub name: Option<String>,
    pub address: String,
}

/// A message of a conversation, as the store keeps it: what a reader
/// shows besides its text, which is in its file.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct MessageRead {
    pub id: LocalId,
    /// Seconds since the epoch: when the server got it, and the date its
    /// header gives (INTERNALDATE when it gives none; SYNC-90).
    pub internal_date: i64,
    pub date: i64,
    pub subject: String,
    /// The sender as lists show it.
    pub sender: String,
    pub from: Vec<Person>,
    pub to: Vec<Person>,
    pub cc: Vec<Person>,
    /// The user's labels: not Gmail's system ones (`\Inbox`, `\Sent`…).
    pub labels: Vec<String>,
    /// Read and in the inbox, as the user sees them.
    pub view: View,
    pub state: MessageState,
    /// Only its headers are here yet.
    pub headers_only: bool,
    /// The parser could not read it.
    pub parse_failed: bool,
    pub attachments: Vec<AttachmentRead>,
}

/// An attachment, with what lists of attachments show of its message.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct AttachmentRead {
    pub id: AttachmentId,
    pub message: LocalId,
    pub conversation: ConversationId,
    /// The MIME part's number, `2.1`.
    pub part: String,
    pub name: Option<String>,
    pub mime_type: String,
    /// Decoded bytes.
    pub size: u64,
    pub text: TextStatus,
    /// Its message's INTERNALDATE.
    pub date: i64,
    pub from: Option<Person>,
}

/// A conversation's messages, oldest first.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct ConversationRead {
    pub id: ConversationId,
    /// Set apart for the audience: only senders and dates may be shown.
    pub set_apart: bool,
    pub messages: Vec<MessageRead>,
}

/// What a search's result says of its conversation, besides its newest
/// matching message.
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct Summary {
    /// Who wrote in it.
    pub people: Vec<Person>,
    pub labels: Vec<String>,
    /// One of its messages is unread, or in the inbox, as the user sees it.
    pub unread: bool,
    pub in_inbox: bool,
    /// Its attachments' names.
    pub attachments: Vec<String>,
}

/// A message a change names, briefly.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Brief {
    pub id: LocalId,
    pub conversation: ConversationId,
    pub date: i64,
    pub subject: String,
    pub from: Option<Person>,
    pub state: MessageState,
    pub headers_only: bool,
    pub set_apart: bool,
}

/// Whose attachments to list.
#[derive(Debug, Clone, Copy)]
pub enum AttachmentScope<'a> {
    /// The matching messages'.
    Query(&'a Query),
    Conversation(ConversationId),
}

/// Where the next page of attachments starts: newest message first, then
/// by attachment.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct AttachmentCursor {
    snapshot: i64,
    date: i64,
    attachment: i64,
}

impl AttachmentCursor {
    pub fn encode(&self) -> String {
        format!("{}.{}.{}", self.snapshot, self.date, self.attachment)
    }

    pub fn decode(text: &str) -> Option<AttachmentCursor> {
        let mut parts = text.split('.').map(str::parse::<i64>);
        let cursor = AttachmentCursor {
            snapshot: parts.next()?.ok()?,
            date: parts.next()?.ok()?,
            attachment: parts.next()?.ok()?,
        };
        parts.next().is_none().then_some(cursor)
    }
}

#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct AttachmentPage {
    pub attachments: Vec<AttachmentRead>,
    pub next: Option<AttachmentCursor>,
    /// The conversation asked for is set apart for the audience: nothing
    /// is listed.
    pub set_apart: bool,
}

/// The messages of a conversation, `None` when there is none such.
pub(crate) fn conversation(
    db: &Connection,
    id: ConversationId,
    audience: &Audience,
) -> Result<Option<ConversationRead>, StoreError> {
    let ids = members(db, id)?;
    if ids.is_empty() {
        return Ok(None);
    }
    let set_apart = !query::apart_among(db, audience, &[id.key()])?.is_empty();
    let views = views(db, &ids)?;
    let mut messages = Vec::with_capacity(ids.len());
    for message in ids {
        if let Some(read) = message_read(db, message, id, &views)? {
            messages.push(read);
        }
    }
    Ok(Some(ConversationRead {
        id,
        set_apart,
        messages,
    }))
}

/// A conversation's messages, oldest first: its drafts are not among
/// them (writing.md, section 4).
pub(crate) fn members(db: &Connection, id: ConversationId) -> Result<Vec<LocalId>, StoreError> {
    let sql = match id {
        ConversationId::Thread(_) => {
            "SELECT id FROM messages WHERE thread = ?1 AND draft = 0 ORDER BY internal_date, id"
        }
        ConversationId::Message(_) => {
            "SELECT id FROM messages WHERE id = -?1 AND thread IS NULL AND draft = 0"
        }
    };
    let mut statement = db
        .prepare_cached(sql)
        .map_err(StoreError::sqlite("listing a conversation"))?;
    statement
        .query_map(params![id.key()], |r| r.get(0).map(LocalId))
        .and_then(|rows| rows.collect())
        .map_err(StoreError::sqlite("listing a conversation"))
}

fn message_read(
    db: &Connection,
    id: LocalId,
    conversation: ConversationId,
    views: &HashMap<LocalId, View>,
) -> Result<Option<MessageRead>, StoreError> {
    let row = db
        .prepare_cached(
            "SELECT internal_date, coalesce(date, internal_date), subject, sender, state,
                    content = 'headers', parsed = 'failed'
             FROM messages WHERE id = ?1",
        )
        .and_then(|mut s| {
            s.query_row(params![id.0], |r| {
                Ok((
                    r.get::<_, i64>(0)?,
                    r.get::<_, i64>(1)?,
                    r.get::<_, String>(2)?,
                    r.get::<_, String>(3)?,
                    r.get::<_, String>(4)?,
                    r.get::<_, bool>(5)?,
                    r.get::<_, bool>(6)?,
                ))
            })
            .optional()
        })
        .map_err(StoreError::sqlite("reading a message"))?;
    let Some((internal_date, date, subject, sender, state, headers_only, parse_failed)) = row
    else {
        return Ok(None);
    };
    let people = addresses(db, id)?;
    let role = |role: &str| -> Vec<Person> {
        people
            .iter()
            .filter(|(r, _)| r == role)
            .map(|(_, p)| p.clone())
            .collect()
    };
    Ok(Some(MessageRead {
        id,
        internal_date,
        date,
        subject,
        sender,
        from: role("from"),
        to: role("to"),
        cc: role("cc"),
        labels: labels(db, &[id])?,
        view: views.get(&id).copied().unwrap_or_default(),
        state: MessageState::parse(&state).unwrap_or(MessageState::Present),
        headers_only,
        parse_failed,
        attachments: attachments_of(db, id, conversation, internal_date)?,
    }))
}

/// A message's addresses, by role, in the header's order.
fn addresses(db: &Connection, id: LocalId) -> Result<Vec<(String, Person)>, StoreError> {
    let mut statement = db
        .prepare_cached(
            "SELECT role, name, address FROM addresses WHERE message = ?1 ORDER BY rowid",
        )
        .map_err(StoreError::sqlite("reading addresses"))?;
    statement
        .query_map(params![id.0], |r| {
            Ok((
                r.get::<_, String>(0)?,
                Person {
                    name: r.get(1)?,
                    address: r.get(2)?,
                },
            ))
        })
        .and_then(|rows| rows.collect())
        .map_err(StoreError::sqlite("reading addresses"))
}

pub(crate) fn from_of(db: &Connection, id: LocalId) -> Result<Option<Person>, StoreError> {
    db.prepare_cached(
        "SELECT name, address FROM addresses WHERE message = ?1 AND role = 'from'
         ORDER BY rowid LIMIT 1",
    )
    .and_then(|mut s| {
        s.query_row(params![id.0], |r| {
            Ok(Person {
                name: r.get(0)?,
                address: r.get(1)?,
            })
        })
        .optional()
    })
    .map_err(StoreError::sqlite("reading a sender"))
}

/// The user's labels of these messages, each once, in order.
fn labels(db: &Connection, ids: &[LocalId]) -> Result<Vec<String>, StoreError> {
    let mut statement = db
        .prepare_cached("SELECT label FROM labels WHERE message = ?1")
        .map_err(StoreError::sqlite("reading labels"))?;
    let mut out = BTreeSet::new();
    for id in ids {
        let rows: Vec<String> = statement
            .query_map(params![id.0], |r| r.get(0))
            .and_then(|rows| rows.collect())
            .map_err(StoreError::sqlite("reading labels"))?;
        out.extend(rows.into_iter().filter(|l| !l.starts_with('\\')));
    }
    Ok(out.into_iter().collect())
}

fn attachments_of(
    db: &Connection,
    message: LocalId,
    conversation: ConversationId,
    date: i64,
) -> Result<Vec<AttachmentRead>, StoreError> {
    let mut statement = db
        .prepare_cached(
            "SELECT id, part, name, type, size, text_status FROM attachments
             WHERE message = ?1 ORDER BY id",
        )
        .map_err(StoreError::sqlite("listing attachments"))?;
    let rows: Vec<(i64, String, Option<String>, String, i64, String)> = statement
        .query_map(params![message.0], |r| {
            Ok((
                r.get(0)?,
                r.get(1)?,
                r.get(2)?,
                r.get(3)?,
                r.get(4)?,
                r.get(5)?,
            ))
        })
        .and_then(|rows| rows.collect())
        .map_err(StoreError::sqlite("listing attachments"))?;
    let from = from_of(db, message)?;
    Ok(rows
        .into_iter()
        .map(|(id, part, name, mime_type, size, text)| AttachmentRead {
            id: AttachmentId(id),
            message,
            conversation,
            part,
            name,
            mime_type,
            size: size as u64,
            text: TextStatus::parse(&text).unwrap_or(TextStatus::Pending),
            date,
            from: from.clone(),
        })
        .collect())
}

/// What each result says of its conversation, from its messages up to
/// `snapshot`.
pub(crate) fn summaries(
    db: &Connection,
    conversations: &[ConversationId],
    snapshot: i64,
) -> Result<Vec<Summary>, StoreError> {
    let mut out = Vec::with_capacity(conversations.len());
    for id in conversations {
        let ids: Vec<LocalId> = members(db, *id)?
            .into_iter()
            .filter(|m| m.0 <= snapshot)
            .collect();
        let views = views(db, &ids)?;
        let mut people = Vec::new();
        let mut names = BTreeSet::new();
        for message in &ids {
            if let Some(from) = from_of(db, *message)?
                && people.len() < LISTED
                && !people.contains(&from)
            {
                people.push(from);
            }
            let mut statement = db
                .prepare_cached(
                    "SELECT name FROM attachments WHERE message = ?1 AND name IS NOT NULL",
                )
                .map_err(StoreError::sqlite("listing attachments"))?;
            let rows: Vec<String> = statement
                .query_map(params![message.0], |r| r.get(0))
                .and_then(|rows| rows.collect())
                .map_err(StoreError::sqlite("listing attachments"))?;
            names.extend(rows);
        }
        let mut labels = labels(db, &ids)?;
        labels.truncate(LISTED);
        out.push(Summary {
            people,
            labels,
            unread: views.values().any(|v| !v.seen),
            in_inbox: views.values().any(|v| v.inbox),
            attachments: names.into_iter().take(LISTED).collect(),
        });
    }
    Ok(out)
}

/// The messages `ids` names that are still here, briefly.
pub(crate) fn briefs(
    db: &Connection,
    ids: &[LocalId],
    audience: &Audience,
) -> Result<Vec<Brief>, StoreError> {
    let mut statement = db
        .prepare_cached(
            "SELECT coalesce(thread, -id), coalesce(date, internal_date), subject, state,
                    content = 'headers'
             FROM messages WHERE id = ?1",
        )
        .map_err(StoreError::sqlite("reading a message"))?;
    let mut found = Vec::new();
    for id in ids {
        let row: Option<(i64, i64, String, String, bool)> = statement
            .query_row(params![id.0], |r| {
                Ok((r.get(0)?, r.get(1)?, r.get(2)?, r.get(3)?, r.get(4)?))
            })
            .optional()
            .map_err(StoreError::sqlite("reading a message"))?;
        if let Some(row) = row {
            found.push((*id, row));
        }
    }
    let keys: Vec<i64> = found.iter().map(|(_, row)| row.0).collect();
    let apart = query::apart_among(db, audience, &keys)?;
    let mut out = Vec::with_capacity(found.len());
    for (id, (key, date, subject, state, headers_only)) in found {
        out.push(Brief {
            id,
            conversation: ConversationId::from_key(key),
            date,
            subject,
            from: from_of(db, id)?,
            state: MessageState::parse(&state).unwrap_or(MessageState::Present),
            headers_only,
            set_apart: apart.contains(&key),
        });
    }
    Ok(out)
}

/// One attachment, and whether its conversation is set apart for the
/// audience; `None` when there is none such.
pub(crate) fn attachment(
    db: &Connection,
    id: AttachmentId,
    audience: &Audience,
) -> Result<Option<(AttachmentRead, bool)>, StoreError> {
    let row: Option<(i64, i64, i64)> = db
        .query_row(
            "SELECT a.message, coalesce(m.thread, -m.id), m.internal_date
             FROM attachments a JOIN messages m ON m.id = a.message WHERE a.id = ?1",
            params![id.0],
            |r| Ok((r.get(0)?, r.get(1)?, r.get(2)?)),
        )
        .optional()
        .map_err(StoreError::sqlite("finding an attachment"))?;
    let Some((message, key, date)) = row else {
        return Ok(None);
    };
    let conversation = ConversationId::from_key(key);
    let set_apart = !query::apart_among(db, audience, &[key])?.is_empty();
    Ok(attachments_of(db, LocalId(message), conversation, date)?
        .into_iter()
        .find(|a| a.id == id)
        .map(|a| (a, set_apart)))
}

/// A page of attachments, newest message first; never a set-apart
/// conversation's for an agent.
pub(crate) fn attachments(
    db: &Connection,
    scope: AttachmentScope<'_>,
    audience: &Audience,
    limit: u32,
    cursor: Option<AttachmentCursor>,
) -> Result<AttachmentPage, StoreError> {
    let apart = match audience.filter() {
        Filter::Everything => None,
        Filter::Apart { mask, senders } => Some((mask, senders)),
        Filter::Closed => return Ok(AttachmentPage::default()),
    };
    let limit = limit.clamp(1, MAX_ATTACHMENTS) as usize;
    let snapshot = match cursor {
        Some(c) => c.snapshot,
        None => query::snapshot_now(db)?,
    };
    let (ctes, mut bind, exclude) = match scope {
        AttachmentScope::Query(query) => {
            let Built { ctes, bind } = query::build(db, query, apart, snapshot)?;
            let exclude = if apart.is_some() {
                "x.c NOT IN apart"
            } else {
                "1"
            };
            (ctes, bind, exclude)
        }
        AttachmentScope::Conversation(id) => {
            if !query::apart_among(db, audience, &[id.key()])?.is_empty() {
                return Ok(AttachmentPage {
                    set_apart: true,
                    ..AttachmentPage::default()
                });
            }
            let ctes = vec![
                "matched AS (SELECT id, coalesce(thread, -id) AS c FROM messages
                 WHERE coalesce(thread, -id) = ?1 AND id <= ?2 AND draft = 0)"
                    .to_owned(),
            ];
            (
                ctes,
                vec![Value::from(id.key()), Value::from(snapshot)],
                "1",
            )
        }
    };
    let (date, after) = cursor.map_or((i64::MAX, i64::MAX), |c| (c.date, c.attachment));
    bind.push(Value::from(date));
    let d = bind.len();
    bind.push(Value::from(after));
    let a = bind.len();
    let sql = format!(
        "WITH {} SELECT a.id, a.message, x.c, a.part, a.name, a.type, a.size, a.text_status,
                        m.internal_date
         FROM matched x JOIN attachments a ON a.message = x.id JOIN messages m ON m.id = x.id
         WHERE {exclude}
           AND (m.internal_date < ?{d} OR (m.internal_date = ?{d} AND a.id < ?{a}))
         ORDER BY m.internal_date DESC, a.id DESC LIMIT {}",
        ctes.join(", "),
        limit + 1,
    );
    let mut statement = db
        .prepare(&sql)
        .map_err(StoreError::sqlite("preparing a list of attachments"))?;
    type Row = (
        i64,
        i64,
        i64,
        String,
        Option<String>,
        String,
        i64,
        String,
        i64,
    );
    let rows: Vec<Row> = statement
        .query_map(params_from_iter(&bind), |r| {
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
        .map_err(StoreError::sqlite("listing attachments"))?;
    drop(statement);
    let mut page = AttachmentPage::default();
    for (id, message, key, part, name, mime_type, size, text, date) in
        rows.into_iter().take(limit + 1)
    {
        if page.attachments.len() == limit {
            if let Some(last) = page.attachments.last() {
                page.next = Some(AttachmentCursor {
                    snapshot,
                    date: last.date,
                    attachment: last.id.0,
                });
            }
            break;
        }
        page.attachments.push(AttachmentRead {
            id: AttachmentId(id),
            message: LocalId(message),
            conversation: ConversationId::from_key(key),
            part,
            name,
            mime_type,
            size: size as u64,
            text: TextStatus::parse(&text).unwrap_or(TextStatus::Pending),
            date,
            from: from_of(db, LocalId(message))?,
        });
    }
    Ok(page)
}
