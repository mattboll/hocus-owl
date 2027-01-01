//! hocus-owl-daemon: the background process, the one writer of the stores,
//! the configuration and the keyring (foundations.md, section 4). It takes
//! the writer's lock, reads the configuration, opens each account's store
//! in a writer thread of its own, then serves the local socket until
//! SIGTERM or the session's bus closing; SIGHUP reads the configuration
//! again. When its program is replaced by another version, it finishes
//! what is in flight and runs the new one in its place (daily-use.md,
//! section 3.4). `--session` first asks the user's service manager for
//! its unit, and is the background process only without one (section
//! 3.2).

// The tray and the notifier are Linux's only (docs/spikes/14-macos.md):
// elsewhere, what only they use is left unused until their port.
#![cfg_attr(not(target_os = "linux"), allow(dead_code, unused_imports))]

mod adding;
mod apart;
mod attempts;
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
mod prune;
mod reading;
mod removing;
mod repair;
mod rescan;
mod rights;
mod send_as;
mod servers;
mod session;
mod settings;
// The import and the keeping wait for their requests on the link and the
// settings sheet (#102's next lot); only the sending path uses them yet.
mod signatures;
mod signing;
mod syncing;
mod tasks;
mod test_timers;
#[cfg(target_os = "linux")]
mod tray;
mod unsubscribe;
mod upgrade;
mod uploads;
mod windows;
mod writer;

use std::process::ExitCode;
use std::time::Duration;

use owl_config::{ConfigFile, Paths};
use owl_link::{Event, Server, code};
use tokio::signal::unix::{SignalKind, signal};
use tokio::time::Instant;

use crate::adding::Network;
use crate::daemon::{About, Daemon, Link};
use crate::lock::{Lock, LockError};
use crate::notify::Handed;
use crate::syncing::Spawner;
use crate::tasks::{Failed, Life, Tasks};
use crate::upgrade::{Found, Program};
use crate::windows::Windows;

/// The exit status of a background process that finds another holding the
/// lock: not a failure (the unit's `SuccessExitStatus=3`).
const HELD: u8 = 3;
/// A stop's drain (section 3.3): what is in flight has this long.
const STOP_DRAIN: Duration = Duration::from_secs(30);
/// An upgrade's drain (section 3.5): a submission in flight has this long.
const UPGRADE_DRAIN: Duration = Duration::from_secs(120);
/// The windows told `upgrading` have this long to save and leave.
const WINDOWS_LEAVE: Duration = Duration::from_secs(10);

/// The long tasks' names, for the log.
const SERVING: &str = "serving";
const EXTRACTING: &str = "extracting";
const RESCANNING: &str = "rescanning";
const PRUNING: &str = "pruning";
const UPLOADING: &str = "uploading";
const TRAY: &str = "tray";
const NOTIFYING: &str = "notifying";
const REPAIRING: &str = "repairing";

const USAGE: &str = "usage: hocus-owl-daemon [--session]

The background process of Hocus Owl: it keeps the mail stores and writes them,
alone. With --session, the user's service manager starts it, when it has
hocus-owl.service.";

