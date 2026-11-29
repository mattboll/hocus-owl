//! A fake Settings portal (window-reading.md, section 3; opening.md,
//! section 6.2): the desktop's `org.freedesktop.appearance`
//! `color-scheme` and `reduced-motion`, and GNOME's
//! `org.gnome.desktop.interface` `enable-animations`, on a bench's private
//! bus only, which the test sets and changes; each change is signalled as
//! the portal does (`SettingChanged`). A setting not set is one the portal
//! does not have.
//!
//! It runs on a thread and a runtime of its own, as the fake GOA does.

use std::marker::PhantomData;
use std::sync::Arc;
use std::sync::atomic::{AtomicI32, AtomicU32, Ordering};
use std::thread::JoinHandle;

use tokio::sync::mpsc;
use zbus::object_server::SignalEmitter;
use zbus::{OwnedVariant, Variant, interface};

use crate::{PrivateBus, connect};

/// The portal's name on the bus, and its object.
pub const PORTAL_NAME: &str = "org.freedesktop.portal.Desktop";
pub const PORTAL_PATH: &str = "/org/freedesktop/portal/desktop";

const NAMESPACE: &str = "org.freedesktop.appearance";
const KEY: &str = "color-scheme";
const REDUCED: &str = "reduced-motion";
const GNOME: &str = "org.gnome.desktop.interface";
const ANIMATIONS: &str = "enable-animations";

/// A setting the portal may not have: -1.
const ABSENT: i32 = -1;

/// What the portal says, shared with its thread.
#[derive(Debug)]
struct Said {
    scheme: AtomicU32,
    /// `reduced-motion`: 0, 1, or [`ABSENT`].
    reduced: AtomicI32,
    /// `enable-animations`: 0, 1, or [`ABSENT`].
    animations: AtomicI32,
}

/// Which setting changed.
#[derive(Debug, Clone, Copy)]
enum Changed {
    Scheme,
    Reduced,
    Animations,
}

fn tri(value: Option<bool>) -> i32 {
    value.map_or(ABSENT, i32::from)
}

/// The desktop's colour scheme, as the portal says it.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum ColorScheme {
    NoPreference = 0,
    Dark = 1,
    Light = 2,
}

/// The fake portal, serving on a private bus until dropped.
#[derive(Debug)]
pub struct FakePortal<'b> {
    said: Arc<Said>,
    /// Closed when dropped, which ends the service.
    changes: Option<mpsc::UnboundedSender<Changed>>,
    thread: Option<JoinHandle<()>>,
    _bus: PhantomData<&'b ()>,
}

impl<'b> FakePortal<'b> {
    /// Serves `scheme` on `bus`, a bench's private bus: [`connect`] refuses
    /// any other. Returns once it owns the portal's name.
    pub fn start(bus: &'b PrivateBus<'_>, scheme: ColorScheme) -> Self {
        let shared = Arc::new(Said {
            scheme: AtomicU32::new(scheme as u32),
            reduced: AtomicI32::new(ABSENT),
            animations: AtomicI32::new(ABSENT),
        });
        let (changes, receiver) = mpsc::unbounded_channel();
        let (ready, started) = std::sync::mpsc::channel();
        let address = bus.address().to_owned();
        let thread = {
            let shared = Arc::clone(&shared);
            std::thread::Builder::new()
                .name("fake-portal".into())
                .spawn(move || {
                    let runtime = tokio::runtime::Builder::new_current_thread()
                        .enable_all()
                        .build()
                        .expect("a runtime for the fake portal");
                    runtime.block_on(serve(&address, shared, receiver, ready));
                })
                .expect("cannot start the fake portal's thread")
        };
        match started.recv() {
            Ok(Ok(())) => {}
            Ok(Err(why)) => panic!("the fake portal did not start: {why}"),
            Err(_) => panic!("the fake portal ended before serving"),
        }
        FakePortal {
            said: shared,
            changes: Some(changes),
            thread: Some(thread),
            _bus: PhantomData,
        }
    }

