//! A draft to the exact bytes of the message sent (writing.md, section 5):
//! no store, no socket, no IMAP, no network; the background process calls
//! it on a blocking thread and keeps what it gives.
//!
//! mail-builder writes the headers and the MIME structure; the headers its
//! defaults get wrong are set here (CONT-39): the Message-ID's right side
//! is the From domain, never the hostname; Date carries the computer's
//! offset; an attachment's name is written for Outlook too (`name=` as
//! encoded words beside `filename*`); text goes as quoted-printable,
//! never 7- or 8-bit. No `Bcc:` field is ever written (CONT-02): the Bcc
//! recipients are in the [`Envelope`] only. Nothing that tells two
//! accounts are one person: no `User-Agent`, `X-Mailer` or hostname.
//!
//! A reply or a forward starts from the original's bytes (section 3):
//! [`reply`] resolves who it goes to against the user's addresses ([`Me`]),
//! its subject and its threading headers; [`forward`] carries the
//! original's parts once.

mod body;
mod encode;
mod forward;
mod original;
mod quote;
mod reply;

use std::fmt;

use chrono::{DateTime, FixedOffset, Local, TimeZone};
use mail_builder::MessageBuilder;
use mail_builder::headers::Header;
use mail_builder::headers::address::Address;
use mail_builder::headers::content_type::ContentType;
use mail_builder::headers::message_id::MessageId;
use mail_builder::headers::raw::Raw;
use mail_builder::headers::text::Text;
use mail_builder::mime::MimePart;
use owl_words::Lang;

pub use forward::forward;
pub use original::Original;
pub use reply::{Answer, Me, reply};

/// A name and an address, as a header shows them.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Mailbox {
    pub name: Option<String>,
    pub address: String,
}

impl Mailbox {
    pub fn new(name: Option<&str>, address: &str) -> Mailbox {
        Mailbox {
            name: name.map(str::to_owned),
            address: address.to_owned(),
        }
    }

    /// The address's domain, lower case: what follows its last `@`.
    pub fn domain(&self) -> Option<String> {
        let (_, domain) = self.address.rsplit_once('@')?;
        (!domain.is_empty()).then(|| domain.to_ascii_lowercase())
    }
}

/// A file attached, its bytes the store's blob's.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Attachment {
    /// As the user sees it (CONT-22, CONT-23).
    pub name: String,
    /// `application/pdf`; anything that is not a plain `type/subtype`
    /// goes as `application/octet-stream`.
    pub mime_type: String,
    pub bytes: Vec<u8>,
}

/// A part the HTML names by `cid:`: sent in `multipart/related` with its
/// Content-ID (a forward's images, CONT-35).
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Inline {
    /// Without its angle brackets.
    pub content_id: String,
    pub name: Option<String>,
    pub mime_type: String,
    pub bytes: Vec<u8>,
}

/// What heads a quote.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum Heading {
    /// A reply's attribution line, the original under it with `> `.
    Reply,
    /// A forward's header block (De, Date, Objet, À), the original under
    /// it as it was (section 3).
    Forward {
        /// The original's.
        subject: String,
        /// The original's.
        to: Vec<Mailbox>,
    },
}

/// The message answered or forwarded, quoted under the new text.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Quote {
    pub heading: Heading,
    /// Who wrote it, for the attribution line.
    pub author: Mailbox,
    /// When, in the offset the attribution shows (the computer's).
    pub date: DateTime<FixedOffset>,
    /// Its visible text, quoted with `> ` in the plain part.
    pub text: String,
    /// Its HTML when it had some: quoted through the reader's sanitizer
    /// in the HTML part (CONT-33). Without, the HTML part quotes `text`.
    pub html: Option<String>,
    /// The remote images the user loaded in the reader, by URL: these
    /// stay in the quote as their URL; every other becomes its `alt` text
    /// (CONT-34).
    pub loaded_images: Vec<String>,
}

/// Everything the message is made of.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Draft {
    /// The account's own address, with its display name (section 5).
    pub from: Mailbox,
    pub to: Vec<Mailbox>,
    pub cc: Vec<Mailbox>,
    /// In the envelope only, never in a header (CONT-02).
    pub bcc: Vec<Mailbox>,
    pub subject: String,
    /// As typed, the signature with it: sent as it is, never hard-wrapped
    /// (CONT-40).
    pub text: String,
    pub quote: Option<Quote>,
    /// Without angle brackets; fixed when the draft was created (CONT-32).
    pub in_reply_to: Option<String>,
    pub references: Vec<String>,
    pub attachments: Vec<Attachment>,
    pub inline: Vec<Inline>,
    /// The account's: the attribution's words.
    pub lang: Lang,
}

/// What a message gets when it enters the outbox, kept for good so that
/// every retry sends the same bytes (SYNC-20, SYNC-21).
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Stamp {
    /// Without angle brackets: [`new_message_id`]'s.
    pub message_id: String,
    /// With the computer's offset: [`local_date`]'s.
    pub date: DateTime<FixedOffset>,
}

