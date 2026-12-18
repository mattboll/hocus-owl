//! What the desktop asks of the window's look (window-reading.md section
//! 3, opening.md section 6.2), through the Settings portal, read once and
//! followed live: light or dark, `org.freedesktop.appearance`'s
//! `color-scheme`; whether things move, its `reduced-motion`, else GNOME's
//! `enable-animations`; the double-click time, GNOME's mouse's
//! `double-click` (the reader's double and triple clicks). A desktop that
//! says neither light nor dark, whether its portal has no preference,
//! does not say or is not there, is light ([`UNSAID`]); without a portal,
//! motion on and the reader's default double-click time.

use std::time::Duration;

use iced::futures::channel::mpsc::Sender;
use iced::futures::{SinkExt, StreamExt};
#[cfg(target_os = "linux")]
use zbus::{OwnedVariant, Variant};

use crate::theme::Scheme;

const APPEARANCE: &str = "org.freedesktop.appearance";
const SCHEME: &str = "color-scheme";
/// xdg-desktop-portal 1.21's: 1 asks for reduced motion.
const REDUCED: &str = "reduced-motion";
/// GNOME's own switch, where the portal has no `reduced-motion`.
const GNOME: &str = "org.gnome.desktop.interface";
const ANIMATIONS: &str = "enable-animations";
const MOUSE: &str = "org.gnome.desktop.peripherals.mouse";
/// Milliseconds.
const DOUBLE_CLICK: &str = "double-click";

/// The scheme of a desktop that says neither light nor dark: one
/// fallback, whatever the reason (#247).
pub const UNSAID: Scheme = Scheme::Light;

/// A setting the desktop gave, or changed.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Setting {
    Scheme(Scheme),
    /// Reduced motion: nothing moves.
    Reduced(bool),
    /// The time within which presses count as a double or triple click.
    DoubleClick(Duration),
}

#[cfg(target_os = "linux")]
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
/// 0, no preference, says neither.
#[cfg(target_os = "linux")]
fn scheme_of(value: &Variant<'_>) -> Option<Scheme> {
    match value {
        Variant::Variant(inner) => scheme_of(inner),
        Variant::U32(1) => Some(Scheme::Dark),
        Variant::U32(2) => Some(Scheme::Light),
        Variant::U32(_) => Some(UNSAID),
        _ => None,
    }
}

/// Whether a `reduced-motion` value asks for reduced motion (1), or no
/// preference (0).
#[cfg(target_os = "linux")]
fn reduced_of(value: &Variant<'_>) -> Option<bool> {
    match value {
        Variant::Variant(inner) => reduced_of(inner),
        Variant::U32(n) => Some(*n == 1),
        _ => None,
    }
}

/// Whether GNOME's `enable-animations` is on.
#[cfg(target_os = "linux")]
fn animations_of(value: &Variant<'_>) -> Option<bool> {
    match value {
        Variant::Variant(inner) => animations_of(inner),
        Variant::Bool(on) => Some(*on),
        _ => None,
    }
}

/// GNOME's `double-click`, in milliseconds.
#[cfg(target_os = "linux")]
fn double_click_of(value: &Variant<'_>) -> Option<Duration> {
    match value {
        Variant::Variant(inner) => double_click_of(inner),
        Variant::I32(ms) if *ms > 0 => Some(Duration::from_millis(u64::from(ms.unsigned_abs()))),
        _ => None,
    }
}