    /// The user picks another scheme in the desktop's settings.
    pub fn set(&self, scheme: ColorScheme) {
        self.said.scheme.store(scheme as u32, Ordering::SeqCst);
        self.changed(Changed::Scheme);
    }

    /// The desktop's reduced motion, `reduced-motion`: on, off, or a
    /// portal without the key (before xdg-desktop-portal 1.21). Set before
    /// the window reads it, or changed while it follows.
    pub fn set_reduced_motion(&self, reduced: Option<bool>) {
        self.said.reduced.store(tri(reduced), Ordering::SeqCst);
        if reduced.is_some() {
            self.changed(Changed::Reduced);
        }
    }

    /// GNOME's `enable-animations`, which the portal serves under its own
    /// namespace; none, a desktop without it.
    pub fn set_animations(&self, on: Option<bool>) {
        self.said.animations.store(tri(on), Ordering::SeqCst);
        if on.is_some() {
            self.changed(Changed::Animations);
        }
    }

    fn changed(&self, which: Changed) {
        if let Some(changes) = &self.changes {
            let _ = changes.send(which);
        }
    }
}

impl Drop for FakePortal<'_> {
    fn drop(&mut self) {
        self.changes = None;
        if let Some(thread) = self.thread.take() {
            let _ = thread.join();
        }
    }
}

async fn serve(
    address: &str,
    said: Arc<Said>,
    mut changes: mpsc::UnboundedReceiver<Changed>,
    ready: std::sync::mpsc::Sender<Result<(), String>>,
) {
    let connection = match connect(address).await {
        Ok(connection) => connection,
        Err(refused) => {
            let _ = ready.send(Err(refused.to_string()));
            return;
        }
    };
    let served = async {
        connection
            .object_server()
            .at(
                PORTAL_PATH,
                Settings {
                    said: Arc::clone(&said),
                },
            )
            .await?;
        connection.request_name(PORTAL_NAME).await
    }
    .await;
    if let Err(e) = served {
        let _ = ready.send(Err(e.to_string()));
        return;
    }
    let _ = ready.send(Ok(()));
    while let Some(which) = changes.recv().await {
        let Ok(emitter) = SignalEmitter::new(&connection, PORTAL_PATH) else {
            continue;
        };
        let (namespace, key, value) = match which {
            Changed::Scheme => (
                NAMESPACE,
                KEY,
                Variant::U32(said.scheme.load(Ordering::SeqCst)),
            ),
            Changed::Reduced => (
                NAMESPACE,
                REDUCED,
                Variant::U32(said.reduced.load(Ordering::SeqCst).max(0) as u32),
            ),
            Changed::Animations => (
                GNOME,
                ANIMATIONS,
                Variant::Bool(said.animations.load(Ordering::SeqCst) == 1),
            ),
        };
        let _ = Settings::setting_changed(&emitter, namespace, key, value).await;
    }
}

#[derive(Debug)]
struct Settings {
    said: Arc<Said>,
}

#[interface(name = "org.freedesktop.portal.Settings")]
impl Settings {
    fn read_one(&self, namespace: &str, key: &str) -> zbus::fdo::Result<OwnedVariant> {
        let absent = || zbus::fdo::Error::Failed(format!("no setting {namespace} {key}"));
        match (namespace, key) {
            (NAMESPACE, KEY) => Ok(OwnedVariant::from(self.said.scheme.load(Ordering::SeqCst))),
            (NAMESPACE, REDUCED) => match self.said.reduced.load(Ordering::SeqCst) {
                ABSENT => Err(absent()),
                n => Ok(OwnedVariant::from(n as u32)),
            },
            (GNOME, ANIMATIONS) => match self.said.animations.load(Ordering::SeqCst) {
                ABSENT => Err(absent()),
                n => Ok(OwnedVariant::from(n == 1)),
            },
            _ => Err(absent()),
        }
    }

    #[zbus(signal)]
    async fn setting_changed(
        emitter: &SignalEmitter<'_>,
        namespace: &str,
        key: &str,
        value: Variant<'_>,
    ) -> zbus::Result<()>;

    #[zbus(property)]
    fn version(&self) -> u32 {
        2
    }
}
