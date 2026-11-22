//! The set-apart check where mail is stored (search-mcp.md, section 7):
//! `owl-apart`'s rules, read once, give each message its verdict as the
//! sync stores or completes it, each attachment's text as it is indexed,
//! and each text again on its way to an agent. The rescan checks again,
//! from their blobs, the messages stored before the rules or under older
//! ones: newest first, a few at a time on the store's thread. What an
//! agent sees of an account is its [`audience`].

use std::sync::LazyLock;

use owl_apart::{Message, Parsing, Rules};
use owl_config::Account;
use owl_store::{Apart, Audience, ReadError, RescanAt, Store, StoreError};
use owl_types::{AgentsRead, Origin};

/// owl-apart's "unsure": what could not be checked.
pub const UNSURE: u8 = 4;

/// Damage that loses text: what was read may not be all the message
/// says (owl-mime's names). A charset guessed, or a missing blank line,
/// loses none.
pub(crate) const TEXT_DAMAGE: [&str; 5] = [
    "malformed_transfer_encoding",
    "unknown_transfer_encoding",
    "malformed_charset",
    "nesting_limit",
    "limit_reached",
];

static RULES: LazyLock<Option<Rules>> = LazyLock::new(|| match Rules::builtin() {
    Ok(rules) => Some(rules),
    Err(e) => {
        tracing::error!(error = %e, "the set-apart rules do not read: every message is unsure");
        None
    }
});

/// The rules' version this program checks with; 0 when they do not read,
/// and every message is then never checked.
pub fn version() -> u32 {
    RULES.as_ref().map_or(0, Rules::version)
}

/// A message's verdict.
pub(crate) fn verdict(message: &Message<'_>) -> Apart {
    match RULES.as_ref() {
        Some(rules) => Apart {
            reasons: rules.check(message).reasons.bits(),
            version: rules.version(),
        },
        None => Apart::default(),
    }
}

/// An attachment's extracted text's verdict, which joins its message's.
pub fn attachment_text(text: &str) -> Apart {
    match RULES.as_ref() {
        Some(rules) => Apart {
            reasons: rules.check_attachment_text(text).reasons.bits(),
            version: rules.version(),
        },
        None => Apart::default(),
    }
}

/// The reasons a text about to reach an agent trips, checked again as it
/// leaves (a newer worker could extract differently): its message is
/// then set apart there and then ([`Store::add_apart`]), and the answer
/// becomes a stub. Unsure when the rules do not read.
pub fn outgoing(text: &str) -> u8 {
    RULES.as_ref().map_or(UNSURE, |rules| {
        rules.check_attachment_text(text).reasons.bits()
    })
}

/// owl-apart's bits the account's toggles count.
const SECRET: u8 = 1;
const CONFIDENTIAL: u8 = 2;

/// Who a connection's results are for (search-mcp.md, section 6): the user
/// sees everything; an agent sees the account under its rights, its
/// set-apart toggles and senders. Read from the configuration as it is
/// when each request comes, so a toggle or a sender acts on the next one,
/// with no rescan.
pub fn audience(origin: Origin, settings: &Account) -> Audience {
    if origin != Origin::Mcp {
        return Audience::User;
    }
    let mut mask = 0;
    if settings.set_apart_secrets {
        mask |= SECRET;
    }
    if settings.set_apart_confidential {
        mask |= CONFIDENTIAL;
    }
    Audience::Agent {
        read: settings.agents_read,
        mask,
        senders: settings.set_apart_senders.clone(),
    }
}

/// A whole message's reasons as it leaves for an agent: checked again as
/// this program parses it, which may not be as the one that stored it.
/// Unsure when the rules do not read.
pub fn outgoing_message(m: &owl_mime::Message) -> u8 {
    let names: Vec<&str> = m
        .attachments
        .iter()
        .filter_map(|a| a.name.as_deref())
        .collect();
    let types: Vec<&str> = m.content_types.iter().map(String::as_str).collect();
    let damaged = m.damage.iter().any(|d| TEXT_DAMAGE.contains(&d.as_str()));
    let message = Message {
        subject: &m.subject,
        visible_text: &m.visible_text,
        hidden_text: &m.hidden_text,
        attachment_names: &names,
        content_types: &types,
        parsing: if damaged {
            Parsing::Damaged
        } else {
            Parsing::Whole
        },
    };
    RULES
        .as_ref()
        .map_or(UNSURE, |rules| rules.check(&message).reasons.bits())
}

/// The reasons among `reasons` that set mail apart for `audience`: an
/// agent's under `all-but-set-apart`, by its toggles, unsure always.
pub fn counted(audience: &Audience, reasons: u8) -> u8 {
    match audience {
        Audience::Agent {
            read: AgentsRead::AllButSetApart,
            mask,
            ..
        } => reasons & (mask | UNSURE),
        _ => 0,
    }
}

/// What one step of the rescan did.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct Rescanned {
    /// Messages checked again.
    pub checked: u64,
    /// Where the next step starts; `None` once the oldest was looked at.
    pub next: Option<RescanAt>,
}

/// Messages looked at in one step: enough to skip what is checked quickly,
/// few enough that the writer never holds long.
const SCAN: u32 = 2_000;
/// Messages checked again in one step, each read from its blob and parsed.
const CHECK: usize = 25;

/// One step of the rescan, on the store's thread, from `after` (`None`:
/// the newest message). Nothing is remembered between steps but where
/// they are: a kill mid-rescan costs the walk down to where it was, the
/// messages left unchecked staying set apart until it gets there.
pub fn rescan_step(store: &mut Store, after: Option<RescanAt>) -> Result<Rescanned, StoreError> {
    let version = version();
    if version == 0 {
        // No rules: nothing can be checked, and everything stays unsure.
        return Ok(Rescanned {
            checked: 0,
            next: None,
        });
    }
    let page = store.to_recheck(after, SCAN, CHECK)?;
    let mut checked = 0;
    for m in &page.to_check {
        if m.headers_only {
            let apart = verdict(&Message {
                subject: &m.subject,
                ..Message::default()
            });
            store.rechecked(m.id, apart, None)?;
        } else {
            match store.read_raw(m.id) {
                Ok(raw) => {
                    let message = crate::message::read_whole(&raw, m.internal_date);
                    let snippet = owl_store::snippet(&message);
                    store.rechecked(m.id, message.apart, snippet.as_deref())?;
                }
                Err(ReadError::Store(e)) => return Err(e),
                Err(e) => {
                    // Its file is gone or altered: nothing to check it by.
                    tracing::warn!(message = m.id.0, error = %e, "a message cannot be read: unsure");
                    store.rechecked(
                        m.id,
                        Apart {
                            reasons: UNSURE,
                            version,
                        },
                        None,
                    )?;
                }
            }
        }
        checked += 1;
    }
    Ok(Rescanned {
        checked,
        next: page.next,
    })
}
