//! A raw message to what the store keeps (copy.md, section 8): headers,
//! threading ids, addresses, the date and its source, damage flags,
//! attachments, and the text a reader sees, with what is hidden from them
//! kept apart. No I/O; the caller runs it on a blocking thread.
//!
//! Parsing is mail-parser's (`full_encoding`): RFC 8621's body lists, its
//! damage flags and limits, lazy decoding. A text part without a usable
//! charset is guessed by chardetng; HTML is cleaned of what CSS hides
//! (`visible.rs`) before html2text turns it to text. A panic in any of it
//! is caught: the message is then `Failed`, and kept with what IMAP said.

mod display;
mod ids;
mod params;
mod parts;
mod provenance;
mod text;
mod unsubscribe;
mod visible;
mod words;

use std::panic::{AssertUnwindSafe, catch_unwind};

use mail_parser::{AddressList, MessageParser, MessageRef};

pub use display::{Display, display};
pub use params::parameter;
pub use parts::{part_name, part_type};
pub use provenance::{Authentication, Link, authentication_where};
pub use unsubscribe::DkimSignature;
pub use visible::{Visible, visible_text};
pub use words::decode_words;

/// The way visible text is decided; the store keeps the version that
/// built its index, and a new one (Sprint 5's renderer) has the
/// background process check every whole message again from its blob,
/// indexing it anew (`Store::set_visible_version`).
pub const VISIBLE_VERSION: i64 = 1;

/// What parsing made of a message.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum Parsed {
    Read(Box<Message>),
    /// The parser gave up or panicked: keep the message with what IMAP
    /// said of it.
    Failed,
}