fn main() -> ExitCode {
    // Before anything could replace the program.
    owl_config::program::read_at_start();
    let program = Program::at_start();
    tracing_subscriber::fmt()
        .with_writer(std::io::stderr)
        .with_max_level(tracing::Level::INFO)
        .init();
    // Before any thread or task starts. A panic's message may quote a
    // mail, an address or a token: the log says where only. A long task's
    // panic then stops the process (`tasks`).
    std::panic::set_hook(Box::new(|info| match info.location() {
        Some(at) => tracing::error!(
            file = at.file(),
            line = at.line(),
            "a panic (its message is not logged)"
        ),
        None => tracing::error!("a panic (its message is not logged)"),
    }));
    let session_bus = std::env::var("DBUS_SESSION_BUS_ADDRESS").ok();
    match std::env::args().nth(1).as_deref() {
        None => {}
        Some("--session") => {
            if ask_for_unit(session_bus.as_deref()) == session::Asked::Started {
                return ExitCode::SUCCESS;
            }
        }
        Some("--version") => {
            println!("hocus-owl-daemon {}", owl_link::version());
            return ExitCode::SUCCESS;
        }
        Some(_) => {
            eprintln!("{USAGE}");
            return ExitCode::from(2);
        }
    }
    // The windows the program before this one started (#232).
    #[cfg(target_os = "linux")]
    owl_link::children::reap_inherited();
    let paths = match Paths::from_env() {
        Ok(paths) => paths,
        Err(e) => {
            tracing::error!("{e}");
            return ExitCode::FAILURE;
        }
    };
    // Before anything is touched, the socket included: a second process
    // leaves the first's alone.
    let lock = match Lock::take(&paths.lock_file()) {
        Ok(lock) => lock,
        Err(e @ LockError::Held { .. }) => {
            tracing::error!("{e}");
            return ExitCode::from(HELD);
        }
        Err(e) => {
            tracing::error!("{e}");
            return ExitCode::FAILURE;
        }
    };
    tracing::info!(
        version = owl_link::version(),
        pid = std::process::id(),
        "starting"
    );
    // What the program before this one left: read even when this one
    // started anew, so an old file never lingers.
    let handover = upgrade::take_handover(&paths.runtime_dir());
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
    let start = Start {
        paths,
        file,
        network,
        program: program.clone(),
        handed: handover.map(|h| h.notifications),
    };
    let ended = runtime.block_on(local.run_until(async move {
        let (spawner, spawning) = Spawner::new();
        tokio::task::spawn_local(spawning);
        run(start, spawner).await
    }));
    // Every task and thread ended before the program is replaced.
    drop(local);
    drop(runtime);
    match ended {
        Ended::Stopped(code) => code,
        Ended::Upgraded => {
            let Some(program) = program else {
                return ExitCode::FAILURE;
            };
            let e = program.replace(&lock);
            tracing::error!(program = %program.path.display(), error = %e, "the new program does not run");
            ExitCode::FAILURE
        }
    }
}

/// `--session`, before anything else: the session's bus, asked once.
fn ask_for_unit(bus: Option<&str>) -> session::Asked {
    let runtime = match tokio::runtime::Builder::new_current_thread()
        .enable_all()
        .build()
    {
        Ok(runtime) => runtime,
        Err(e) => {
            tracing::error!(error = %e, "asking for the service: no event loop");
            return session::Asked::Myself;
        }
    };
    runtime.block_on(session::ask_for_unit(bus))
}

/// What the process starts with.
struct Start {
    paths: Paths,
    file: ConfigFile,
    network: Network,
    program: Option<Program>,
    /// The notifications the program before this one held open.
    handed: Option<Handed>,
}

/// How the process ends.
enum Ended {
    Stopped(ExitCode),
    /// Its program was replaced: the new one runs in its place.
    Upgraded,
}

