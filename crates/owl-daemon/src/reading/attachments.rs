//! `attachments` and `attachment_text` (search-mcp.md, section 5): the
//! attachments a query or a conversation holds, and an attachment's text,
//! extracted again by the confined worker and kept in memory a while.

use std::collections::{HashMap, VecDeque};
use std::sync::Arc;

use owl_link::{
    AttachmentBrief, AttachmentFound, AttachmentTextAnswer, AttachmentsAnswer, NOTE, Problem,
};
use owl_store::{
    AttachmentCursor, AttachmentId, AttachmentRead, AttachmentScope, ConversationId, ReadError,
    TextStatus,
};
use owl_types::{AccountId, AgentName};

use super::{
    DAMAGED, blocking, chars_slice, code, no_conversation, old_cursor, page_limit, parse_query,
    person, set_apart, set_apart_on_the_way, store_problem, target, utc,
};
use crate::daemon::Daemon;

/// An attachment's characters a call gives at most.
const TEXT_CHARS: usize = 100_000;
/// The attachments' texts kept in memory, the oldest first to go.
const TEXTS_KEPT: usize = 64 << 20;

/// The last attachments' texts, at most [`TEXTS_KEPT`] bytes.
#[derive(Debug, Default)]
pub(super) struct Texts {
    order: VecDeque<(AccountId, i64)>,
    texts: HashMap<(AccountId, i64), Arc<str>>,
    bytes: usize,
}

impl Texts {
    fn get(&self, key: &(AccountId, i64)) -> Option<Arc<str>> {
        self.texts.get(key).cloned()
    }

    fn keep(&mut self, key: (AccountId, i64), text: Arc<str>) {
        if text.len() > TEXTS_KEPT || self.texts.contains_key(&key) {
            return;
        }
        self.bytes += text.len();
        self.order.push_back(key.clone());
        self.texts.insert(key, text);
        while self.bytes > TEXTS_KEPT {
            let Some(old) = self.order.pop_front() else {
                break;
            };
            if let Some(gone) = self.texts.remove(&old) {
                self.bytes -= gone.len();
            }
        }
    }
}

fn text_word(status: TextStatus) -> &'static str {
    match status {
        TextStatus::Text => "available",
        TextStatus::Pending => "pending",
        TextStatus::NoText => "none",
        TextStatus::TooLarge => "too_large",
        TextStatus::Bomb | TextStatus::WorkerDied | TextStatus::TimedOut => "unreadable",
    }
}

pub(super) fn brief(a: &AttachmentRead) -> AttachmentBrief {
    AttachmentBrief {
        attachment: a.id.0,
        name: a.name.clone(),
        mime_type: a.mime_type.clone(),
        size: a.size,
        text: text_word(a.text).to_owned(),
    }
}

/// What an `attachments` call lists: a query's or a conversation's, as the
/// request asked; anything else is refused once the account is known.
pub(super) enum Scope {
    Query(String),
    Conversation(String),
    Unclear,
}

impl Scope {
    pub(super) fn of(query: Option<String>, conversation: Option<String>) -> Scope {
        match (query, conversation) {
            (Some(query), None) => Scope::Query(query),
            (None, Some(conversation)) => Scope::Conversation(conversation),
            _ => Scope::Unclear,
        }
    }
}

pub(super) async fn attachments(
    daemon: &Arc<Daemon>,
    agent: Option<&AgentName>,
    account: &str,
    scope: Scope,
    limit: Option<u32>,
    cursor: Option<String>,
) -> Result<AttachmentsAnswer, Problem> {
    let limit = page_limit(limit, "attachments")?;
    let target = target(daemon, agent, account)?;
    let cursor = match cursor {
        Some(text) => Some(AttachmentCursor::decode(&text).ok_or_else(old_cursor)?),
        None => None,
    };
    enum Parsed {
        Query(owl_query::Query),
        Conversation(ConversationId),
    }
    let scope = match scope {
        Scope::Query(query) => Parsed::Query(parse_query(&query)?),
        Scope::Conversation(conversation) => Parsed::Conversation(
            ConversationId::parse(&conversation)
                .ok_or_else(|| no_conversation(target.name(), &conversation))?,
        ),
        Scope::Unclear => {
            return Err(Problem::new(
                owl_link::code::BAD_REQUEST,
                "Give either a query or a conversation, not both.",
            ));
        }
    };
    blocking(move || {
        let reader = target.open()?;
        let scope_ref = match &scope {
            Parsed::Query(q) => AttachmentScope::Query(q),
            Parsed::Conversation(c) => AttachmentScope::Conversation(*c),
        };
        let page = reader
            .attachments(scope_ref, &target.audience, limit, cursor)
            .map_err(|e| store_problem(target.name(), e))?;
        if page.set_apart {
            return Err(set_apart(target.name()));
        }
        Ok(AttachmentsAnswer {
            note: NOTE.to_owned(),
            account: target.id().clone(),
            attachments: page
                .attachments
                .iter()
                .map(|a| AttachmentFound {
                    attachment: a.id.0,
                    conversation: a.conversation.to_string(),
                    message: a.message.0,
                    name: a.name.clone(),
                    mime_type: a.mime_type.clone(),
                    size: a.size,
                    from: a.from.clone().map(person),
                    date: utc(a.date),
                    text: text_word(a.text).to_owned(),
                })
                .collect(),
            next_cursor: page.next.map(|c| c.encode()),
        })
    })
    .await
}

