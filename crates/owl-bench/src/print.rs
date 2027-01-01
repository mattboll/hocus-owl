//! A fake Print portal (gmail-misses.md section 4.3), on a bench's private
//! bus only: no dialog is shown and nothing reaches a printer. Its
//! `PreparePrint` answers at once, as a user who chose to print on A4 (a
//! page setup and a token) or who cancelled; its `Print` reads the file
//! handed over and keeps it with the token it came with.
//!
//! It owns the portal's name, so a test has either it or [`FakePortal`]
//! (the Settings portal), not both. It runs on a thread and a runtime of
//! its own, as the fake GOA does.
//!
//! [`FakePortal`]: crate::FakePortal

use std::collections::HashMap;
use std::io::Read;
use std::marker::PhantomData;
use std::sync::atomic::{AtomicBool, AtomicU32, Ordering};
use std::sync::{Arc, Mutex};
use std::thread::JoinHandle;

use tokio::sync::oneshot;
use zbus::message::Header;
use zbus::{Connection, OwnedObjectPath, OwnedVariant, Variant, interface};

use crate::portal::{PORTAL_NAME, PORTAL_PATH};
use crate::{PrivateBus, connect};

/// The token the dialog gives when the user chose to print.
pub const PRINT_TOKEN: u32 = 4242;

/// What the fake dialog answers `PreparePrint`.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Dialog {
    /// The user chose to print, on A4 portrait.
    Print,
    /// The user closed the dialog.
    Cancel,
}

/// One `Print`: the title, the token it came with, the file's bytes.
#[derive(Debug, Clone)]
pub struct Printed {
    pub title: String,
    pub token: Option<u32>,
    pub bytes: Vec<u8>,
}

#[derive(Debug, Default)]
struct Seen {
    /// The titles `PreparePrint` was asked with.
    prepared: Mutex<Vec<String>>,
    printed: Mutex<Vec<Printed>>,
}

/// The fake Print portal, serving on a private bus until dropped.
#[derive(Debug)]
pub struct FakePrint<'b> {
    cancel: Arc<AtomicBool>,
    seen: Arc<Seen>,
    /// Dropped to end the service.
    stop: Option<oneshot::Sender<()>>,
    thread: Option<JoinHandle<()>>,
    _bus: PhantomData<&'b ()>,
}

impl<'b> FakePrint<'b> {
    /// Serves on `bus`, a bench's private bus: [`connect`] refuses any
    /// other. Returns once it owns the portal's name.
    pub fn start(bus: &'b PrivateBus<'_>, dialog: Dialog) -> Self {
        let cancel = Arc::new(AtomicBool::new(dialog == Dialog::Cancel));
        let seen = Arc::new(Seen::default());
        let (stop, stopped) = oneshot::channel();
        let (ready, started) = std::sync::mpsc::channel();
        let address = bus.address().to_owned();
        let portal = Print {
            cancel: Arc::clone(&cancel),
            seen: Arc::clone(&seen),
            requests: AtomicU32::new(0),
        };
        let thread = std::thread::Builder::new()
            .name("fake-print".into())
            .spawn(move || {
                let runtime = tokio::runtime::Builder::new_current_thread()
                    .enable_all()
                    .build()
                    .expect("a runtime for the fake Print portal");
                runtime.block_on(serve(&address, portal, stopped, ready));
            })
            .expect("cannot start the fake Print portal's thread");
        match started.recv() {
            Ok(Ok(())) => {}
            Ok(Err(why)) => panic!("the fake Print portal did not start: {why}"),
            Err(_) => panic!("the fake Print portal ended before serving"),
        }
        FakePrint {
            cancel,
            seen,
            stop: Some(stop),
            thread: Some(thread),
            _bus: PhantomData,
        }
    }

    /// What the dialog answers from now on.
    pub fn answer(&self, dialog: Dialog) {
        self.cancel
            .store(dialog == Dialog::Cancel, Ordering::SeqCst);
    }

    /// The titles the dialog was shown with, in order.
    pub fn prepared(&self) -> Vec<String> {
        self.seen.prepared.lock().unwrap().clone()
    }

    /// The files handed over, in order.
    pub fn printed(&self) -> Vec<Printed> {
        self.seen.printed.lock().unwrap().clone()
    }
}

impl Drop for FakePrint<'_> {
    fn drop(&mut self) {
        self.stop = None;
        if let Some(thread) = self.thread.take() {
            let _ = thread.join();
        }
    }
}

async fn serve(
    address: &str,
    portal: Print,
    stopped: oneshot::Receiver<()>,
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
        connection.object_server().at(PORTAL_PATH, portal).await?;
        connection.request_name(PORTAL_NAME).await
    }
    .await;
    if let Err(e) = served {
        let _ = ready.send(Err(e.to_string()));
        return;
    }
    let _ = ready.send(Ok(()));
    // Ends when the handle is dropped.
    let _ = stopped.await;
}