/// Why the loop ended.
enum Why {
    Signal(&'static str),
    /// The session's bus closed: the session ended.
    BusClosed,
    /// The program was removed: the package is gone.
    Removed,
    Upgrade(String),
    /// A long task ended, or panicked, without being asked to.
    Failed(Failed),
}

/// The session's bus, DNS, and the tests' IMAP and SMTP servers and DNS.
fn network() -> Result<Network, String> {
    // The tests' switches, read in debug builds only (owl_link::test_switch).
    let test_imap = owl_link::test_switch::var("OWL_TEST_IMAP")
        .map(|addr| addr.parse())
        .transpose()
        .map_err(|e| format!("OWL_TEST_IMAP is not an address and port: {e}"))?;
    // A test's DNS answers, never a real lookup in tests: a test's server
    // without a test's DNS answers nothing, as a domain without records.
    let resolver = match (owl_link::test_switch::var_os("OWL_TEST_DNS"), test_imap) {
        (Some(path), _) => finding::Resolver::table(std::path::Path::new(&path))?,
        (None, Some(_)) => finding::Resolver::Unset,
        (None, None) => finding::Resolver::system(),
    };
    Ok(Network {
        session_bus: std::env::var("DBUS_SESSION_BUS_ADDRESS").ok(),
        test_imap,
        test_smtp: test_smtp()?,
        resolver,
    })
}

/// `OWL_TEST_SMTP=127.0.0.1:PORT`, trusted by the certificate (DER) in
/// `OWL_TEST_SMTP_CERT`: the tests' responder, on this machine only. It
/// stands for every submission server, tried with the TLS the account's
/// own server would have: from the first byte for Gmail, as a plain
/// account's `smtp-tls` says (STARTTLS on 587 when not said).
fn test_smtp() -> Result<Option<adding::TestSmtp>, String> {
    let Some(addr) = owl_link::test_switch::var("OWL_TEST_SMTP") else {
        return Ok(None);
    };
    let addr: std::net::SocketAddr = addr
        .parse()
        .map_err(|e| format!("OWL_TEST_SMTP is not an address and port: {e}"))?;
    if !addr.ip().is_loopback() {
        return Err("OWL_TEST_SMTP is refused: not on this machine".to_owned());
    }
    let certificate = owl_link::test_switch::var_os("OWL_TEST_SMTP_CERT")
        .ok_or("OWL_TEST_SMTP needs OWL_TEST_SMTP_CERT")?;
    let certificate = std::fs::read(&certificate)
        .map_err(|e| format!("OWL_TEST_SMTP_CERT cannot be read: {e}"))?;
    Ok(Some(adding::TestSmtp { addr, certificate }))
}

async fn run(start: Start, spawner: Spawner) -> Ended {
    let Start {
        paths,
        file,
        network,
        program,
        handed,
    } = start;
    // Taken first: a signal during the stores' opening waits for the loop.
    let signals = (
        signal(SignalKind::terminate()),
        signal(SignalKind::interrupt()),
        signal(SignalKind::hangup()),
    );
    let (Ok(mut term), Ok(mut interrupt), Ok(mut hangup)) = signals else {
        tracing::error!("cannot listen for signals");
        return Ended::Stopped(ExitCode::FAILURE);
    };
    let service = session::in_unit();
    let windows =
        Windows::new(Windows::program()).in_scopes(network.session_bus.clone().filter(|_| service));
    let about = About {
        program: program.as_ref().map(|p| p.path.clone()),
        service,
    };
    let daemon = Daemon::start(paths.clone(), file, network, spawner, windows, about).await;
    let socket = paths.socket();
    let server = match Server::bind(&socket, Link(daemon.clone())) {
        Ok(server) => server,
        Err(e) => {
            tracing::error!(socket = %socket.display(), error = %e, "binding the socket");
            daemon.stop().await;
            return Ended::Stopped(ExitCode::FAILURE);
        }
    };
    tracing::info!(
        socket = %socket.display(),
        accounts = daemon.account_count(),
        pid = std::process::id(),
        "serving"
    );
    // Each watched by the loop below: one that ends unasked stops the
    // process with a failure (`tasks`).
    let mut tasks = Tasks::default();
    tasks.spawn(SERVING, Life::Process, server.run());
    // The attachments' text, one worker at a time, beside everything else.
    match extract::worker_program() {
        Some(program) => tasks.spawn(
            EXTRACTING,
            Life::Process,
            extract::run(daemon.clone(), program, daemon.wake.subscribe()),
        ),
        None => tracing::error!(
            program = owl_extract::PROGRAM,
            "the attachments' worker is not beside this program: their text stays unread"
        ),
    }
    // Messages stored before the set-apart rules, or checked under older
    // ones, checked again: newest first, beside everything else.
    tasks.spawn(RESCANNING, Life::Process, rescan::run(daemon.clone()));
    // What the stores keep of what was asked, pruned 10 minutes after the
    // start, then daily (daily-use.md, section 11).
    tasks.spawn(PRUNING, Life::Process, prune::run(daemon.clone()));
    // Drafts go to the server's Drafts once still, and on close (writing.md
    // section 4).
    tasks.spawn(UPLOADING, Life::Process, uploads::run(daemon.clone()));
    // The icon in the desktop's tray, on the session's bus: with none, no
    // icon, and nothing else changes; the bus refusing it ends the task.
    // No tray off Linux yet (an `NSStatusItem` on macOS,
    // docs/spikes/14-macos.md).
    #[cfg(target_os = "linux")]
    if let Some(bus) = daemon.network.session_bus.clone() {
        tasks.spawn(TRAY, Life::MayEnd, tray::run(daemon.clone(), bus));
    }
    // Notifications for important mail, on the same bus: with none, the
    // new mail is done with all the same, and nothing is queued.
    tasks.spawn(
        NOTIFYING,
        Life::Process,
        notify::run(daemon.clone(), daemon.network.session_bus.clone(), handed),
    );
    // An account GNOME's accounts mend signs in again by itself (section
    // 4.4); with no session's bus, nothing to follow.
    tasks.spawn(REPAIRING, Life::MayEnd, repair::run(daemon.clone()));
    // Its program replaced, or removed (section 3.4).
    let upgrades = async {
        match program {
            Some(program) => upgrade::watch(program, upgrade::Schedule::from_env()).await,
            None => std::future::pending().await,
        }
    };
    tokio::pin!(upgrades);
    let bus_closed = session::bus_closed(daemon.network.session_bus.clone());
    tokio::pin!(bus_closed);
    let why = loop {
        tokio::select! {
            _ = term.recv() => break Why::Signal("SIGTERM"),
            _ = interrupt.recv() => break Why::Signal("SIGINT"),
            _ = hangup.recv() => daemon.reload().await,
            () = &mut bus_closed => break Why::BusClosed,
            found = &mut upgrades => match found {
                Found::New(version) => break Why::Upgrade(version),
                Found::Removed => break Why::Removed,
            },
            failed = tasks.failed() => break Why::Failed(failed),
        }
    };
    let failed = matches!(why, Why::Failed(_));
    let upgrading = match why {
        Why::Signal(signal) => {
            tracing::info!("{signal}: stopping");
            false
        }
        Why::BusClosed => {
            tracing::info!("the session's bus closed: stopping");
            false
        }
        Why::Removed => {
            tracing::info!("the program was removed: stopping");
            false
        }
        Why::Upgrade(version) => ready_to_replace(&daemon, &version, &mut term).await,
        // The same stop as a signal's, the journal and the stores left as
        // tidy; then a failure, so that the unit starts the process again.
        Why::Failed(Failed::Returned(task)) => {
            tracing::error!(task, "a long task ended without being asked to: stopping");
            false
        }
        Why::Failed(Failed::Panicked(task)) => {
            tracing::error!(task, "a long task panicked: stopping");
            false
        }
    };
    // No new client; a request already read is done before the writer
    // stops, or answered `stopping`.
    tasks.stop(SERVING).await;
    if !upgrading {
        daemon.drain(Instant::now() + STOP_DRAIN).await;
    }
    // A worker running is killed with its task.
    tasks.stop(EXTRACTING).await;
    tasks.stop(RESCANNING).await;
    // A step in flight is its writer's job: it ends, or never starts.
    tasks.stop(PRUNING).await;
    tasks.stop(UPLOADING).await;
    tasks.stop(REPAIRING).await;
    tasks.stop(TRAY).await;
    // Every notification held closed (daily-use.md, section 1.5); after an
    // upgrade, left open for the new program.
    let handed = if upgrading {
        Some(daemon.notifications.hand_over().await)
    } else {
        daemon.notifications.stop().await;
        None
    };
    tasks.stop(NOTIFYING).await;
    daemon.stop().await;
    if let Err(e) = std::fs::remove_file(&socket) {
        tracing::warn!(socket = %socket.display(), error = %e, "removing the socket");
    }
    if let Some(handed) = handed
        && let Err(e) = upgrade::write_handover(&daemon.paths.runtime_dir(), handed)
    {
        tracing::warn!(error = %e, "writing the handover: the new program closes nothing of before");
    }
    tracing::info!("stopped");
    if upgrading {
        Ended::Upgraded
    } else if failed {
        Ended::Stopped(ExitCode::FAILURE)
    } else {
        Ended::Stopped(ExitCode::SUCCESS)
    }
}

/// The steps before the exec (section 3.4), still serving: reading,
/// gestures and drafts are recorded meanwhile. What is in flight finishes
/// (nothing new starts that the exec would cut), a sign-in attempt held is
/// waited for, then every client is told and the windows leave. False
/// when SIGTERM came first: the process stops instead.
async fn ready_to_replace(
    daemon: &Daemon,
    version: &str,
    term: &mut tokio::signal::unix::Signal,
) -> bool {
    tracing::info!(
        version,
        "restarting into the new version: finishing what is in flight"
    );
    daemon.set_restarting(version);
    daemon.drain(Instant::now() + UPGRADE_DRAIN).await;
    // An attempt may be held for minutes: the session's end wins.
    tokio::select! {
        () = daemon.attempts_settled() => {}
        _ = term.recv() => {
            tracing::info!("SIGTERM while restarting: stopping instead");
            return false;
        }
    }
    // The windows save their drafts and run the new program.
    daemon.tell_everyone(&Event::Upgrading {
        version: version.to_owned(),
    });
    if !daemon.windows_left(WINDOWS_LEAVE).await {
        tracing::warn!("a window did not leave in time: replacing all the same");
    }
    true
}
