//! The set-apart check where mail is stored (search-mcp.md, section 7):
//! `owl-apart`'s rules, read once, give each message its verdict as the
//! sync stores or completes it, each attachment's text as it is indexed,
//! and each text again on its way to an agent (the rescan,
//! [`crate::rescan`], checks again what was stored before them). What an
//! agent sees of an account is its [`audience`].

use std::sync::LazyLock;

use owl_apart::{Message, Parsing, Rules};
use owl_config::Account;
use owl_store::{Apart, Audience};
use owl_types::apart::{CONFIDENTIAL, SECRET, UNSURE};
use owl_types::{AgentsRead, Origin};

/// Damage that loses text: what was read may not be all the message
/// says (owl-mime's names). A charset guessed, or a missing blank line,
/// loses none.
const TEXT_DAMAGE: [&str; 5] = [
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
fn verdict(message: &Message<'_>) -> Apart {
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

/// What the check reads of a whole message as owl-mime parsed it, given
/// to `check`.
fn as_checked<T>(m: &owl_mime::Message, check: impl FnOnce(&Message<'_>) -> T) -> T {
    let names: Vec<&str> = m
        .attachments
        .iter()
        .filter_map(|a| a.name.as_deref())
        .collect();
    let types: Vec<&str> = m.content_types.iter().map(String::as_str).collect();
    let damaged = m.damage.iter().any(|d| TEXT_DAMAGE.contains(&d.as_str()));
    check(&Message {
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
    })
}

/// A whole message's verdict, as it is stored, and its visible text
/// folded once, for the check and for the index (smoothness.md, section
/// 2.3).
pub(crate) fn of_whole(m: &owl_mime::Message) -> (Apart, String) {
    let folded = owl_apart::fold(&m.visible_text);
    let apart = as_checked(m, |message| match RULES.as_ref() {
        Some(rules) => Apart {
            reasons: rules.check_folded(message, &folded).reasons.bits(),
            version: rules.version(),
        },
        None => Apart::default(),
    });
    (apart, folded)
}

/// A message here by its headers only: what there is to search is what
/// is checked, its subject and its top Content-Type (encrypted mail). The
/// whole message is checked again when it comes.
pub(crate) fn of_headers(subject: &str, top_type: Option<&str>, parsed: bool) -> Apart {
    let types: Vec<&str> = top_type.into_iter().collect();
    verdict(&Message {
        subject,
        content_types: &types,
        parsing: if parsed {
            Parsing::Whole
        } else {
            Parsing::Failed
        },
        ..Message::default()
    })
}

/// A whole message owl-mime could not read: unsure, and what its subject
/// says.
pub(crate) fn of_unreadable(subject: &str) -> Apart {
    verdict(&Message {
        subject,
        parsing: Parsing::Failed,
        ..Message::default()
    })
}

/// A whole message's reasons as it leaves for an agent: checked again as
/// this program parses it, which may not be as the one that stored it.
/// Unsure when the rules do not read.
pub fn outgoing_message(m: &owl_mime::Message) -> u8 {
    match RULES.as_ref() {
        Some(rules) => as_checked(m, |message| rules.check(message).reasons.bits()),
        None => UNSURE,
    }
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
