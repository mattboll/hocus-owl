//! hocus-owl-daemon: the background process, the one writer of the stores,
//! the configuration and the keyring (foundations.md, section 4). It takes
//! the writer's lock, reads the configuration, opens each account's store
//! in a writer thread of its own, then serves the local socket until
//! SIGTERM; SIGHUP reads the configuration again.

mod adding;
mod apart;
mod attempts;
mod code;
mod daemon;
mod desktop;
mod diagnosis;
mod drafts;
mod extract;
mod finding;
mod gestures;
mod lock;
mod notify;
mod now;
mod reading;
mod removing;
mod rescan;
mod rights;
mod settings;
mod syncing;
mod tray;
mod windows;
mod writer;

use std::process::ExitCode;

use owl_config::{ConfigFile, Paths};
use owl_link::Server;
use tokio::signal::unix::{SignalKind, signal};

use crate::adding::Network;
use crate::daemon::{Daemon, Link};
use crate::lock::Lock;
use crate::syncing::Spawner;
use crate::windows::Windows;

fn main() -> ExitCode {
    tracing_subscriber::fmt()
        .with_writer(std::io::stderr)
        .with_max_level(tracing::Level::INFO)
        .init();
    match std::env::args().nth(1).as_deref() {
        None => {}
        Some("--version") => {
            println!("hocus-owl-daemon {}", owl_link::VERSION);
            return ExitCode::SUCCESS;
        }
        Some(_) => {
            eprintln!(
                "usage: hocus-owl-daemon\n\nThe background process of hocus-owl: it keeps the \
                 mail stores and writes them, alone. It takes no argument."
            );
            return ExitCode::from(2);
        }
    }
    let paths = match Paths::from_env() {
        Ok(paths) => paths,
        Err(e) => {
            tracing::error!("{e}");
            return ExitCode::FAILURE;
        }
    };
    // Before anything is touched, the socket included: a second process
    // leaves the first's alone.
    let _lock = match Lock::take(&paths.lock_file()) {
        Ok(lock) => lock,
        Err(e) => {
            tracing::error!("{e}");
            return ExitCode::FAILURE;
        }
    };
    let network = match network() {
        Ok(network) => network,
        Err(e) => {
            tracing::error!("{e}");
            return ExitCode::FAILURE;
        }
    };
    let (file, problem) = ConfigFile::open(&paths.config_file());
    if let Some(problem) = problem {
        tracing::error!(error = %problem, "the configuration does not read: no account");
    }
    let runtime = match tokio::runtime::Builder::new_current_thread()
        .enable_all()
        .build()
    {
        Ok(runtime) => runtime,
        Err(e) => {
            tracing::error!(error = %e, "starting the event loop");
            return ExitCode::FAILURE;
        }
    };
    // The accounts' syncs run on the loop's own thread (`syncing::Spawner`).
    let local = tokio::task::LocalSet::new();
    runtime.block_on(local.run_until(async move {
        let (spawner, spawning) = Spawner::new();
        tokio::task::spawn_local(spawning);
        run(paths, file, network, spawner).await
    }))
}

/// The session's bus, DNS, and the tests' IMAP and SMTP servers and DNS.
fn network() -> Result<Network, String> {
    let test_imap = match std::env::var("OWL_TEST_IMAP") {
        Ok(addr) => Some(
            addr.parse()
                .map_err(|e| format!("OWL_TEST_IMAP is not an address and port: {e}"))?,
        ),
        Err(_) => None,
    };
    // A test's DNS answers, never a real lookup in tests.
    let resolver = match std::env::var_os("OWL_TEST_DNS") {
        Some(path) => finding::Resolver::table(std::path::Path::new(&path))?,
        None => finding::Resolver::system(),
    };
    Ok(Network {
        session_bus: std::env::var("DBUS_SESSION_BUS_ADDRESS").ok(),
        test_imap,
        test_smtp: test_smtp()?,
        resolver,
    })
}

