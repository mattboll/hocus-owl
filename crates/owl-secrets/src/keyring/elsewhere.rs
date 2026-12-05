//! No keyring yet off Linux: every app password is told absent, as on a
//! Linux session without a Secret Service. Nothing is ever kept in a file.

use owl_types::AccountId;

use super::KeyringError;
use crate::Secret;

/// The keyring, absent.
#[derive(Debug, Clone)]
pub struct Keyring;

impl Keyring {
    pub fn session() -> Keyring {
        Keyring
    }

    pub async fn store_app_password(
        &self,
        _account: &AccountId,
        _password: &Secret,
    ) -> Result<(), KeyringError> {
        Err(KeyringError::Absent)
    }

    pub async fn app_password(&self, _account: &AccountId) -> Result<Option<Secret>, KeyringError> {
        Err(KeyringError::Absent)
    }

    pub async fn remove_app_password(&self, _account: &AccountId) -> Result<bool, KeyringError> {
        Err(KeyringError::Absent)
    }
}
