//! The user's and agents' gestures, recorded in the journal before
//! they go to the server (triage.md).

use owl_types::{AccountId, ConversationId, Gesture, LocalId};
use serde::{Deserialize, Serialize};

/// A gesture, its undo, or a refused record's fate.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(tag = "req", rename_all = "snake_case")]
pub enum GestureRequest {
    /// A change, recorded in the journal:
    /// [`GestureAnswer`](crate::GestureAnswer). It names conversations (or
    /// messages); the background process records the messages each kind
    /// touches, and names the labels of `later` and of the mark itself.
    /// `trash`, `untrash`, `spam` and `not_spam` are the user's alone.
    Gesture {
        account: AccountId,
        gesture: Gesture,
    },
    /// The window opened a conversation: marked read, a gesture Annuler
    /// skips; its "kept at the top" and "revenu" end (triage.md, section
    /// 2). The user's programs only: [`GestureAnswer`](crate::GestureAnswer).
    Opened {
        account: AccountId,
        conversation: ConversationId,
        /// Opened from Spam: its mail in Spam is what is marked read, and
        /// only that (spam.md, section 3).
        #[serde(default, skip_serializing_if = "std::ops::Not::not")]
        spam: bool,
    },
    /// Annuler, the account's last gesture: [`UndoAnswer`](crate::UndoAnswer),
    /// which says what was undone.
    Undo { account: AccountId },
    /// "Réessayer": a record the server refused waits to be sent again.
    /// The user's programs only: [`DoneAnswer`](crate::DoneAnswer).
    Retry { account: AccountId, record: i64 },
    /// "Laisser": a record the server refused is left; the server's state
    /// shows again. The user's programs only:
    /// [`DoneAnswer`](crate::DoneAnswer).
    Drop { account: AccountId, record: i64 },
    /// A conversation set apart for agents by hand, or no longer
    /// (search-mcp.md, section 7): kept by its stable identity, so new
    /// messages are apart with it. Local only, the user's alone:
    /// [`SetApartAnswer`](crate::SetApartAnswer).
    SetApart {
        account: AccountId,
        /// `t1832`, or `m4512` for a message not in a conversation yet.
        conversation: String,
        on: bool,
    },
    /// "Se désabonner" on a message (gmail-misses.md section 1.3): the
    /// window's alone, never an agent's nor the CLI's (`not_allowed`). The
    /// way is read again from the store; one-click and by mail are held
    /// `hold_ms` first: [`UnsubscribeAnswer`](crate::UnsubscribeAnswer).
    Unsubscribe {
        account: AccountId,
        message: LocalId,
    },
    /// Annuler, while it is held: [`DoneAnswer`](crate::DoneAnswer).
    UnsubscribeCancel { account: AccountId, record: i64 },
}
