//! The keyring that keeps app passwords: the Secret Service on Linux;
//! none elsewhere yet (macOS's Keychain, docs/spikes/14-macos.md).

use std::fmt;

#[cfg(not(target_os = "linux"))]
mod elsewhere;
#[cfg(target_os = "linux")]
mod secret_service;

#[cfg(not(target_os = "linux"))]
pub use elsewhere::Keyring;
#[cfg(target_os = "linux")]
pub use secret_service::Keyring;
#[cfg(target_os = "linux")]
pub(crate) use secret_service::is_absent;

/// Why the keyring could not be used, in words for people.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum KeyringError {
    /// No Secret Service runs.
    Absent,
    /// It runs, locked; hocus-owl never prompts from the background.
    Locked,
    /// Anything else it answered; worth trying again later.
    Failed(String),
}

impl fmt::Display for KeyringError {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            KeyringError::Absent => f.write_str(
                "No keyring is running (no Secret Service): \
                 app passwords cannot be kept or read without one",
            ),
            KeyringError::Locked => f.write_str(
                "The keyring is locked: unlock it to let Hocus Owl read its app passwords",
            ),
            KeyringError::Failed(why) => write!(f, "The keyring did not answer as expected: {why}"),
        }
    }
}

impl std::error::Error for KeyringError {}