/// What the server takes.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct Limits {
    /// The whole message's bytes, encoding included (SMTP `SIZE`).
    pub size: u64,
    /// Recipients, Bcc included (SYNC-23).
    pub recipients: usize,
}

impl Limits {
    /// Gmail's: 25 MB with encoding (CONT-27), 100 recipients (SYNC-23).
    pub const GMAIL: Limits = Limits {
        size: 25 * 1024 * 1024,
        recipients: 100,
    };
}

/// Why a draft may not go, said in the composer before the hold.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum Refusal {
    NoRecipient,
    TooManyRecipients {
        count: usize,
        limit: usize,
    },
    /// An address that does not parse; the From address too.
    BadAddress {
        address: String,
    },
    TooLarge {
        size: u64,
        limit: u64,
    },
    /// The system gave no random bytes (a Message-ID's, a boundary's).
    NoRandom,
}

// Never the address: logs hold none.
impl fmt::Display for Refusal {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            Refusal::NoRecipient => write!(f, "no recipient"),
            Refusal::TooManyRecipients { count, limit } => {
                write!(f, "{count} recipients, {limit} at most")
            }
            Refusal::BadAddress { .. } => write!(f, "an address that does not parse"),
            Refusal::TooLarge { size, limit } => write!(f, "{size} bytes, {limit} at most"),
            Refusal::NoRandom => write!(f, "no random bytes"),
        }
    }
}

impl std::error::Error for Refusal {}

/// Who the message goes from and to, for SMTP's `MAIL FROM` and `RCPT TO`.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Envelope {
    pub from: String,
    /// To, Cc and Bcc, each address once (case-blind), in that order.
    pub recipients: Vec<String>,
}

/// A message built.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Built {
    pub bytes: Vec<u8>,
    pub envelope: Envelope,
}

/// A new Message-ID, without its angle brackets: 128 random bits, then
/// the From domain (CONT-39: never the hostname, which would tie two
/// accounts to one machine).
pub fn new_message_id(from: &Mailbox) -> Result<String, Refusal> {
    let domain = from
        .domain()
        .filter(|_| valid_address(&from.address))
        .ok_or_else(|| Refusal::BadAddress {
            address: from.address.clone(),
        })?;
    Ok(format!("{}@{domain}", random_hex()?))
}

/// A moment (seconds since the epoch) in the computer's time zone, as a
/// Date header writes it (CONT-39: `+0100` in Paris in November).
pub fn local_date(unix: i64) -> Option<DateTime<FixedOffset>> {
    Local
        .timestamp_opt(unix, 0)
        .single()
        .map(|d| d.fixed_offset())
}

/// Whether the draft may go: a recipient at least, every address parsed,
/// no more recipients than the server takes. Its envelope when it may.
pub fn check(draft: &Draft, limits: &Limits) -> Result<Envelope, Refusal> {
    let bad = |m: &Mailbox| Refusal::BadAddress {
        address: m.address.clone(),
    };
    if !valid_address(&draft.from.address) {
        return Err(bad(&draft.from));
    }
    let mut recipients: Vec<String> = Vec::new();
    for mailbox in draft.to.iter().chain(&draft.cc).chain(&draft.bcc) {
        if !valid_address(&mailbox.address) {
            return Err(bad(mailbox));
        }
        if !recipients
            .iter()
            .any(|r| r.eq_ignore_ascii_case(&mailbox.address))
        {
            recipients.push(mailbox.address.clone());
        }
    }
    if recipients.is_empty() {
        return Err(Refusal::NoRecipient);
    }
    if recipients.len() > limits.recipients {
        return Err(Refusal::TooManyRecipients {
            count: recipients.len(),
            limit: limits.recipients,
        });
    }
    Ok(Envelope {
        from: draft.from.address.clone(),
        recipients,
    })
}

/// The message's exact bytes, once [`check`] passes and they fit the
/// server's size.
pub fn build(draft: &Draft, stamp: &Stamp, limits: &Limits) -> Result<Built, Refusal> {
    let envelope = check(draft, limits)?;
    let bytes = write(draft, stamp)?;
    let size = bytes.len() as u64;
    if size > limits.size {
        return Err(Refusal::TooLarge {
            size,
            limit: limits.size,
        });
    }
    Ok(Built { bytes, envelope })
}

/// A sent message with a `Bcc:` field over it: the copy a plain server's
/// Sent folder keeps (section 6), never what is submitted.
pub fn with_bcc_field(sent: &[u8], bcc: &[Mailbox]) -> Vec<u8> {
    let mut out = Vec::with_capacity(sent.len() + 64 * bcc.len());
    if !bcc.is_empty() {
        out.extend_from_slice(b"Bcc: ");
        addresses(bcc).write_header(&mut out, 5);
    }
    out.extend_from_slice(sent);
    out
}

