//! Drafts and the outbox (writing.md, sections 4, 6 and 13): their ids and
//! the states the store keeps them in. Sending is the outbox's, never a
//! gesture's: no [`crate::GestureKind`] sends.

use std::fmt;
use std::time::Duration;

use serde::{Deserialize, Serialize};

/// A draft's row in its account's store.
#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord, Hash, Serialize, Deserialize)]
#[serde(transparent)]
pub struct DraftId(pub i64);

/// An outbox entry's row in its account's store.
#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord, Hash, Serialize, Deserialize)]
#[serde(transparent)]
pub struct OutboxId(pub i64);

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

/// Envoyer's undo delay (writing.md section 6, confirmed): an entry is
/// held this long before it goes, from the start again after a restart.
pub const HOLD: Duration = Duration::from_secs(10);

/// A state kept as text in the store, under the name its enum gives it.
macro_rules! named {
    ($(#[$doc:meta])* $name:ident { $($(#[$vdoc:meta])* $variant:ident = $text:literal,)+ }) => {
        $(#[$doc])*
        #[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, Serialize, Deserialize)]
        #[serde(rename_all = "snake_case")]
        pub enum $name {
            $($(#[$vdoc])* $variant,)+
        }

        impl $name {
            pub const ALL: &[$name] = &[$($name::$variant,)+];

            pub fn as_str(self) -> &'static str {
                match self {
                    $($name::$variant => $text,)+
                }
            }

            pub fn parse(text: &str) -> Option<$name> {
                $name::ALL.iter().copied().find(|v| v.as_str() == text)
            }
        }

        impl fmt::Display for $name {
            fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
                f.write_str(self.as_str())
            }
        }
    };
}

named! {
    /// What a draft was opened as.
    DraftMode {
        New = "new",
        Reply = "reply",
        ReplyAll = "reply_all",
        Forward = "forward",
    }
}

named! {
    /// What a `mailto:` link asked that it is never given (daily-use.md,
    /// section 6.1; CONT-14): named by kind on the composer's line, never
    /// by value; in this order there.
    LeftOut {
        /// `attach=`, `attachment=`: a file on this computer.
        Attachment = "attachment",
        Bcc = "bcc",
        From = "from",
        /// Any other header: `in-reply-to=`, `references=`, …
        Headers = "headers",
    }
}

/// Why a reply goes where it goes, when the composer must say it
/// (writing.md, section 3; CONT-02, CONT-03, CONT-04): one line each under
/// the recipients, as the draft is made. The names are the original's, as
/// its headers gave them (the address when it named none).
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(tag = "kind", rename_all = "snake_case")]
pub enum ReplyWhy {
    /// The user was in neither To nor Cc: Répondre à tous went to `to`
    /// alone (CONT-02).
    Bcc { to: String },
    /// An address of another of the user's accounts, left out of a
    /// reply-all: never silently (CONT-03).
    Removed { address: String },
    /// `Reply-To` (or `Mail-Reply-To`) chose another address than the
    /// author's, `name`'s (CONT-04).
    ReplyTo { name: String },
    /// The reply goes to one of the user's own addresses (CONT-04).
    ToMe { address: String },
}

named! {
    /// A draft's life here.
    DraftState {
        /// In the composer.
        Open = "open",
        /// In Brouillons, or in its conversation.
        Closed = "closed",
        /// Changed here and on the server since its base: the conflict
        /// sheet asks (S16).
        Conflict = "conflict",
        /// Its base is gone from the server with no successor: "supprimé
        /// ou envoyé ailleurs".
        GoneElsewhere = "gone_elsewhere",
        /// In the outbox.
        Sending = "sending",
        Sent = "sent",
        /// Supprimer, or an agent's draft undone.
        Discarded = "discarded",
    }
}

impl DraftState {
    /// A draft the user sees and may change: Brouillons lists it.
    pub fn live(self) -> bool {
        matches!(
            self,
            DraftState::Open
                | DraftState::Closed
                | DraftState::Conflict
                | DraftState::GoneElsewhere
        )
    }
}

named! {
    /// Where a draft's version was written.
    Written {
        Here = "here",
        /// On the phone or the web page: a successor taken.
        Elsewhere = "elsewhere",
    }
}

named! {
    /// A draft's version and the server.
    VersionState {
        /// Here only.
        Local = "local",
        OnServer = "on_server",
        /// A newer version took its place on the server.
        Replaced = "replaced",
        /// Moved to the server's `\Trash`.
        Trashed = "trashed",
    }
}

named! {
    /// An outbox entry's state (section 6, SYNC-20, SYNC-23), persisted at
    /// every change; [`OutboxState::may_become`] is its graph.
    OutboxState {
        /// The undo delay, on the monotonic clock.
        Held = "held",
        /// Ready, waiting for the network or the account.
        Queued = "queued",
        /// The SMTP session runs.
        Submitting = "submitting",
        /// `250` to the final dot: sent for sure; the copy in Envoyés
        /// remains.
        Accepted = "accepted",
        Sent = "sent",
        /// A 4xx, or the connection lost before the final dot: sent again
        /// after the account's backoff.
        Deferred = "deferred",
        /// A 5xx, with the server's words.
        Rejected = "rejected",
        /// Lost after the final dot: never sent again by itself.
        Unknown = "unknown",
        /// Looked for in Envoyés (Gmail).
        Checking = "checking",
        NotFound = "not_found",
        /// The draft is back in Brouillons.
        Cancelled = "cancelled",
    }
}

impl OutboxState {
    /// Whether an entry in `self` may move to `next`: section 6's graph,
    /// and nothing else.
    pub fn may_become(self, next: OutboxState) -> bool {
        use OutboxState::*;
        matches!(
            (self, next),
            (Held, Queued | Cancelled)
                | (Queued, Submitting | Cancelled)
                | (Submitting, Accepted | Rejected | Deferred | Unknown)
                | (Accepted, Sent)
                | (Deferred, Queued | Rejected | Cancelled)
                | (Unknown, Checking | Queued | Cancelled)
                | (Checking, Sent | NotFound)
                | (NotFound, Queued | Cancelled)
                | (Rejected, Cancelled)
        )
    }

    /// Nothing more happens to it.
    pub fn ended(self) -> bool {
        matches!(self, OutboxState::Sent | OutboxState::Cancelled)
    }
}

named! {
    /// Where an entry's copy in Envoyés stands (SYNC-11, SYNC-14,
    /// SYNC-22); [`SentCopy::may_become`] is its graph.
    SentCopy {
        /// The server files it itself: found by its Message-ID.
        ServerSaves = "server_saves",
        /// To append, on a plain server: never tried, or refused (the
        /// server's words on the entry), tried again later.
        Pending = "pending",
        /// Its `APPEND` may have reached the server, its answer unheard:
        /// Sent is searched for its Message-ID before anything is sent
        /// again (SYNC-14).
        Appending = "appending",
        Appended = "appended",
        Found = "found",
        /// A server without a Sent folder: no copy.
        None = "none",
    }
}

impl SentCopy {
    /// A copy the account still owes, on a plain server that does not file
    /// its own: to append, or perhaps appended.
    pub fn owed(self) -> bool {
        matches!(self, SentCopy::Pending | SentCopy::Appending)
    }

    /// Whether a copy in `self` may move to `next`. A plain server's:
    /// `pending` → `appending` → `appended`, back to `pending` when the
    /// server refused it; `none` when there is no Sent; `found` when the
    /// server filed its own before any `APPEND`; `server_saves` once the
    /// server is seen filing its own, whether ours went or not: its own
    /// copy is looked for. The server's: `found`.
    pub fn may_become(self, next: SentCopy) -> bool {
        use SentCopy::*;
        matches!(
            (self, next),
            (Pending, Appending | ServerSaves | Found | None)
                | (Appending, Pending | Appended | ServerSaves)
                | (ServerSaves, Found)
        )
    }
}

/// The names a plain server's Sent folder is found by when none has the
/// special use `\Sent` (opening.md section 3.2), at the top or under
/// INBOX; never created.
pub const SENT_NAMES: [&str; 5] = [
    "Sent",
    "Sent Items",
    "Sent Messages",
    "Envoyés",
    "Éléments envoyés",
];

/// How a mailbox's name for people ranks as a Sent folder found by name,
/// the lowest first: one of [`SENT_NAMES`], in its order, whatever its
/// case, at the top before under INBOX (`INBOX.Sent`, `INBOX/Sent`).
/// `None` for any other name.
pub fn sent_name_rank(name: &str) -> Option<usize> {
    let (leaf, under_inbox) = match name.get(..6) {
        Some(head)
            if head.eq_ignore_ascii_case("INBOX.") || head.eq_ignore_ascii_case("INBOX/") =>
        {
            (&name[6..], 1)
        }
        _ => (name, 0),
    };
    let leaf = leaf.to_lowercase();
    SENT_NAMES
        .iter()
        .position(|sent| sent.to_lowercase() == leaf)
        .map(|i| 2 * i + under_inbox)
}

named! {
    /// Why an account's submission server takes nothing now, though it
    /// answers (opening.md section 3.2): said in the account's state (a
    /// warning of its `sync`) and on the outbox's bar while an entry waits.
    /// Never sent without TLS, never a password tried where `PLAIN` is not
    /// offered, never a certificate bypassed.
    SendTrouble {
        /// No `STARTTLS` on a port that needs it, its upgrade refused, or
        /// no TLS where it should begin at the first byte.
        NoTls = "smtp_no_tls",
        /// No `AUTH PLAIN` offered once TLS is up.
        NoPlain = "smtp_no_plain",
        /// The server's certificate did not verify.
        Certificate = "smtp_certificate",
    }
}

named! {
    /// Who files the account's sent mail, as last seen (`meta.sent_copy`).
    SentCopyBy {
        /// Gmail, or a plain server seen filing its own.
        Server = "server",
        Client = "client",
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn the_outbox_s_graph_ends_in_sent_or_cancelled() {
        for state in OutboxState::ALL {
            let next: Vec<_> = OutboxState::ALL
                .iter()
                .filter(|n| state.may_become(**n))
                .collect();
            assert_eq!(next.is_empty(), state.ended(), "{state}");
            assert!(!state.may_become(*state), "{state}");
        }
        // Lost after the final dot: never queued again but by the user, and
        // never from what is sent.
        assert!(!OutboxState::Submitting.may_become(OutboxState::Queued));
        assert!(!OutboxState::Checking.may_become(OutboxState::Queued));
        assert!(!OutboxState::Rejected.may_become(OutboxState::Queued));
        assert!(!OutboxState::Accepted.may_become(OutboxState::Cancelled));
    }

    /// An agent's record cannot hold a discard (the user's alone), and no
    /// kind is named as sending.
    #[test]
    fn no_kind_sends_and_a_discard_is_the_user_s() {
        use crate::GestureKind;
        assert_eq!(GestureKind::DiscardDraft.needs(), None);
        for kind in GestureKind::ALL {
            assert!(!kind.name().contains("send"), "{}", kind.name());
            assert_eq!(GestureKind::from_name(kind.name()), Some(kind));
        }
    }

    #[test]
    fn a_copy_s_graph_ends_appended_found_or_none() {
        for copy in SentCopy::ALL {
            let next: Vec<_> = SentCopy::ALL
                .iter()
                .filter(|n| copy.may_become(**n))
                .collect();
            let ended = matches!(copy, SentCopy::Appended | SentCopy::Found | SentCopy::None);
            assert_eq!(next.is_empty(), ended, "{copy}");
            assert_eq!(SentCopy::parse(copy.as_str()), Some(*copy));
        }
        // An APPEND perhaps made is searched for, never made again blind.
        assert!(!SentCopy::Appending.may_become(SentCopy::Appending));
        assert!(!SentCopy::Appending.may_become(SentCopy::None));
    }

    #[test]
    fn the_sent_folder_is_found_by_these_names_only() {
        assert_eq!(sent_name_rank("Sent"), Some(0));
        assert_eq!(sent_name_rank("INBOX.Sent"), Some(1));
        assert_eq!(sent_name_rank("inbox/sent items"), Some(3));
        assert_eq!(sent_name_rank("Envoyés"), Some(6));
        assert_eq!(sent_name_rank("ÉLÉMENTS ENVOYÉS"), Some(8));
        for other in [
            "Sent/2025",
            "Drafts",
            "INBOX",
            "Outbox",
            "Envoyé",
            "INBOX.Archive",
        ] {
            assert_eq!(sent_name_rank(other), None, "{other}");
        }
    }

    #[test]
    fn states_read_back_from_their_names() {
        for state in OutboxState::ALL {
            assert_eq!(OutboxState::parse(state.as_str()), Some(*state));
        }
        for state in DraftState::ALL {
            assert_eq!(DraftState::parse(state.as_str()), Some(*state));
        }
    }
}