/// `OWL_TEST_SMTP=127.0.0.1:PORT`, trusted by the certificate (DER) in
/// `OWL_TEST_SMTP_CERT`: the tests' responder, on this machine only.
fn test_smtp() -> Result<Option<owl_smtp::Server>, String> {
    let Ok(addr) = std::env::var("OWL_TEST_SMTP") else {
        return Ok(None);
    };
    let addr: std::net::SocketAddr = addr
        .parse()
        .map_err(|e| format!("OWL_TEST_SMTP is not an address and port: {e}"))?;
    if !addr.ip().is_loopback() {
        return Err("OWL_TEST_SMTP is refused: not on this machine".to_owned());
    }
    let certificate =
        std::env::var_os("OWL_TEST_SMTP_CERT").ok_or("OWL_TEST_SMTP needs OWL_TEST_SMTP_CERT")?;
    let der = std::fs::read(&certificate)
        .map_err(|e| format!("OWL_TEST_SMTP_CERT cannot be read: {e}"))?;
    Ok(Some(
        owl_smtp::Server::tls(addr.ip().to_string(), addr.port()).trusting(der),
    ))
}

async fn run(paths: Paths, file: ConfigFile, network: Network, spawner: Spawner) -> ExitCode {
    // Taken first: a signal during the stores' opening waits for the loop.
    let signals = (
        signal(SignalKind::terminate()),
        signal(SignalKind::interrupt()),
        signal(SignalKind::hangup()),
    );
    let (Ok(mut term), Ok(mut interrupt), Ok(mut hangup)) = signals else {
        tracing::error!("cannot listen for signals");
        return ExitCode::FAILURE;
    };
    let windows = Windows::new(Windows::program());
    let daemon = Daemon::start(paths.clone(), file, network, spawner, windows).await;
    let socket = paths.socket();
    let server = match Server::bind(&socket, Link(daemon.clone())) {
        Ok(server) => server,
        Err(e) => {
            tracing::error!(socket = %socket.display(), error = %e, "binding the socket");
            daemon.stop().await;
            return ExitCode::FAILURE;
        }
    };
    tracing::info!(
        socket = %socket.display(),
        accounts = daemon.account_count(),
        pid = std::process::id(),
        "serving"
    );
    let serving = tokio::spawn(server.run());
    // The attachments' text, one worker at a time, beside everything else.
    let extracting = match extract::worker_program() {
        Some(program) => Some(tokio::spawn(extract::run(
            daemon.clone(),
            program,
            daemon.wake.subscribe(),
        ))),
        None => {
            tracing::error!(
                program = owl_extract::PROGRAM,
                "the attachments' worker is not beside this program: their text stays unread"
            );
            None
        }
    };
    // Messages stored before the set-apart rules, or checked under older
    // ones, checked again: newest first, beside everything else.
    let rescanning = tokio::spawn(rescan::run(daemon.clone()));
    // The icon in the desktop's tray, on the session's bus: with none, no
    // icon, and nothing else changes.
    let tray = daemon
        .network
        .session_bus
        .clone()
        .map(|bus| tokio::spawn(tray::run(daemon.clone(), bus)));
    // Notifications for important mail, on the same bus: with none, the
    // new mail is done with all the same, and nothing is queued.
    let notifying = tokio::spawn(notify::run(
        daemon.clone(),
        daemon.network.session_bus.clone(),
    ));
    let why = loop {
        tokio::select! {
            _ = term.recv() => break "SIGTERM",
            _ = interrupt.recv() => break "SIGINT",
            _ = hangup.recv() => daemon.reload().await,
        }
    };
    tracing::info!("{why}: stopping");
    // No new client; a request already read is done before the writer
    // stops, or answered `stopping`.
    serving.abort();
    // A worker running is killed with its task.
    if let Some(extracting) = extracting {
        extracting.abort();
        let _ = extracting.await;
    }
    rescanning.abort();
    let _ = rescanning.await;
    if let Some(tray) = tray {
        tray.abort();
        let _ = tray.await;
    }
    // Every notification held closed (daily-use.md, section 1.5).
    daemon.notifications.stop().await;
    notifying.abort();
    let _ = notifying.await;
    daemon.stop().await;
    if let Err(e) = std::fs::remove_file(&socket) {
        tracing::warn!(socket = %socket.display(), error = %e, "removing the socket");
    }
    tracing::info!("stopped");
    ExitCode::SUCCESS
}