#[derive(Debug)]
struct Print {
    cancel: Arc<AtomicBool>,
    seen: Arc<Seen>,
    /// For a request path when the caller gave no `handle_token`.
    requests: AtomicU32,
}

const A4: [(&str, f64); 6] = [
    ("Width", 210.0),
    ("Height", 297.0),
    ("MarginTop", 6.35),
    ("MarginBottom", 14.22),
    ("MarginLeft", 6.35),
    ("MarginRight", 6.35),
];

impl Print {
    /// The Request's path, as the portal documents it from the caller's
    /// name and its `handle_token`.
    fn request(&self, header: &Header<'_>, options: &HashMap<String, OwnedVariant>) -> String {
        let sender = header
            .sender()
            .map(|s| s.trim_start_matches(':').replace('.', "_"))
            .unwrap_or_default();
        let token = options
            .get("handle_token")
            .and_then(|v| <&str>::try_from(v).ok().map(str::to_owned))
            .unwrap_or_else(|| format!("t{}", self.requests.fetch_add(1, Ordering::SeqCst)));
        format!("{PORTAL_PATH}/request/{sender}/{token}")
    }
}

/// The Request's `Response`, sent after the method answers, as the portal
/// does once the user has chosen. The caller follows the path before
/// asking, so it is not missed.
fn respond(
    connection: &Connection,
    path: String,
    response: u32,
    results: HashMap<String, OwnedVariant>,
) {
    let connection = connection.clone();
    tokio::spawn(async move {
        let results: HashMap<&str, &OwnedVariant> =
            results.iter().map(|(k, v)| (k.as_str(), v)).collect();
        let _ = connection
            .emit_signal(
                None::<&str>,
                path.as_str(),
                "org.freedesktop.portal.Request",
                "Response",
                &(response, results),
            )
            .await;
    });
}

fn path(path: &str) -> zbus::fdo::Result<OwnedObjectPath> {
    OwnedObjectPath::try_from(path.to_owned()).map_err(|e| zbus::fdo::Error::Failed(e.to_string()))
}

#[interface(name = "org.freedesktop.portal.Print")]
impl Print {
    #[allow(clippy::too_many_arguments)]
    async fn prepare_print(
        &self,
        #[zbus(connection)] connection: &Connection,
        #[zbus(header)] header: Header<'_>,
        _parent_window: &str,
        title: &str,
        _settings: HashMap<String, OwnedVariant>,
        _page_setup: HashMap<String, OwnedVariant>,
        options: HashMap<String, OwnedVariant>,
    ) -> zbus::fdo::Result<OwnedObjectPath> {
        self.seen.prepared.lock().unwrap().push(title.to_owned());
        let request = self.request(&header, &options);
        let answer = path(&request)?;
        if self.cancel.load(Ordering::SeqCst) {
            respond(connection, request, 1, HashMap::new());
            return Ok(answer);
        }
        let mut setup: HashMap<String, OwnedVariant> = A4
            .iter()
            .map(|(k, mm)| ((*k).to_owned(), OwnedVariant::from(*mm)))
            .collect();
        setup.insert("PPDName".into(), owned(Variant::from("iso_a4")));
        setup.insert("Orientation".into(), owned(Variant::from("portrait")));
        let mut results = HashMap::new();
        results.insert(
            "settings".to_owned(),
            owned(Variant::from(HashMap::<&str, Variant<'_>>::new())),
        );
        results.insert("page-setup".to_owned(), owned(Variant::from(setup)));
        results.insert("token".to_owned(), OwnedVariant::from(PRINT_TOKEN));
        respond(connection, request, 0, results);
        Ok(answer)
    }

    async fn print(
        &self,
        #[zbus(connection)] connection: &Connection,
        #[zbus(header)] header: Header<'_>,
        _parent_window: &str,
        title: &str,
        fd: zbus::OwnedFd,
        options: HashMap<String, OwnedVariant>,
    ) -> zbus::fdo::Result<OwnedObjectPath> {
        let token = options.get("token").and_then(|v| u32::try_from(v).ok());
        let mut file = std::fs::File::from(std::os::fd::OwnedFd::from(fd));
        let mut bytes = Vec::new();
        file.read_to_end(&mut bytes)
            .map_err(|e| zbus::fdo::Error::Failed(e.to_string()))?;
        self.seen.printed.lock().unwrap().push(Printed {
            title: title.to_owned(),
            token,
            bytes,
        });
        let request = self.request(&header, &options);
        let answer = path(&request)?;
        respond(connection, request, 0, HashMap::new());
        Ok(answer)
    }

    #[zbus(property)]
    fn version(&self) -> u32 {
        2
    }
}

fn owned(value: Variant<'_>) -> OwnedVariant {
    value
        .try_to_owned()
        .expect("a value without a file handle is owned")
}
