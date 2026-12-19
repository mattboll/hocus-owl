//! `conversation` (search-mcp.md, section 5): a conversation's messages,
//! oldest first, in pages that keep under the link's line.

use std::sync::Arc;

use owl_config::Provider;
use owl_link::{
    Authentication, ConversationAnswer, ConversationDraft, HIDDEN_WARNING, Hidden, LinkAnswer,
    MessageAnswer, MessageStub, NOTE, Problem, Provenance, TextCut, WholeMessage,
};
use owl_store::{ConversationId, DraftRef, MessageRead, MessageState, ReadError, Reader};
use owl_types::{Actor, AgentName, LocalId};

use super::attachments::brief;
use super::{
    DAMAGED, Target, blocking, chars_slice, no_conversation, old_cursor, person, set_apart,
    set_apart_on_the_way, set_apart_words, store_problem, target, utc,
};
use crate::daemon::Daemon;

/// A message's characters an answer holds at most; the rest by cursor.
const MESSAGE_CHARS: usize = 100_000;
/// A conversation's page: at most this many messages, or bytes.
const PAGE_MESSAGES: usize = 25;
const PAGE_BYTES: usize = 512 << 10;
/// A message's links an answer lists at most.
const LINKS: usize = 200;

/// Where a conversation's next page starts: a message by its date and id,
/// and a character of its text.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
struct Place {
    date: i64,
    message: i64,
    offset: usize,
}

impl Place {
    fn encode(&self) -> String {
        format!("{}.{}.{}", self.date, self.message, self.offset)
    }

    fn decode(text: &str) -> Option<Place> {
        let mut parts = text.split('.');
        let place = Place {
            date: parts.next()?.parse().ok()?,
            message: parts.next()?.parse().ok()?,
            offset: parts.next()?.parse().ok()?,
        };
        parts.next().is_none().then_some(place)
    }
}

pub(super) async fn read_conversation(
    daemon: &Arc<Daemon>,
    agent: Option<&AgentName>,
    account: &str,
    conversation: &str,
    cursor: Option<String>,
) -> Result<ConversationAnswer, Problem> {
    let target = Arc::new(target(daemon, agent, account)?);
    let Some(id) = ConversationId::parse(conversation) else {
        return Err(no_conversation(target.name(), conversation));
    };
    let place = match cursor {
        Some(text) => Some(Place::decode(&text).ok_or_else(old_cursor)?),
        None => None,
    };
    // Twice at most: a text that trips a rule on its way sets its
    // conversation apart, and the second answer is its stubs.
    for _ in 0..2 {
        match read_conversation_once(Arc::clone(&target), id, conversation, place).await? {
            Read::Answer(answer) => return Ok(answer),
            Read::Tripped(hits) => set_apart_on_the_way(daemon, &target, hits).await,
        }
    }
    Err(set_apart(target.name()))
}

/// A conversation's page, or the messages whose text tripped a rule on its
/// way to an agent.
enum Read {
    Answer(ConversationAnswer),
    Tripped(Vec<(LocalId, u8)>),
}