/// Why an attachment has no text, whether its index entry or the worker
/// said so.
const NO_TEXT: &str =
    "This attachment has no text to read: an image, or a kind of file Hocus Owl does not read.";
const TOO_LARGE: &str = "This attachment is too large for its text to be read.";
const UNREADABLE: &str = "This attachment's text could not be read safely on this computer.";

fn no_text(words: &str) -> Problem {
    Problem::new(code::NO_TEXT, words)
}

pub(super) async fn attachment_text(
    daemon: &Arc<Daemon>,
    agent: Option<&AgentName>,
    account: &str,
    attachment: i64,
    offset: u64,
) -> Result<AttachmentTextAnswer, Problem> {
    let target = Arc::new(target(daemon, agent, account)?);
    let key = (target.id().clone(), attachment);
    // Rights are checked again even when the text is in memory.
    let cached = texts_get(daemon, &key);
    let need_raw = cached.is_none();
    let t = Arc::clone(&target);
    let (found, raw) = blocking(move || {
        let reader = t.open()?;
        let missing = || {
            Problem::new(
                code::NOT_FOUND,
                format!("There is no attachment {attachment} in {}.", t.name()),
            )
        };
        let (found, is_apart) = reader
            .attachment(AttachmentId(attachment), &t.audience)
            .map_err(|e| store_problem(t.name(), e))?
            .ok_or_else(missing)?;
        if is_apart {
            return Err(set_apart(t.name()));
        }
        let words = match found.text {
            TextStatus::Text | TextStatus::Pending => None,
            TextStatus::NoText => Some(NO_TEXT),
            TextStatus::TooLarge => Some(TOO_LARGE),
            TextStatus::Bomb | TextStatus::WorkerDied | TextStatus::TimedOut => Some(UNREADABLE),
        };
        if let Some(words) = words {
            return Err(no_text(words));
        }
        if !need_raw {
            return Ok((found, None));
        }
        let raw = reader.read_raw(found.message).map_err(|e| match e {
            ReadError::HeadersOnly(_) => no_text(
                "This attachment's mail is not copied whole yet: its text cannot be read now.",
            ),
            other => {
                tracing::warn!(error = %other, "reading an attachment's mail");
                no_text(DAMAGED)
            }
        })?;
        Ok((found, Some(raw)))
    })
    .await?;
    let text = match (cached, raw) {
        (Some(text), _) => text,
        (None, Some(raw)) => {
            let text = extract(daemon, &found, raw).await?;
            keep_text(daemon, key, Arc::clone(&text));
            text
        }
        (None, None) => return Err(no_text(DAMAGED)),
    };
    // Checked again on its way: a newer worker may read more than the
    // one whose text was checked when it was indexed.
    let hit = owl_sync::apart::counted(&target.audience, owl_sync::apart::outgoing(&text));
    if hit != 0 {
        set_apart_on_the_way(daemon, &target, vec![(found.message, hit)]).await;
        return Err(set_apart(target.name()));
    }
    let (slice, cut) = chars_slice(&text, offset as usize, TEXT_CHARS);
    let chars = cut.map_or(slice.chars().count() as u64, |c| c.of);
    Ok(AttachmentTextAnswer {
        note: NOTE.to_owned(),
        account: target.id().clone(),
        attachment,
        name: found.name.clone(),
        text: slice.to_owned(),
        offset,
        chars,
        next_offset: cut.filter(|c| c.to < c.of).map(|c| c.to),
    })
}

