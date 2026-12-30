//! What the store is given of a message the server sent: its headers in
//! the copy's first phase, its bytes once whole, through `owl-mime`, with
//! its set-apart verdict and its facts. Run on the store's thread, never on
//! the event loop.

use owl_imap::Fetched;
use owl_mime::Parsed;
use owl_store::{Address, AddressRole, Content, DateSource, Fetch, NewAttachment, NewMessage};
use owl_types::{GmMsgId, Uid};

use crate::apart;

/// The header fields phase 1 asks for: about 1 KB a message, enough to
/// list, count, thread and search mail by person, subject and date, and to
/// tell automated mail, its fold and how it offers to unsubscribe
/// (`List-Unsubscribe-Post`, `DKIM-Signature`; `Authentication-Results`, a few
/// hundred bytes each, waits for the whole message).
pub const HEADER_FIELDS: [&str; 18] = [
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
    "List-Unsubscribe",
    "List-Unsubscribe-Post",
    "DKIM-Signature",
    "Auto-Submitted",
    "Precedence",
    "Content-Type",
];

/// Who an account's mail is for, and its server, as its facts need them.
pub fn facts_account(settings: &owl_config::Account) -> owl_facts::Account {
    owl_facts::Account {
        address: settings.address.clone(),
        server: match settings.provider {
            owl_config::Provider::Gmail => owl_facts::Server::Gmail,
            owl_config::Provider::Imap => owl_facts::Server::Imap {
                host: settings
                    .imap
                    .as_deref()
                    .map(|at| at.rsplit_once(':').map_or(at, |(host, _)| host))
                    .unwrap_or_default()
                    .to_owned(),
            },
        },
    }
}

/// A header-only message from phase 1's answer, found at `at`, received
/// in `account`.
pub fn headers(fetched: &Fetched, at: Uid, account: &owl_facts::Account) -> NewMessage<'static> {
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
    let read = parsed_into(&mut message, header, internal_date, Some(account));
    // Headers have no body: no text, no attachments yet.
    message.visible_text.clear();
    message.visible_folded = None;
    message.hidden_chars = 0;
    message.attachments.clear();
    message.damage.clear();
    message.charset_guess = None;
    let top_type = read.and_then(|r| r.top_type);
    message.apart = apart::of_headers(
        &message.subject,
        top_type.as_deref(),
        message.parsed == owl_store::Parsed::Ok,
    );
    message
}

/// A header-only message made whole from `raw`: what parsing finds
/// replaces what its headers said; `fetch` is the fetch log's row.
pub fn whole<'r>(
    raw: &'r [u8],
    internal_date: i64,
    fetch: Fetch,
    account: &owl_facts::Account,
) -> NewMessage<'r> {
    let mut message = read_whole(raw, internal_date, Some(account));
    message.fetch = Some(fetch);
    message
}

/// What the store keeps of a whole message, its verdict included, and its
/// facts as received in `account` (none asked: `None`): the copy's, and
/// the rescans' from a blob.
pub(crate) fn read_whole<'r>(
    raw: &'r [u8],
    internal_date: i64,
    account: Option<&owl_facts::Account>,
) -> NewMessage<'r> {
    let mut message = NewMessage {
        content: Content::Full(raw),
        internal_date,
        ..NewMessage::default()
    };
    match parsed_into(&mut message, raw, internal_date, account) {
        Some(read) => message.apart = read.whole,
        None => {
            // Kept with what its header says, when even that reads.
            let header = raw
                .windows(4)
                .position(|w| w == b"\r\n\r\n")
                .and_then(|i| raw.get(..i + 4))
                .unwrap_or(raw);
            parsed_into(&mut message, header, internal_date, account);
            message.visible_text.clear();
            message.visible_folded = None;
            message.attachments.clear();
            message.parsed = owl_store::Parsed::Failed;
            message.apart = apart::of_unreadable(&message.subject);
        }
    }
    message
}

/// What the set-apart check made of a parsed message, before its fields
/// moved into the store's.
struct Read {
    /// Its verdict as a whole message.
    whole: owl_store::Apart,
    /// Its top Content-Type, which a header-only message is checked by.
    top_type: Option<String>,
}

/// Fills `message` with what `raw` parses to; `None` when it did not.
/// Its facts, when an account is given, are worked out either way: a
/// message that does not parse has none, and no rescan would find more.
fn parsed_into(
    message: &mut NewMessage<'_>,
    raw: &[u8],
    internal_date: i64,
    account: Option<&owl_facts::Account>,
) -> Option<Read> {
    let Parsed::Read(parsed) = owl_mime::parse(raw, internal_date) else {
        message.date = Some(internal_date);
        message.date_source = DateSource::Internal;
        message.parsed = owl_store::Parsed::Failed;
        message.facts = account.map(|_| owl_facts::Facts::default());
        return None;
    };
    let parsed = *parsed;
    message.facts = account.map(|account| owl_facts::of_message(&parsed, account));
    let (whole, folded) = apart::of_whole(&parsed);
    message.visible_folded = Some(folded);
    let read = Read {
        whole,
        top_type: parsed.content_types.first().cloned(),
    };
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
    Some(read)
}
