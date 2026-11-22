//! What the store is given of a message the server sent: its headers in
//! the copy's first phase, its bytes once whole, through `owl-mime`. Run on
//! the store's thread, never on the event loop.

use owl_apart::Parsing;
use owl_imap::Fetched;
use owl_mime::Parsed;
use owl_store::{Address, AddressRole, Content, DateSource, Fetch, NewAttachment, NewMessage};
use owl_types::{GmMsgId, Uid};

use crate::apart;

/// The header fields phase 1 asks for: about 1 KB a message, enough to
/// list, count, thread and search mail by person, subject and date.
pub const HEADER_FIELDS: [&str; 14] = [
    "From",
    "Sender",
    "Reply-To",
    "To",
    "Cc",
    "Bcc",
    "Subject",
    "Date",
    "Message-ID",
    "In-Reply-To",
    "References",
    "List-Id",
    "Auto-Submitted",
    "Content-Type",
];

/// A header-only message from phase 1's answer, found at `at`.
pub fn headers(fetched: &Fetched, at: Uid) -> NewMessage<'static> {
    let internal_date = fetched.internal_date.map_or(0, |d| d.unix);
    let header = fetched.header.as_deref().unwrap_or_default();
    let mut message = NewMessage {
        content: Content::Headers {
            size: u64::from(fetched.size.unwrap_or(0)),
        },
        gm_msgid: fetched.gm_msgid.map(GmMsgId),
        gm_thrid: fetched.gm_thrid,
        internal_date,
        flags: fetched.flags.clone().unwrap_or_default(),
        locations: vec![at],
        labels: fetched.gm_labels.clone().unwrap_or_default(),
        ..NewMessage::default()
    };
    let read = parsed_into(&mut message, header, internal_date);
    // Headers have no body: no text, no attachments yet.
    message.visible_text.clear();
    message.hidden_chars = 0;
    message.attachments.clear();
    message.damage.clear();
    message.charset_guess = None;
    // What there is to search is what is checked: the subject, and the
    // top Content-Type (encrypted mail). The whole message is checked
    // again when it comes.
    let types = read.map(|r| r.content_types).unwrap_or_default();
    let types: Vec<&str> = types.iter().take(1).map(String::as_str).collect();
    message.apart = apart::verdict(&owl_apart::Message {
        subject: &message.subject,
        content_types: &types,
        parsing: if message.parsed == owl_store::Parsed::Ok {
            Parsing::Whole
        } else {
            Parsing::Failed
        },
        ..owl_apart::Message::default()
    });
    message
}

/// A header-only message made whole from `raw`: what parsing finds
/// replaces what its headers said; `fetch` is the fetch log's row.
pub fn whole(raw: &[u8], internal_date: i64, fetch: Fetch) -> NewMessage<'_> {
    let mut message = read_whole(raw, internal_date);
    message.fetch = Some(fetch);
    message
}

/// What the store keeps of a whole message, its verdict included: the
/// copy's, and the rescan's from a blob.
pub(crate) fn read_whole(raw: &[u8], internal_date: i64) -> NewMessage<'_> {
    let mut message = NewMessage {
        content: Content::Full(raw),
        internal_date,
        ..NewMessage::default()
    };
    match parsed_into(&mut message, raw, internal_date) {
        Some(read) => {
            let names: Vec<&str> = message
                .attachments
                .iter()
                .filter_map(|a| a.name.as_deref())
                .collect();
            let types: Vec<&str> = read.content_types.iter().map(String::as_str).collect();
            let damaged = message
                .damage
                .iter()
                .any(|d| apart::TEXT_DAMAGE.contains(&d.as_str()));
            message.apart = apart::verdict(&owl_apart::Message {
                subject: &message.subject,
                visible_text: &message.visible_text,
                hidden_text: &read.hidden_text,
                attachment_names: &names,
                content_types: &types,
                parsing: if damaged {
                    Parsing::Damaged
                } else {
                    Parsing::Whole
                },
            });
        }
        None => {
            // Kept with what its header says, when even that reads.
            let end = raw
                .windows(4)
                .position(|w| w == b"\r\n\r\n")
                .map_or(raw.len(), |i| i + 4);
            parsed_into(&mut message, &raw[..end], internal_date);
            message.visible_text.clear();
            message.attachments.clear();
            message.parsed = owl_store::Parsed::Failed;
            message.apart = apart::verdict(&owl_apart::Message {
                subject: &message.subject,
                parsing: Parsing::Failed,
                ..owl_apart::Message::default()
            });
        }
    }
    message
}

/// What the check reads beyond what the store keeps.
struct Read {
    hidden_text: String,
    content_types: Vec<String>,
}

/// Fills `message` with what `raw` parses to; `None` when it did not.
fn parsed_into(message: &mut NewMessage<'_>, raw: &[u8], internal_date: i64) -> Option<Read> {
    let Parsed::Read(parsed) = owl_mime::parse(raw, internal_date) else {
        message.date = Some(internal_date);
        message.date_source = DateSource::Internal;
        message.parsed = owl_store::Parsed::Failed;
        return None;
    };
    let parsed = *parsed;
    message.date = Some(parsed.date);
    message.date_source = match parsed.date_source {
        owl_mime::DateSource::Header => DateSource::Header,
        owl_mime::DateSource::Internal => DateSource::Internal,
    };
    message.message_id = parsed.message_id;
    message.in_reply_to = parsed.in_reply_to;
    message.references = parsed.references;
    message.subject = parsed.subject;
    message.sender = parsed.sender;
    message.addresses = parsed
        .addresses
        .into_iter()
        .map(|a| Address {
            role: match a.role {
                owl_mime::Role::From => AddressRole::From,
                owl_mime::Role::Sender => AddressRole::Sender,
                owl_mime::Role::ReplyTo => AddressRole::ReplyTo,
                owl_mime::Role::To => AddressRole::To,
                owl_mime::Role::Cc => AddressRole::Cc,
                owl_mime::Role::Bcc => AddressRole::Bcc,
            },
            name: a.name,
            address: a.address,
        })
        .collect();
    message.attachments = parsed
        .attachments
        .into_iter()
        .map(|a| NewAttachment {
            part: a.part,
            name: a.name,
            mime_type: a.mime_type,
            size: a.size,
        })
        .collect();
    message.visible_text = parsed.visible_text;
    message.hidden_chars = parsed.hidden_chars;
    message.damage = parsed.damage;
    message.charset_guess = parsed.charset_guess;
    message.parsed = owl_store::Parsed::Ok;
    Some(Read {
        hidden_text: parsed.hidden_text,
        content_types: parsed.content_types,
    })
}