fn texts_get(daemon: &Daemon, key: &(AccountId, i64)) -> Option<Arc<str>> {
    daemon
        .reading
        .texts
        .lock()
        .unwrap_or_else(|e| e.into_inner())
        .get(key)
}

fn keep_text(daemon: &Daemon, key: (AccountId, i64), text: Arc<str>) {
    daemon
        .reading
        .texts
        .lock()
        .unwrap_or_else(|e| e.into_inner())
        .keep(key, text);
}

/// The attachment's text, extracted again by the confined worker.
/// An attachment of the account's mail passed on in an agent's draft
/// (writing.md, section 7): its name, type and bytes, refused when its
/// mail is set apart for the agent, which could not read it.
pub(crate) async fn attachment_for_draft(
    daemon: &Arc<Daemon>,
    agent: &AgentName,
    account: &AccountId,
    attachment: i64,
) -> Result<(String, String, Vec<u8>), Problem> {
    let target = target(daemon, Some(agent), account.as_str())?;
    blocking(move || {
        let reader = target.open()?;
        let (found, is_apart) = reader
            .attachment(AttachmentId(attachment), &target.audience)
            .map_err(|e| store_problem(target.name(), e))?
            .ok_or_else(|| {
                Problem::new(
                    code::NOT_FOUND,
                    format!("There is no attachment {attachment} in {}.", target.name()),
                )
            })?;
        if is_apart {
            return Err(set_apart(target.name()));
        }
        let unreadable = || {
            Problem::new(
                code::NOT_FOUND,
                format!(
                    "Attachment {attachment}'s mail is not copied whole on this computer yet: \
                     it cannot be attached now."
                ),
            )
        };
        let raw = reader.read_raw(found.message).map_err(|e| {
            if !matches!(e, ReadError::HeadersOnly(_)) {
                tracing::warn!(error = %e, "reading an attachment's mail for a draft");
            }
            unreadable()
        })?;
        let bytes = owl_mime::attachment_bytes(&raw, &found.part).ok_or_else(unreadable)?;
        let name = found
            .name
            .clone()
            .filter(|n| !n.trim().is_empty())
            .unwrap_or_else(|| format!("attachment-{attachment}"));
        Ok((name, found.mime_type.clone(), bytes))
    })
    .await
}

async fn extract(
    daemon: &Daemon,
    found: &AttachmentRead,
    raw: Vec<u8>,
) -> Result<Arc<str>, Problem> {
    let part = found.part.clone();
    let bytes = blocking(move || Ok(owl_mime::attachment_bytes(&raw, &part)))
        .await?
        .ok_or_else(|| no_text("This attachment cannot be found in its mail any more."))?;
    let Some(program) = crate::extract::worker_program() else {
        return Err(no_text(
            "Hocus Owl's attachments' reader is missing beside the background process: \
             reinstall Hocus Owl.",
        ));
    };
    let hint = owl_extract::Hint::new(&found.mime_type, found.name.as_deref());
    let outcome = {
        let _one = daemon.worker.lock().await;
        owl_extract::extract(&program, &bytes, &hint, &owl_extract::Limits::default()).await
    };
    match outcome {
        Ok(owl_extract::Outcome::Text(text)) => Ok(Arc::from(text)),
        Ok(owl_extract::Outcome::Calendar(calendar)) => Ok(Arc::from(calendar.text)),
        Ok(owl_extract::Outcome::NoText) => Err(no_text(NO_TEXT)),
        Ok(owl_extract::Outcome::TooLarge) => Err(no_text(TOO_LARGE)),
        Ok(_) => Err(no_text(UNREADABLE)),
        Err(e) => {
            tracing::error!(error = %e, "starting the attachments' worker");
            Err(no_text(
                "Hocus Owl's attachments' reader could not start: try again later.",
            ))
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn the_text_cache_keeps_64_mb() {
        let mut texts = Texts::default();
        let id = AccountId::try_from("perso".to_owned()).unwrap();
        let big: Arc<str> = Arc::from("x".repeat(20 << 20));
        for n in 0..4 {
            texts.keep((id.clone(), n), Arc::clone(&big));
        }
        assert!(texts.bytes <= TEXTS_KEPT);
        assert!(texts.get(&(id.clone(), 0)).is_none());
        assert!(texts.get(&(id, 3)).is_some());
    }
}
