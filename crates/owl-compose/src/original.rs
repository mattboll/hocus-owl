//! The message a reply or a forward starts from, read from its bytes: the
//! store's fields through `owl-mime` (subject, ids, addresses, date, the
//! visible text), and through mail-parser what only a reply or a forward
//! needs (`Mail-Reply-To`, `Mail-Followup-To`, `List-Post`, the HTML body
//! and the parts).

use std::panic::{AssertUnwindSafe, catch_unwind};

use chrono::{DateTime, FixedOffset};
use mail_parser::{AddressList, HeaderForm, MessageParser, MessageRef, PartKind};
use owl_mime::{Parsed, Role};

use crate::{Heading, Mailbox, Quote, local_date};

/// The message answered or forwarded, as the store keeps it.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct Original<'a> {
    /// The whole message (a reply can do with its header block alone).
    pub raw: &'a [u8],
    /// Its INTERNALDATE, seconds since the epoch: its date when it has no
    /// usable Date header.
    pub internal_date: i64,
}

/// What a reply or a forward takes of the original.
pub(crate) struct Read<'a> {
    pub subject: String,
    /// Without angle brackets.
    pub message_id: Option<String>,
    /// References' then In-Reply-To's, each once: the last is the
    /// original's parent (`owl-mime`'s, CONT-49).
    pub references: Vec<String>,
    pub from: Vec<Mailbox>,
    pub reply_to: Vec<Mailbox>,
    pub to: Vec<Mailbox>,
    pub cc: Vec<Mailbox>,
    pub mail_reply_to: Vec<Mailbox>,
    pub mail_followup_to: Vec<Mailbox>,
    /// `List-Post`'s `mailto:` addresses, lower case.
    pub list_post: Vec<String>,
    /// It came through a list (`List-Id` or `List-Post`): the user may be
    /// in neither To nor Cc without being in Bcc.
    pub through_list: bool,
    pub date: DateTime<FixedOffset>,
    /// What a reader sees.
    pub text: String,
    /// The HTML body's parts, one after the other; `None` without any.
    pub html: Option<String>,
    /// mail-parser's reading, for a forward's parts.
    pub parsed: mail_parser::Message<'a>,
}

impl Read<'_> {
    /// The original quoted under `heading`; the remote images the user
    /// loaded are the caller's to add.
    pub fn quote(&self, heading: Heading) -> Quote {
        Quote {
            heading,
            author: self
                .from
                .first()
                .cloned()
                .unwrap_or_else(|| Mailbox::new(None, "")),
            date: self.date,
            text: self.text.clone(),
            html: self.html.clone(),
            loaded_images: vec![],
        }
    }
}

/// Reads `original`; `None` when neither parser can.
pub(crate) fn read<'a>(original: &Original<'a>) -> Option<Read<'a>> {
    let Parsed::Read(message) = owl_mime::parse(original.raw, original.internal_date) else {
        return None;
    };
    // mail-parser's own limits hold its input; a panic would still not
    // reach the background process.
    let parsed = catch_unwind(AssertUnwindSafe(|| {
        MessageParser::new()
            .header("Mail-Reply-To", HeaderForm::Addresses)
            .header("Mail-Followup-To", HeaderForm::Addresses)
            .parse(original.raw)
    }))
    .ok()??;
    let root = parsed.root();
    let role = |role: Role| -> Vec<Mailbox> {
        message
            .addresses
            .iter()
            .filter(|a| a.role == role)
            .map(|a| Mailbox::new(a.name.as_deref(), &a.address))
            .collect()
    };
    let field = |name: &str| mailboxes(root.headers().value(name).and_then(|v| v.as_address()));
    let list_post = root
        .list_post()
        .iter()
        .flat_map(|list| list.mailboxes())
        .filter_map(|m| m.address())
        .filter_map(|url| {
            let url = url.trim();
            let address = url
                .get(..7)?
                .eq_ignore_ascii_case("mailto:")
                .then(|| &url[7..])?;
            let address = address.split('?').next().unwrap_or_default().trim();
            (!address.is_empty()).then(|| address.to_ascii_lowercase())
        })
        .collect();
    let through_list = root.headers().contains("List-Id") || root.headers().contains("List-Post");
    let html = html_body(&root);
    Some(Read {
        subject: message.subject.clone(),
        message_id: message.message_id.clone(),
        references: message.references.clone(),
        from: role(Role::From),
        reply_to: role(Role::ReplyTo),
        to: role(Role::To),
        cc: role(Role::Cc),
        mail_reply_to: field("Mail-Reply-To"),
        mail_followup_to: field("Mail-Followup-To"),
        list_post,
        through_list,
        date: local_date(message.date)?,
        text: message.visible_text.clone(),
        html,
        parsed,
    })
}

fn mailboxes(list: Option<AddressList<'_>>) -> Vec<Mailbox> {
    list.iter()
        .flat_map(|list| list.mailboxes())
        .filter_map(|m| {
            let address = m.address()?.trim();
            (!address.is_empty())
                .then(|| Mailbox::new(m.name().map(str::trim).filter(|n| !n.is_empty()), address))
        })
        .collect()
}

/// The HTML parts of the body, in order.
fn html_body(root: &MessageRef<'_>) -> Option<String> {
    let parts: Vec<String> = root
        .html_body()
        .filter(|p| matches!(p.kind(), PartKind::Html))
        .filter_map(|p| p.html_utf8().map(|h| h.into_owned()))
        .collect();
    (!parts.is_empty()).then(|| parts.concat())
}
