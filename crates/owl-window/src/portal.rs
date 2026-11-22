//! Light or dark, the desktop's (window-reading.md, section 3): the
//! Settings portal's `org.freedesktop.appearance` `color-scheme`, read
//! once and followed live. Dark without a portal.

use iced::futures::channel::mpsc::Sender;
use iced::futures::{SinkExt, StreamExt};
use zbus::{OwnedVariant, Variant};

use crate::theme::Scheme;

const NAMESPACE: &str = "org.freedesktop.appearance";
const KEY: &str = "color-scheme";

#[zbus::proxy(
    interface = "org.freedesktop.portal.Settings",
    default_service = "org.freedesktop.portal.Desktop",
    default_path = "/org/freedesktop/portal/desktop"
)]
trait Settings {
    /// Version 2 of the interface.
    fn read_one(&self, namespace: &str, key: &str) -> zbus::Result<OwnedVariant>;

    /// Version 1's: the value in a variant of its own.
    fn read(&self, namespace: &str, key: &str) -> zbus::Result<OwnedVariant>;

    #[zbus(signal)]
    fn setting_changed(&self, namespace: &str, key: &str, value: Variant<'_>) -> zbus::Result<()>;
}

/// The scheme a `color-scheme` value asks for: 1 prefers dark, 2 light;
/// 0, no preference, is the desktop's default look, light (GNOME's).
fn scheme_of(value: &Variant<'_>) -> Option<Scheme> {
    match value {
        Variant::Variant(inner) => scheme_of(inner),
        Variant::U32(1) => Some(Scheme::Dark),
        Variant::U32(_) => Some(Scheme::Light),
        _ => None,
    }
}

/// Sends the scheme the portal on `connection` says, then each change,
/// until the connection or `out` closes. With no portal, dark, once.
pub async fn follow(connection: zbus::Connection, mut out: Sender<Scheme>) {
    let settings = match SettingsProxy::builder(&connection)
        .cache_properties(zbus::proxy::CacheProperties::No)
        .build()
        .await
    {
        Ok(settings) => settings,
        Err(e) => {
            tracing::info!(error = %e, "no Settings portal: dark");
            let _ = out.send(Scheme::Dark).await;
            return;
        }
    };
    // Followed before the first reading: no change falls between the two.
    let changes = settings.receive_setting_changed().await;
    let first = match settings.read_one(NAMESPACE, KEY).await {
        Ok(value) => scheme_of(&value),
        Err(_) => settings
            .read(NAMESPACE, KEY)
            .await
            .ok()
            .and_then(|value| scheme_of(&value)),
    };
    let first = first.unwrap_or_else(|| {
        tracing::info!("the Settings portal does not say the colour scheme: dark");
        Scheme::Dark
    });
    if out.send(first).await.is_err() {
        return;
    }
    let mut changes = match changes {
        Ok(changes) => changes,
        Err(e) => {
            tracing::warn!(error = %e, "the colour scheme is not followed");
            return;
        }
    };
    while let Some(change) = changes.next().await {
        let Ok(args) = change.args() else { continue };
        if args.namespace() != &NAMESPACE || args.key() != &KEY {
            continue;
        }
        if let Some(scheme) = scheme_of(args.value())
            && out.send(scheme).await.is_err()
        {
            return;
        }
    }
}

/// [`follow`] on the session's bus at `address`; dark without one.
pub async fn run(address: Option<String>, mut out: Sender<Scheme>) {
    let Some(address) = address else {
        let _ = out.send(Scheme::Dark).await;
        return;
    };
    match zbus::connection::Builder::address(address.as_str())
        .build()
        .await
    {
        Ok(connection) => follow(connection, out).await,
        Err(e) => {
            tracing::info!(error = %e, "no session bus: dark");
            let _ = out.send(Scheme::Dark).await;
        }
    }
}
