use std::collections::HashMap;
use std::fmt;
use std::future::Future;
use std::sync::Mutex;
use std::time::{Duration, Instant};

use owl_types::{AccountId, Words};

use crate::{Keyring, KeyringError, Secret};

/// A token is renewed this long before it expires (copy.md section 5).
pub const RENEW_BEFORE: Duration = Duration::from_secs(5 * 60);

/// The account asking to sign in, as its configuration says.
#[derive(Debug, Clone, Copy)]
pub struct Who<'a> {
    pub account: &'a AccountId,
    /// Its name, for the words ("Travail").
    pub name: &'a str,
    /// The address it signs in as.
    pub address: &'a str,
    /// GNOME's own id of the account, when the configuration has it.
    pub goa_account: Option<&'a str>,
}

/// What a connection signs in with.
#[derive(Clone, PartialEq, Eq)]
pub enum Credentials {
    /// A token from GNOME's accounts (SASL XOAUTH2), held in memory only.
    OAuth2 {
        user: String,
        token: Secret,
        /// On the monotonic clock.
        expires: Instant,
        /// When to ask for a new one: [`RENEW_BEFORE`] its end, and never
        /// before half its life, so a short token is not asked for again
        /// and again.
        renew_at: Instant,
        /// GNOME's id of the account it came from, for the configuration
        /// when it changed.
        goa_account: String,
    },
    AppPassword {
        user: String,
        password: Secret,
    },
}

impl Credentials {
    /// A token got at `asked`, good for `lifetime` from then.
    pub fn oauth2(
        user: &str,
        token: Secret,
        asked: Instant,
        lifetime: Duration,
        goa_account: &str,
    ) -> Credentials {
        let renew_after = lifetime.saturating_sub(RENEW_BEFORE).max(lifetime / 2);
        Credentials::OAuth2 {
            user: user.to_owned(),
            token,
            expires: asked + lifetime,
            renew_at: asked + renew_after,
            goa_account: goa_account.to_owned(),
        }
    }

    /// When a session signed in with these must be opened again with new
    /// ones; never for an app password.
    pub fn renew_at(&self) -> Option<Instant> {
        match self {
            Credentials::OAuth2 { renew_at, .. } => Some(*renew_at),
            Credentials::AppPassword { .. } => None,
        }
    }
}

/// Logs may print credentials: the kind only, never the user's address nor
/// the secret.
impl fmt::Debug for Credentials {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            Credentials::OAuth2 {
                expires, renew_at, ..
            } => f
                .debug_struct("OAuth2")
                .field("expires", expires)
                .field("renew_at", renew_at)
                .finish_non_exhaustive(),
            Credentials::AppPassword { .. } => {
                f.debug_struct("AppPassword").finish_non_exhaustive()
            }
        }
    }
}

/// The answer of the sign-in interface for an account (SYNC-70, S4). Each
/// outcome but the first carries words for people, which logs never show.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum SignInOutcome {
    Credentials(Credentials),
    /// Refused, revoked or forgotten: network work stops, local work goes
    /// on, and the user is asked once.
    NeedsSignIn {
        words: Words,
    },
    /// What signs in is not there: the keyring is absent or locked, GNOME's
    /// accounts are absent.
    Unavailable {
        words: Words,
    },
    /// A passing failure.
    TryLater {
        words: Words,
    },
}

impl SignInOutcome {
    /// The words for people, but for credentials.
    pub fn words(&self) -> Option<&Words> {
        match self {
            SignInOutcome::Credentials(_) => None,
            SignInOutcome::NeedsSignIn { words }
            | SignInOutcome::Unavailable { words }
            | SignInOutcome::TryLater { words } => Some(words),
        }
    }
}

/// Where a connection gets its credentials, asked for each connection.
pub trait SignIn {
    fn credentials(&self, who: &Who<'_>) -> impl Future<Output = SignInOutcome> + Send;
}

/// App passwords, kept in the keyring.
#[derive(Debug, Clone)]
pub struct AppPasswordSignIn {
    keyring: Keyring,
}

impl AppPasswordSignIn {
    pub fn new(keyring: Keyring) -> AppPasswordSignIn {
        AppPasswordSignIn { keyring }
    }
}

impl SignIn for AppPasswordSignIn {
    async fn credentials(&self, who: &Who<'_>) -> SignInOutcome {
        match self.keyring.app_password(who.account).await {
            Ok(Some(password)) => SignInOutcome::Credentials(Credentials::AppPassword {
                user: who.address.to_owned(),
                password,
            }),
            Ok(None) => SignInOutcome::NeedsSignIn {
                words: Words::new(format!(
                    "No app password is kept for {}: sign in again",
                    who.name
                )),
            },
            Err(e @ (KeyringError::Absent | KeyringError::Locked)) => SignInOutcome::Unavailable {
                words: Words::new(e.to_string()),
            },
            Err(e @ KeyringError::Failed(_)) => SignInOutcome::TryLater {
                words: Words::new(e.to_string()),
            },
        }
    }
}

/// A test double: answers what the test set for each account, and *needs
/// sign-in* for the others.
#[derive(Debug, Default)]
pub struct ScriptedSignIn {
    outcomes: Mutex<HashMap<AccountId, SignInOutcome>>,
}

impl ScriptedSignIn {
    pub fn set(&self, account: &AccountId, outcome: SignInOutcome) {
        self.outcomes
            .lock()
            .unwrap_or_else(|e| e.into_inner())
            .insert(account.clone(), outcome);
    }
}

impl SignIn for ScriptedSignIn {
    async fn credentials(&self, who: &Who<'_>) -> SignInOutcome {
        let outcomes = self.outcomes.lock().unwrap_or_else(|e| e.into_inner());
        outcomes
            .get(who.account)
            .cloned()
            .unwrap_or_else(|| SignInOutcome::NeedsSignIn {
                words: Words::new(format!("{} has no scripted credentials", who.account)),
            })
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_token_is_renewed_five_minutes_before_its_end_or_halfway() {
        let asked = Instant::now();
        let hour =
            Credentials::oauth2("a", Secret::new("t"), asked, Duration::from_secs(3600), "g");
        assert_eq!(hour.renew_at(), Some(asked + Duration::from_secs(3300)));
        let short = Credentials::oauth2("a", Secret::new("t"), asked, Duration::from_secs(4), "g");
        assert_eq!(short.renew_at(), Some(asked + Duration::from_secs(2)));
        let password = Credentials::AppPassword {
            user: "a".to_owned(),
            password: Secret::new("p"),
        };
        assert_eq!(password.renew_at(), None);
    }
}