/// Where the date shown comes from (SYNC-90).
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq)]
pub enum DateSource {
    /// The Date header.
    Header,
    /// No usable Date header: INTERNALDATE.
    #[default]
    Internal,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Role {
    From,
    Sender,
    ReplyTo,
    To,
    Cc,
    Bcc,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Address {
    pub role: Role,
    pub name: Option<String>,
    pub address: String,
}

/// A part the user can save: RFC 8621's attachments, every named non-text
/// part shown inline (CONT-21), and each nested message as one
/// `<Subject>.eml` (CONT-25).
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Attachment {
    /// The IMAP section, `2.1`.
    pub part: String,
    /// Decoded (CONT-22); its display and save forms are the window's
    /// (CONT-23).
    pub name: Option<String>,
    pub mime_type: String,
    /// Decoded bytes.
    pub size: u64,
}

/// The header fields that say a program or a list sent a mail, each the
/// last of its name as the parser reads one, decoded (RFC 3834, RFC 2919, RFC 2369, and the
/// older `Precedence`), as `owl-facts` reads them.
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct Automation {
    pub auto_submitted: Option<String>,
    /// `List-Id` as written: a phrase, then the list's id in angle
    /// brackets.
    pub list_id: Option<String>,
    pub list_unsubscribe: bool,
    /// `List-Unsubscribe`'s `mailto:` and `https:` URIs, in order.
    pub unsubscribe_uris: Vec<String>,
    /// `List-Unsubscribe-Post` says `List-Unsubscribe=One-Click` (RFC 8058).
    pub unsubscribe_one_click: bool,
    pub precedence: Option<String>,
}

/// What the store keeps of a message.
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct Message {
    pub subject: String,
    /// Without its angle brackets, as References name it.
    pub message_id: Option<String>,
    /// In-Reply-To's first msg-id.
    pub in_reply_to: Option<String>,
    /// References' msg-ids then In-Reply-To's, each once, in order: the
    /// last is the parent (CONT-49).
    pub references: Vec<String>,
    pub addresses: Vec<Address>,
    /// The sender as lists show it: From's name, else its address.
    pub sender: String,
    /// Seconds since the epoch, UTC.
    pub date: i64,
    pub date_source: DateSource,
    /// The parser's damage flags and decoding problems, by name, each once
    /// (CONT-20).
    pub damage: Vec<String>,
    /// The charset chardetng guessed for a text part that named none, or an
    /// unknown one (CONT-42).
    pub charset_guess: Option<String>,
    pub attachments: Vec<Attachment>,
    /// What a reader sees: indexed, and what agents read.
    pub visible_text: String,
    /// What the HTML hides from a reader: never indexed; agents get it
    /// apart, labelled (decision 0005).
    pub hidden_text: String,
    /// Characters of `hidden_text`, but spaces: the window's indicator.
    pub hidden_chars: u64,
    /// The links of the visible text, with their real targets: `http`,
    /// `https` and `mailto` only (CONT-13).
    pub links: Vec<Link>,
    /// Links of any other scheme, or relative, left out.
    pub links_dropped: u64,
    /// Each `Authentication-Results` field, unfolded, topmost first: see
    /// [`Message::authentication`].
    pub authentication_results: Vec<String>,
    /// How many of `authentication_results`, the first ones, sit above
    /// every `Received` field (all of them when there is none): only the
    /// last hop can have added them.
    pub authentication_results_on_top: usize,
    /// The fields that say a program or a list sent it.
    pub automation: Automation,
    /// Each `DKIM-Signature`'s domain and signed fields, unverified.
    pub dkim_signatures: Vec<DkimSignature>,
    /// CONT-15's warnings, in plain words: doubled From, Sender, Date or
    /// Subject fields, several senders, a name showing another address.
    pub warnings: Vec<String>,
    /// Every part's `Content-Type` with its parameters, lower case, as
    /// the set-apart check reads them (encrypted mail is unsure).
    pub content_types: Vec<String>,
}

impl Message {
    /// What the account's own server checked: the topmost
    /// `Authentication-Results` of its `authserv_id` (`mx.google.com` on
    /// Gmail); any other is ignored, being forgeable.
    pub fn authentication(&self, authserv_id: &str) -> Option<Authentication> {
        provenance::authentication(&self.authentication_results, authserv_id)
    }
}

/// Parses `raw` (a whole message, or only its header fields), dated
/// `internal_date` when it has no usable Date header. Never panics.
pub fn parse(raw: &[u8], internal_date: i64) -> Parsed {
    match catch_unwind(AssertUnwindSafe(|| read(raw, internal_date))) {
        Ok(Some(message)) => Parsed::Read(Box::new(message)),
        Ok(None) => Parsed::Failed,
        Err(_) => {
            tracing::warn!(bytes = raw.len(), "the parser panicked on a message");
            Parsed::Failed
        }
    }
}

fn read(raw: &[u8], internal_date: i64) -> Option<Message> {
    let parsed = MessageParser::new().parse(raw)?;
    let root = parsed.root();
    let mut message = Message {
        subject: text::subject(&root),
        message_id: root.message_id().map(str::to_owned),
        ..Message::default()
    };
    let in_reply_to = ids::tokens(raw_header(&root, "In-Reply-To"));
    message.in_reply_to = in_reply_to.first().cloned();
    message.references = ids::tokens(raw_header(&root, "References"));
    for id in in_reply_to {
        if !message.references.contains(&id) {
            message.references.push(id);
        }
    }
    for (role, list) in [
        (Role::From, root.from()),
        (Role::Sender, root.sender()),
        (Role::ReplyTo, root.reply_to()),
        (Role::To, root.to()),
        (Role::Cc, root.cc()),
        (Role::Bcc, root.bcc()),
    ] {
        add_addresses(&mut message.addresses, role, list);
    }
    message.sender = message
        .addresses
        .iter()
        .find(|a| a.role == Role::From)
        .or_else(|| message.addresses.iter().find(|a| a.role == Role::Sender))
        .map(|a| a.name.clone().unwrap_or_else(|| a.address.clone()))
        .unwrap_or_default();
    (message.date, message.date_source) = match root.date().filter(|d| d.is_valid()) {
        Some(date) => (date.to_timestamp(), DateSource::Header),
        None => (internal_date, DateSource::Internal),
    };

    let mut damage: Vec<String> = parsed
        .parts()
        .flat_map(|p| p.flags().names())
        .map(str::to_owned)
        .collect();
    let body = text::body(&root);
    damage.extend(body.problems);
    damage.sort();
    damage.dedup();
    message.damage = damage;
    message.charset_guess = body.charset_guess;
    message.visible_text = body.visible;
    message.hidden_text = body.hidden;
    message.hidden_chars = message
        .hidden_text
        .chars()
        .filter(|c| !c.is_whitespace())
        .count() as u64;
    let (links, dropped) = provenance::classify(body.links);
    message.links = links;
    message.links_dropped = dropped;
    (
        message.authentication_results,
        message.authentication_results_on_top,
    ) = provenance::authentication_results(&root);
    let field = |name: &str| {
        let raw = raw_header(&root, name);
        let value = decode_words(raw);
        (!value.is_empty()).then_some(value)
    };
    message.automation = Automation {
        auto_submitted: field("Auto-Submitted"),
        list_id: field("List-Id"),
        list_unsubscribe: field("List-Unsubscribe").is_some(),
        unsubscribe_uris: unsubscribe::uris(&field("List-Unsubscribe").unwrap_or_default()),
        unsubscribe_one_click: field("List-Unsubscribe-Post")
            .is_some_and(|v| unsubscribe::one_click(&v)),
        precedence: field("Precedence"),
    };
    message.dkim_signatures = unsubscribe::dkim_signatures(&root);
    let from: Vec<Address> = message
        .addresses
        .iter()
        .filter(|a| a.role == Role::From)
        .cloned()
        .collect();
    message.warnings = provenance::warnings(&root, &from);
    message.attachments = parts::attachments(&root);
    message.content_types = parsed
        .parts()
        .filter_map(|p| p.content_type())
        .map(|ct| {
            let mut text = match ct.subtype() {
                Some(sub) => format!("{}/{}", ct.ctype(), sub),
                None => ct.ctype().to_owned(),
            };
            for (name, value) in ct.attributes() {
                text.push_str(&format!("; {name}={value}"));
            }
            text.to_lowercase()
        })
        .collect();
    Some(message)
}

/// The decoded bytes of an attachment, by the section
/// [`Attachment::part`] gives; `None` when the message has no such part.
/// Never panics.
pub fn attachment_bytes(raw: &[u8], section: &str) -> Option<Vec<u8>> {
    catch_unwind(AssertUnwindSafe(|| {
        let parsed = MessageParser::new().parse(raw)?;
        parts::decoded(&parsed.root(), section)
    }))
    .unwrap_or_else(|_| {
        tracing::warn!(bytes = raw.len(), "the parser panicked on a message");
        None
    })
}

/// A header field's raw value, as written.
fn raw_header<'m>(message: &MessageRef<'m>, name: &str) -> &'m [u8] {
    message
        .headers()
        .get(name)
        .map(|h| h.raw_value())
        .unwrap_or_default()
}

fn add_addresses(out: &mut Vec<Address>, role: Role, list: Option<AddressList<'_>>) {
    let Some(list) = list else { return };
    for mailbox in list.mailboxes() {
        let Some(address) = mailbox.address().filter(|a| !a.trim().is_empty()) else {
            continue;
        };
        out.push(Address {
            role,
            name: mailbox
                .name()
                .map(str::trim)
                .filter(|n| !n.is_empty())
                .map(str::to_owned),
            address: address.trim().to_owned(),
        });
    }
}