fn write(draft: &Draft, stamp: &Stamp) -> Result<Vec<u8>, Refusal> {
    let (plain, html) = body::bodies(draft);
    let mut message = multipart(
        "multipart/alternative",
        vec![
            encode::text_part("text/plain", &plain),
            encode::text_part("text/html", &html),
        ],
    )?;
    if !draft.inline.is_empty() {
        let mut parts = vec![message];
        parts.extend(draft.inline.iter().map(|part| {
            encode::binary_part(
                &part.mime_type,
                part.name.as_deref(),
                "inline",
                Some(&part.content_id),
                &part.bytes,
            )
        }));
        message = multipart("multipart/related", parts)?;
    }
    if !draft.attachments.is_empty() {
        let mut parts = vec![message];
        parts.extend(draft.attachments.iter().map(|file| {
            encode::binary_part(
                &file.mime_type,
                Some(&file.name),
                "attachment",
                None,
                &file.bytes,
            )
        }));
        message = multipart("multipart/mixed", parts)?;
    }

    let mut builder = MessageBuilder::new().from(mailbox(&draft.from));
    if !draft.to.is_empty() {
        builder = builder.to(addresses(&draft.to));
    }
    if !draft.cc.is_empty() {
        builder = builder.cc(addresses(&draft.cc));
    }
    builder = builder
        .subject(Text::new(one_line(&draft.subject)))
        .header("Date", Raw::new(stamp.date.to_rfc2822()))
        .message_id(MessageId::new(stamp.message_id.as_str()));
    if let Some(parent) = &draft.in_reply_to {
        builder = builder.in_reply_to(MessageId::new(parent.as_str()));
    }
    if !draft.references.is_empty() {
        builder = builder.references(MessageId::new_list(
            draft.references.iter().map(String::as_str),
        ));
    }
    let mut out = Vec::new();
    builder.body(message).serialize(&mut out);
    Ok(out)
}

/// A multipart with a boundary of 128 random bits: mail-builder's ends
/// with a value its process keeps, which two accounts' mails sent by one
/// run of the background process would share (CONT-39).
fn multipart<'x>(kind: &'static str, parts: Vec<MimePart<'x>>) -> Result<MimePart<'x>, Refusal> {
    Ok(MimePart::new(
        ContentType::new(kind).attribute("boundary", random_hex()?),
        parts,
    ))
}

/// 128 random bits, in hexadecimal.
fn random_hex() -> Result<String, Refusal> {
    let mut bits = [0u8; 16];
    getrandom::fill(&mut bits).map_err(|_| Refusal::NoRandom)?;
    Ok(bits.iter().map(|b| format!("{b:02x}")).collect())
}

fn mailbox(m: &Mailbox) -> Address<'_> {
    let name = m
        .name
        .as_deref()
        .map(one_line)
        .filter(|n| !n.trim().is_empty());
    Address::new_address(name, m.address.as_str())
}

fn addresses(list: &[Mailbox]) -> Address<'_> {
    Address::new_list(list.iter().map(mailbox).collect())
}

/// Header text on one line: control characters (a pasted line break)
/// become spaces.
fn one_line(text: &str) -> String {
    text.chars()
        .map(|c| if c.is_control() { ' ' } else { c })
        .collect()
}

/// An address as a header and SMTP take it: ASCII, one `@`, a local part
/// of atom characters and dots, a domain of dotted labels. Quoted local
/// parts and international addresses are refused rather than written
/// wrong.
fn valid_address(address: &str) -> bool {
    let Some((local, domain)) = address.rsplit_once('@') else {
        return false;
    };
    let atom = |c: char| c.is_ascii_alphanumeric() || "!#$%&'*+-/=?^_`{|}~.".contains(c);
    let label = |l: &str| {
        !l.is_empty()
            && l.len() <= 63
            && !l.starts_with('-')
            && !l.ends_with('-')
            && l.chars().all(|c| c.is_ascii_alphanumeric() || c == '-')
    };
    !local.is_empty()
        && local.len() <= 64
        && local.chars().all(atom)
        && !local.starts_with('.')
        && !local.ends_with('.')
        && !local.contains("..")
        && domain.len() <= 253
        && domain.contains('.')
        && domain.split('.').all(label)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn addresses_that_parse() {
        for good in [
            "ana@example.com",
            "a.b+tag@x.example",
            "o'neil@mail.example",
        ] {
            assert!(valid_address(good), "{good}");
        }
        for bad in [
            "ana",
            "@example.com",
            "ana@",
            "ana@localhost",
            "ana@exa mple.com",
            "a..b@example.com",
            ".a@example.com",
            "\"a b\"@example.com",
            "anaïs@example.com",
            "ana@-x.example",
            "ana@example.com\r\nBcc: z@z.example",
        ] {
            assert!(!valid_address(bad), "{bad}");
        }
    }
}
