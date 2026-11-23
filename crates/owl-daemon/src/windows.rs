//! The window, shown when the user asks (window-reading.md, section 2):
//! the tray's click, and Sprint 5's `show_window`. A connected window is
//! told `show`; with none, the window's program is started, detached.

use std::path::PathBuf;
use std::sync::Mutex;

use owl_link::{Event, Peer};
use owl_types::{AccountId, Origin};

/// The window's program, beside the background process's.
pub const PROGRAM: &str = "hocus-owl-window";

/// The connected windows, and the one started last.
#[derive(Debug)]
pub struct Windows {
    program: Option<PathBuf>,
    peers: Mutex<Vec<Peer>>,
    /// Until it connects, a window started is not started again.
    started: Mutex<Option<tokio::process::Child>>,
}

/// What [`Windows::show`] did.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Shown {
    /// A connected window was told.
    Told,
    /// The window's program was started.
    Started,
    /// The window started before has not connected yet.
    Starting,
    /// No window, and no program to start (logged).
    Nothing,
}

impl Windows {
    /// `program` is the window's: beside this one, or the tests' own.
    pub fn new(program: Option<PathBuf>) -> Windows {
        Windows {
            program,
            peers: Mutex::default(),
            started: Mutex::default(),
        }
    }

    /// The window's program: `OWL_TEST_WINDOW` when a test names one, else
    /// beside this program.
    pub fn program() -> Option<PathBuf> {
        if let Some(program) = std::env::var_os("OWL_TEST_WINDOW") {
            return Some(PathBuf::from(program));
        }
        let program = std::env::current_exe().ok()?.with_file_name(PROGRAM);
        program.is_file().then_some(program)
    }

    /// A client welcomed: kept when it is a window.
    pub fn joined(&self, peer: &Peer) {
        if peer.hello().origin() == Origin::Window {
            let mut peers = lock(&self.peers);
            peers.retain(|p| !p.is_gone());
            peers.push(peer.clone());
        }
    }

    /// Shows the window, on `account` when one is named: the window
    /// connected last is told; with none, the program is started with
    /// `--account ID`.
    pub fn show(&self, account: Option<&AccountId>) -> Shown {
        let told = {
            let mut peers = lock(&self.peers);
            peers.retain(|p| !p.is_gone());
            peers.iter().rev().any(|peer| {
                peer.push(Event::Show {
                    account: account.cloned(),
                })
            })
        };
        if told {
            tracing::info!("the window told to show itself");
            return Shown::Told;
        }
        let mut started = lock(&self.started);
        if let Some(child) = started.as_mut()
            && matches!(child.try_wait(), Ok(None))
        {
            return Shown::Starting;
        }
        let Some(program) = &self.program else {
            tracing::error!(
                program = PROGRAM,
                "no window to show, and no program to start"
            );
            return Shown::Nothing;
        };
        let mut command = tokio::process::Command::new(program);
        if let Some(account) = account {
            command.arg("--account").arg(account.as_str());
        }
        // Its own process group: a signal to the background process's
        // group does not reach the window, which outlives it.
        command.stdin(std::process::Stdio::null()).process_group(0);
        match command.spawn() {
            Ok(child) => {
                tracing::info!(pid = child.id(), "the window started");
                *started = Some(child);
                Shown::Started
            }
            Err(e) => {
                tracing::error!(program = %program.display(), error = %e, "starting the window");
                Shown::Nothing
            }
        }
    }
}

fn lock<T>(mutex: &Mutex<T>) -> std::sync::MutexGuard<'_, T> {
    mutex.lock().unwrap_or_else(|e| e.into_inner())
}
