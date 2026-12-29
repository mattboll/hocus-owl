//! The background process and its window: status, subscriptions, the
//! window shown and its state, the bug report, what the window found.

use owl_types::{AccountId, LocalId};
use serde::{Deserialize, Serialize};

/// The window's or a client's request about the background process.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(tag = "req", rename_all = "snake_case")]
pub enum WindowRequest {
    /// Each account's state: [`StatusAnswer`](crate::StatusAnswer).
    Status,
    /// `changed` events for the account, from the first after `after`:
    /// [`SubscribeAnswer`](crate::SubscribeAnswer).
    Subscribe {
        account: AccountId,
        #[serde(default)]
        after: i64,
    },
    /// The window shown, on `account` when named: the one connected is
    /// told `show`, else one is started: [`ShowAnswer`](crate::ShowAnswer).
    /// With `mailto`, a link the desktop handed `hocus-owl` (daily-use.md,
    /// section 6.3): the window opens a new message on it.
    ShowWindow {
        #[serde(default, skip_serializing_if = "Option::is_none")]
        account: Option<AccountId>,
        #[serde(default, skip_serializing_if = "Option::is_none")]
        mailto: Option<String>,
    },
    /// The window's focus and its account, sent when either changes
    /// (daily-use.md, section 1.8): focused on an account, he looks at its
    /// mail, so its notifications close and none goes out for it. The
    /// window's alone: [`DoneAnswer`](crate::DoneAnswer).
    WindowState {
        focused: bool,
        #[serde(default, skip_serializing_if = "Option::is_none")]
        account: Option<AccountId>,
    },
    /// The background process's report for a bug: states, versions,
    /// counters, never mail nor an address:
    /// [`ReportAnswer`](crate::ReportAnswer).
    Report,
    /// A message whose file the window found damaged: checked again here,
    /// and marked when it is: [`DamagedAnswer`](crate::DamagedAnswer).
    Damaged {
        account: AccountId,
        message: LocalId,
    },
    /// The window's reader runs without user and network namespaces of
    /// its own: the system refused them with `errno`. Kept until the
    /// background process stops, for `hocus-owl status`:
    /// [`DoneAnswer`](crate::DoneAnswer).
    ReaderRefused { errno: i32 },
}
