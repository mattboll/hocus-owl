use std::collections::HashMap;
use std::fmt;
use std::future::Future;
use std::sync::Mutex;
use std::time::Instant;

use owl_types::AccountId;

use crate::{Keyring, KeyringError, Secret};

/// What a connection signs in with.
#[derive(Clone, PartialEq, Eq)]
pub enum Credentials {
    /// A token from GNOME's accounts (SASL XOAUTH2), held in memory only.
    OAuth2 {
        user: String,
        token: Secret,
        /// On the monotonic clock.
        expires: Instant,
    },
    AppPassword {
        user: String,
        password: Secret,
    },
}

/// Logs may print credentials: the kind only, never the user's address nor
/// the secret.
impl fmt::Debug for Credentials {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            Credentials::OAuth2 { expires, .. } => f
                .debug_struct("OAuth2")
                .field("expires", expires)
                .finish_non_exhaustive(),
            Credentials::AppPassword { .. } => {
                f.debug_struct("AppPassword").finish_non_exhaustive()
            }
        }
    }
}

/// The answer of the sign-in interface for an account (SYNC-70, S4). Each
/// outcome but the first carries words for people.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum SignInOutcome {
    Credentials(Credentials),
    /// Refused, revoked or forgotten: network work stops, local work goes
    /// on, and the user is asked once.
    NeedsSignIn {
        words: String,
    },
    /// What signs in is not there: the keyring is absent or locked, GNOME's
    /// accounts are absent.
    Unavailable {
        words: String,
    },
    /// A passing failure.
    TryLater {
        words: String,
    },
}

/// Where a connection gets its credentials, asked for each connection.
pub trait SignIn {
    /// `account`'s credentials, `user` being the name it signs in as (its
    /// address).
    fn credentials(
        &self,
        account: &AccountId,
        user: &str,
    ) -> impl Future<Output = SignInOutcome> + Send;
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
    async fn credentials(&self, account: &AccountId, user: &str) -> SignInOutcome {
        match self.keyring.app_password(account).await {
            Ok(Some(password)) => SignInOutcome::Credentials(Credentials::AppPassword {
                user: user.to_owned(),
                password,
            }),
            Ok(None) => SignInOutcome::NeedsSignIn {
                words: format!("No app password is kept for {account}: sign in again"),
            },
            Err(e @ (KeyringError::Absent | KeyringError::Locked)) => SignInOutcome::Unavailable {
                words: e.to_string(),
            },
            Err(e @ KeyringError::Failed(_)) => SignInOutcome::TryLater {
                words: e.to_string(),
            },
        }
    }
}

/// GNOME's accounts: Sprint 3 asks GOA for a token (spike 12).
#[derive(Debug, Clone, Default)]
pub struct GoaSignIn;

impl SignIn for GoaSignIn {
    async fn credentials(&self, _account: &AccountId, _user: &str) -> SignInOutcome {
        SignInOutcome::Unavailable {
            words: "Signing in through GNOME's accounts is not built yet (Sprint 3)".to_owned(),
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
    async fn credentials(&self, account: &AccountId, _user: &str) -> SignInOutcome {
        let outcomes = self.outcomes.lock().unwrap_or_else(|e| e.into_inner());
        outcomes
            .get(account)
            .cloned()
            .unwrap_or_else(|| SignInOutcome::NeedsSignIn {
                words: format!("{account} has no scripted credentials"),
            })
    }
}
