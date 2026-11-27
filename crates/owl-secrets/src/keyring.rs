use std::fmt;

use oo7::dbus::{Collection, Service, ServiceError};
use oo7::zbus;
use owl_types::AccountId;

use crate::Secret;

/// The Secret Service: the session's, or a test's private one.
#[derive(Debug, Clone)]
pub struct Keyring {
    bus: Bus,
}

#[derive(Debug, Clone)]
enum Bus {
    Session,
    Private(zbus::Connection),
}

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

impl From<oo7::dbus::Error> for KeyringError {
    fn from(e: oo7::dbus::Error) -> Self {
        use oo7::dbus::Error;
        match e {
            Error::Service(ServiceError::IsLocked(_)) => KeyringError::Locked,
            Error::ZBus(z) | Error::Service(ServiceError::ZBus(z)) if is_absent(&z) => {
                KeyringError::Absent
            }
            other => KeyringError::Failed(other.to_string()),
        }
    }
}

/// Whether the error says nobody serves the Secret Service, or that there
/// is no bus at all.
pub(crate) fn is_absent(e: &zbus::Error) -> bool {
    const NOBODY: [&str; 2] = [
        "org.freedesktop.DBus.Error.ServiceUnknown",
        "org.freedesktop.DBus.Error.NameHasNoOwner",
    ];
    match e {
        zbus::Error::FDO(fdo) => {
            matches!(
                **fdo,
                zbus::fdo::Error::ServiceUnknown(_) | zbus::fdo::Error::NameHasNoOwner(_)
            )
        }
        zbus::Error::MethodError(name, _, _) => NOBODY.contains(&name.as_str()),
        zbus::Error::Address(_) | zbus::Error::InputOutput(_) => true,
        _ => false,
    }
}

/// One item per account (principle 9); creating it again with the same
/// attributes replaces it (spike 12).
fn attributes(account: &AccountId) -> [(&'static str, &str); 3] {
    [
        ("application", "hocus-owl"),
        ("account", account.as_str()),
        ("kind", "app-password"),
    ]
}

impl Keyring {
    /// The user's Secret Service, on the session bus.
    pub fn session() -> Keyring {
        Keyring { bus: Bus::Session }
    }

    /// The Secret Service on `connection`: a test's private bus.
    pub fn on(connection: zbus::Connection) -> Keyring {
        Keyring {
            bus: Bus::Private(connection),
        }
    }

    /// The default collection, as it is: creating or unlocking one would
    /// prompt, and the background process has no window to prompt from.
    async fn collection(&self) -> Result<Collection, KeyringError> {
        // A new session each time: the keyring may have come up, or been
        // restarted, since the last call.
        let service = match &self.bus {
            Bus::Session => Service::new().await?,
            Bus::Private(connection) => Service::new_with_connection(connection).await?,
        };
        let collection = service
            .with_alias(Service::DEFAULT_COLLECTION)
            .await?
            .ok_or_else(|| KeyringError::Failed("it has no default keyring".to_owned()))?;
        if collection.is_locked().await? {
            return Err(KeyringError::Locked);
        }
        Ok(collection)
    }

    /// Keeps `password` as `account`'s app password, in place of any other.
    pub async fn store_app_password(
        &self,
        account: &AccountId,
        password: &Secret,
    ) -> Result<(), KeyringError> {
        let label = format!("Hocus Owl: {account} (app password)");
        let secret = oo7::Secret::text(password.expose());
        let result = async {
            self.collection()
                .await?
                .create_item(&label, &attributes(account), secret, true, None)
                .await?;
            Ok(())
        }
        .await;
        log(account, "app password stored", &result);
        result
    }

    /// `account`'s app password, `None` when none is kept.
    pub async fn app_password(&self, account: &AccountId) -> Result<Option<Secret>, KeyringError> {
        let result = async {
            let items = self
                .collection()
                .await?
                .search_items(&attributes(account))
                .await?;
            let Some(item) = items.first() else {
                return Ok(None);
            };
            let secret = item.secret().await?;
            let text = secret.as_str().ok_or_else(|| {
                KeyringError::Failed("an app password that is not text".to_owned())
            })?;
            Ok(Some(Secret::new(text)))
        }
        .await;
        match &result {
            Ok(None) => tracing::debug!(%account, "no app password kept"),
            other => log(account, "app password read", other),
        }
        result
    }

    /// Forgets `account`'s app password; whether there was one.
    pub async fn remove_app_password(&self, account: &AccountId) -> Result<bool, KeyringError> {
        let result = async {
            let items = self
                .collection()
                .await?
                .search_items(&attributes(account))
                .await?;
            for item in &items {
                item.delete(None).await?;
            }
            Ok(!items.is_empty())
        }
        .await;
        log(account, "app password removed", &result);
        result
    }
}

/// Ids and outcomes only: never the secret.
fn log<T>(account: &AccountId, done: &str, result: &Result<T, KeyringError>) {
    match result {
        Ok(_) => tracing::debug!(%account, "{done}"),
        Err(error) => tracing::warn!(%account, %error, "keyring"),
    }
}