/// A setting as the portal reads it, by either version of its interface;
/// none when it does not have it.
#[cfg(target_os = "linux")]
async fn read<T>(
    settings: &SettingsProxy<'_>,
    namespace: &str,
    key: &str,
    of: impl Fn(&Variant<'_>) -> Option<T>,
) -> Option<T> {
    match settings.read_one(namespace, key).await {
        Ok(value) => of(&value),
        Err(_) => settings
            .read(namespace, key)
            .await
            .ok()
            .and_then(|value| of(&value)),
    }
}

/// What the desktop says of motion: its `reduced-motion` once it has
/// one, GNOME's switch otherwise; motion on with neither.
#[derive(Debug, Clone, Copy, Default)]
#[cfg(target_os = "linux")]
struct Motion {
    reduced: Option<bool>,
    animations: Option<bool>,
}

#[cfg(target_os = "linux")]
impl Motion {
    fn reduced(self) -> bool {
        self.reduced
            .unwrap_or_else(|| self.animations.is_some_and(|on| !on))
    }
}

/// Sends the scheme and the motion the portal on `connection` says, then
/// each change, until the connection or `out` closes. With no portal,
/// [`UNSAID`] and motion on, once.
#[cfg(target_os = "linux")]
pub async fn follow(connection: zbus::Connection, mut out: Sender<Setting>) {
    let settings = match SettingsProxy::builder(&connection)
        .cache_properties(zbus::proxy::CacheProperties::No)
        .build()
        .await
    {
        Ok(settings) => settings,
        Err(e) => {
            tracing::info!(error = %e, "no Settings portal: light, and motion on");
            without(out).await;
            return;
        }
    };
    // Followed before the first reading: no change falls between the two.
    let changes = settings.receive_setting_changed().await;
    let scheme = read(&settings, APPEARANCE, SCHEME, scheme_of)
        .await
        .unwrap_or_else(|| {
            tracing::info!("the Settings portal does not say the colour scheme: light");
            UNSAID
        });
    let mut motion = Motion {
        reduced: read(&settings, APPEARANCE, REDUCED, reduced_of).await,
        animations: None,
    };
    if motion.reduced.is_none() {
        motion.animations = read(&settings, GNOME, ANIMATIONS, animations_of).await;
    }
    for setting in [Setting::Scheme(scheme), Setting::Reduced(motion.reduced())] {
        if out.send(setting).await.is_err() {
            return;
        }
    }
    // Said only when the portal has it: the reader keeps its default.
    if let Some(time) = read(&settings, MOUSE, DOUBLE_CLICK, double_click_of).await
        && out.send(Setting::DoubleClick(time)).await.is_err()
    {
        return;
    }
    let mut changes = match changes {
        Ok(changes) => changes,
        Err(e) => {
            tracing::warn!(error = %e, "the desktop's settings are not followed");
            return;
        }
    };
    while let Some(change) = changes.next().await {
        let Ok(args) = change.args() else { continue };
        let (namespace, key, value) = (*args.namespace(), *args.key(), args.value());
        let setting = match (namespace, key) {
            (APPEARANCE, SCHEME) => scheme_of(value).map(Setting::Scheme),
            (APPEARANCE, REDUCED) => {
                motion.reduced = reduced_of(value);
                Some(Setting::Reduced(motion.reduced()))
            }
            (GNOME, ANIMATIONS) => {
                motion.animations = animations_of(value);
                Some(Setting::Reduced(motion.reduced()))
            }
            (MOUSE, DOUBLE_CLICK) => double_click_of(value).map(Setting::DoubleClick),
            _ => None,
        };
        if let Some(setting) = setting
            && out.send(setting).await.is_err()
        {
            return;
        }
    }
}

/// Without a portal: [`UNSAID`], motion on.
async fn without(mut out: Sender<Setting>) {
    let _ = out.send(Setting::Scheme(UNSAID)).await;
    let _ = out.send(Setting::Reduced(false)).await;
}

/// No Settings portal off Linux yet (the system's appearance on macOS,
/// docs/spikes/14-macos.md).
#[cfg(not(target_os = "linux"))]
pub async fn run(_address: Option<String>, out: Sender<Setting>) {
    without(out).await;
}

/// [`follow`] on the session's bus at `address`; [`UNSAID`] and motion on
/// without one.
#[cfg(target_os = "linux")]
pub async fn run(address: Option<String>, out: Sender<Setting>) {
    let Some(address) = address else {
        without(out).await;
        return;
    };
    match zbus::connection::Builder::address(address.as_str())
        .build()
        .await
    {
        Ok(connection) => follow(connection, out).await,
        Err(e) => {
            tracing::info!(error = %e, "no session bus: light, and motion on");
            without(out).await;
        }
    }
}
