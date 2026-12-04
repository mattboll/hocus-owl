//! GNOME Online Accounts (decision 0006, spike 12, copy.md section 5): on
//! Linux, read on the session bus; elsewhere there are none, and an
//! account signs in with an app password (docs/spikes/14-macos.md).

use std::time::Duration;

use crate::sign_in::SignInOutcome;

#[cfg(target_os = "linux")]
mod dbus;
#[cfg(not(target_os = "linux"))]
mod elsewhere;

#[cfg(target_os = "linux")]
pub use dbus::{GoaChanges, GoaSignIn};
#[cfg(not(target_os = "linux"))]
pub use elsewhere::{GoaChanges, GoaSignIn};

/// A token's life when GOA says none (`expires_in` 0 or less): Google's
/// last an hour, and one taken as already over would be asked for again
/// and again.
pub const UNKNOWN_LIFETIME: Duration = Duration::from_secs(50 * 60);

/// Whether GNOME's accounts have a Google account for an address.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum GoaLookup {
    /// GNOME's id of the account.
    Found(String),
    /// GNOME's accounts answered, with no Google account for the address.
    Missing,
    /// They could not be asked: why, as signing in would say it.
    Unanswered(SignInOutcome),
}

/// What GNOME's accounts say of an account now, by its flags.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum GoaStanding {
    /// There, mail on, no attention needed: its object's path.
    Fine { path: String },
    /// There, but mail off or attention needed.
    Refusing { path: String },
    /// No Google account for the address.
    Missing,
    /// GNOME's accounts could not be asked.
    Unanswered,
}

/// A Google account of GNOME's, as the add sheet lists it.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct GoogleAccount {
    /// GNOME's own id of the account.
    pub id: String,
    /// The address, as the user typed it at Google's sign-in.
    pub identity: String,
    pub mail_disabled: bool,
}

/// What a change of GNOME's accounts touched.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum Touched {
    /// An account's object, by its path: its properties changed, or its
    /// interfaces were added or removed.
    Account(String),
    /// GNOME's accounts started or stopped.
    Owner,
    /// A signal under GNOME's path that names no account.
    Other,
}