async fn read_conversation_once(
    target: Arc<Target>,
    id: ConversationId,
    conversation: &str,
    place: Option<Place>,
) -> Result<Read, Problem> {
    let conversation = conversation.to_owned();
    blocking(move || {
        let reader = target.open()?;
        let read = reader
            .conversation_for(id, &target.audience)
            .map_err(|e| store_problem(target.name(), e))?
            .ok_or_else(|| no_conversation(target.name(), &conversation))?;
        let start = place.map_or(0, |p| {
            read.messages
                .partition_point(|m| (m.internal_date, m.id.0) < (p.date, p.message))
        });
        let mut answer = ConversationAnswer {
            note: NOTE.to_owned(),
            account: target.id().clone(),
            conversation: id.to_string(),
            set_apart: read.set_apart,
            words: read.set_apart.then(|| set_apart_words(target.name())),
            messages: Vec::new(),
            drafts: Vec::new(),
            next_cursor: None,
        };
        if place.is_none() && !read.set_apart {
            answer.drafts = drafts_of(&reader, &target, id)?;
        }
        let mut bytes = 0;
        let mut offset = place
            .filter(|p| {
                read.messages
                    .get(start)
                    .is_some_and(|m| m.id.0 == p.message)
            })
            .map_or(0, |p| p.offset);
        for m in read.messages.get(start..).unwrap_or_default() {
            let here = Place {
                date: m.internal_date,
                message: m.id.0,
                offset,
            };
            if answer.messages.len() == PAGE_MESSAGES {
                answer.next_cursor = Some(here.encode());
                break;
            }
            if read.set_apart {
                answer.messages.push(MessageAnswer::Apart(MessageStub {
                    message: m.id.0,
                    set_apart: true,
                    date: utc(m.date),
                    from: m.from.first().cloned().map(person),
                }));
                continue;
            }
            let text = message_text(&reader, &target, m);
            if let Text::Read(parsed) = &text {
                let hit = owl_sync::apart::counted(
                    &target.audience,
                    owl_sync::apart::outgoing_message(parsed),
                );
                if hit != 0 {
                    return Ok(Read::Tripped(vec![(m.id, hit)]));
                }
            }
            let mut chars = MESSAGE_CHARS;
            let (shaped, size, cut) = loop {
                let (shaped, cut) = whole_message(&target, m, &text, offset, chars);
                let size = serde_json::to_vec(&shaped).map_or(usize::MAX, |v| v.len());
                // A message alone always goes, cut as short as needed.
                if bytes + size <= PAGE_BYTES || (answer.messages.is_empty() && chars <= 1) {
                    break (shaped, size, cut);
                }
                if !answer.messages.is_empty() {
                    answer.next_cursor = Some(here.encode());
                    return Ok(Read::Answer(answer));
                }
                chars /= 2;
            };
            bytes += size;
            answer.messages.push(MessageAnswer::Whole(Box::new(shaped)));
            if let Some(cut) = cut {
                answer.next_cursor = Some(
                    Place {
                        offset: cut.to as usize,
                        ..here
                    }
                    .encode(),
                );
                break;
            }
            offset = 0;
        }
        Ok(Read::Answer(answer))
    })
    .await
}

/// The conversation's drafts (writing.md, section 7): ours whole, one
/// written elsewhere as its row says it. A draft whose text trips a rule
/// set apart is left out.
fn drafts_of(
    reader: &Reader,
    target: &Target,
    id: ConversationId,
) -> Result<Vec<ConversationDraft>, Problem> {
    let rows = reader
        .conversation_drafts(id)
        .map_err(|e| store_problem(target.name(), e))?;
    let mut drafts = Vec::with_capacity(rows.len());
    for row in rows {
        let people = |list: Vec<owl_store::Person>| list.into_iter().map(person).collect();
        let shown = match row.draft {
            DraftRef::Ours(d) => {
                let Some(draft) = reader
                    .draft(d)
                    .map_err(|e| store_problem(target.name(), e))?
                else {
                    continue;
                };
                ConversationDraft {
                    draft: format!("d{}", d.0),
                    by: match &draft.origin {
                        Actor::User => "you".to_owned(),
                        Actor::Agent(name) => format!("agent:{name}"),
                    },
                    edited_by_user: draft.edited_by_user,
                    to: people(draft.fields.to),
                    cc: people(draft.fields.cc),
                    subject: draft.fields.subject,
                    attachments: draft.attachments.into_iter().map(|a| a.name).collect(),
                    text: draft.fields.text,
                }
            }
            DraftRef::Elsewhere(m) => ConversationDraft {
                draft: format!("m{}", m.0),
                by: "elsewhere".to_owned(),
                edited_by_user: false,
                to: people(row.to),
                cc: Vec::new(),
                subject: row.subject,
                attachments: Vec::new(),
                text: row.start,
            },
        };
        let hit =
            owl_sync::apart::counted(&target.audience, owl_sync::apart::outgoing(&shown.text));
        if hit == 0 {
            drafts.push(shown);
        }
    }
    Ok(drafts)
}

