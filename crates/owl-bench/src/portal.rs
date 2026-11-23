//! A fake Settings portal (window-reading.md, section 3): the desktop's
//! `org.freedesktop.appearance` `color-scheme`, on a bench's private bus
//! only, which the test sets and changes; each change is signalled as the
//! portal does (`SettingChanged`).
//!
//! It runs on a thread and a runtime of its own, as the fake GOA does.

use std::marker::PhantomData;
use std::sync::Arc;
use std::sync::atomic::{AtomicU32, Ordering};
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
    scheme: Arc<AtomicU32>,
    /// Closed when dropped, which ends the service.
    changes: Option<mpsc::UnboundedSender<()>>,
    thread: Option<JoinHandle<()>>,
    _bus: PhantomData<&'b ()>,
}

impl<'b> FakePortal<'b> {
    /// Serves `scheme` on `bus`, a bench's private bus: [`connect`] refuses
    /// any other. Returns once it owns the portal's name.
    pub fn start(bus: &'b PrivateBus<'_>, scheme: ColorScheme) -> Self {
        let shared = Arc::new(AtomicU32::new(scheme as u32));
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
            scheme: shared,
            changes: Some(changes),
            thread: Some(thread),
            _bus: PhantomData,
        }
    }

    /// The user picks another scheme in the desktop's settings.
    pub fn set(&self, scheme: ColorScheme) {
        self.scheme.store(scheme as u32, Ordering::SeqCst);
        if let Some(changes) = &self.changes {
            let _ = changes.send(());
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
    scheme: Arc<AtomicU32>,
    mut changes: mpsc::UnboundedReceiver<()>,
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
                    scheme: Arc::clone(&scheme),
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
    while changes.recv().await.is_some() {
        let Ok(emitter) = SignalEmitter::new(&connection, PORTAL_PATH) else {
            continue;
        };
        let value = Variant::U32(scheme.load(Ordering::SeqCst));
        let _ = Settings::setting_changed(&emitter, NAMESPACE, KEY, value).await;
    }
}

#[derive(Debug)]
struct Settings {
    scheme: Arc<AtomicU32>,
}

#[interface(name = "org.freedesktop.portal.Settings")]
impl Settings {
    fn read_one(&self, namespace: &str, key: &str) -> zbus::fdo::Result<OwnedVariant> {
        if namespace != NAMESPACE || key != KEY {
            return Err(zbus::fdo::Error::Failed(format!(
                "no setting {namespace} {key}"
            )));
        }
        Ok(OwnedVariant::from(self.scheme.load(Ordering::SeqCst)))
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