/// What a message's file says, or why it says nothing.
enum Text {
    /// Only its headers are copied yet.
    Headers,
    Read(Box<owl_mime::Message>),
    Damaged(&'static str),
}

fn message_text(reader: &Reader, target: &Target, m: &MessageRead) -> Text {
    if m.headers_only {
        return Text::Headers;
    }
    if m.state == MessageState::Damaged {
        return Text::Damaged(DAMAGED);
    }
    match reader.read_raw(m.id) {
        Ok(raw) => match owl_mime::parse(&raw, m.internal_date) {
            owl_mime::Parsed::Read(message) => Text::Read(message),
            owl_mime::Parsed::Failed => Text::Damaged(
                "This mail could not be read on this computer: its text cannot be shown.",
            ),
        },
        Err(ReadError::HeadersOnly(_)) => Text::Headers,
        Err(e) => {
            tracing::warn!(account = %target.id(), message = m.id.0, error = %e, "reading a message's file");
            Text::Damaged(DAMAGED)
        }
    }
}

/// `m` as an answer gives it, its text from character `offset`, at most
/// `chars` of it (and of its hidden text); the cut, when the text goes on.
fn whole_message(
    target: &Target,
    m: &MessageRead,
    text: &Text,
    offset: usize,
    chars: usize,
) -> (WholeMessage, Option<TextCut>) {
    let first = offset == 0;
    let mut out = WholeMessage {
        message: m.id.0,
        date: utc(m.date),
        from: m.from.first().cloned().map(person),
        to: m.to.iter().cloned().map(person).collect(),
        cc: m.cc.iter().cloned().map(person).collect(),
        subject: m.subject.clone(),
        provenance: Provenance {
            account: target.id().clone(),
            warnings: Vec::new(),
            authentication: Authentication::unknown(),
        },
        visible_text: String::new(),
        text_cut: None,
        copied: if m.headers_only { "headers" } else { "full" }.to_owned(),
        links: Vec::new(),
        links_dropped: 0,
        attachments: if first {
            m.attachments.iter().map(brief).collect()
        } else {
            Vec::new()
        },
        unread: !m.view.seen,
        in_inbox: m.view.inbox,
        labels: m.labels.clone(),
        deleted_on_server: m.state == MessageState::DeletedOnServer,
        damaged: None,
        hidden_from_the_user: None,
    };
    let message = match text {
        Text::Headers => return (out, None),
        Text::Damaged(words) => {
            out.damaged = Some((*words).to_owned());
            return (out, None);
        }
        Text::Read(message) => message,
    };
    out.provenance.warnings = message.warnings.clone();
    if target.settings.provider == Provider::Gmail
        && let Some(auth) = message.authentication("mx.google.com")
    {
        out.provenance.authentication = Authentication::Checked {
            by: auth.by,
            spf: auth.spf,
            dkim: auth.dkim,
            dmarc: auth.dmarc,
        };
    }
    let (slice, cut) = chars_slice(&message.visible_text, offset, chars);
    out.visible_text = slice.to_owned();
    out.text_cut = cut;
    if first {
        out.links = message
            .links
            .iter()
            .take(LINKS)
            .map(|l| LinkAnswer {
                text: l.text.clone(),
                target: l.target.clone(),
                text_names_another_host: l.text_names_another_host,
            })
            .collect();
        out.links_dropped =
            message.links_dropped + message.links.len().saturating_sub(LINKS) as u64;
        if !message.hidden_text.is_empty() {
            let (hidden, hidden_cut) = chars_slice(&message.hidden_text, 0, chars);
            out.hidden_from_the_user = Some(Hidden {
                warning: HIDDEN_WARNING.to_owned(),
                text: hidden.to_owned(),
                cut: hidden_cut.is_some(),
            });
        }
    }
    let cut = cut.filter(|c| c.to < c.of);
    (out, cut)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_place_reads_back() {
        let place = Place {
            date: 1_700_000_000,
            message: 42,
            offset: 100_000,
        };
        assert_eq!(Place::decode(&place.encode()), Some(place));
    }
}
