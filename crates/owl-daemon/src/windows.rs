//! The window, shown when the user asks (window-reading.md, section 2):
//! the tray's click, Sprint 5's `show_window`, a notification's click
//! (daily-use.md, section 1.4). A connected window is told `show`; with
//! none, the window's program is started, detached. And what each window
//! connected says of itself (`window_state`): whether it has the focus, on
//! which account.

use std::path::PathBuf;
use std::sync::Mutex;

use owl_link::{Event, Peer};
use owl_types::{AccountId, ConversationId, Origin};

/// The window's program, beside the background process's.
pub const PROGRAM: &str = "hocus-owl-window";
/// The variable a Wayland compositor's token reaches a program by.
const ACTIVATION_TOKEN: &str = "XDG_ACTIVATION_TOKEN";

/// The connected windows, and the one started last.
#[derive(Debug)]
pub struct Windows {
    program: Option<PathBuf>,
    peers: Mutex<Vec<Peer>>,
    /// Each connected window's last `window_state`.
    states: Mutex<Vec<(Peer, State)>>,
    /// Until it connects, a window started is not started again.
    started: Mutex<Option<tokio::process::Child>>,
}

/// What a window said of itself last.
#[derive(Debug, Clone, PartialEq, Eq)]
struct State {
    focused: bool,
    account: Option<AccountId>,
}

/// What to show.
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct Showing {
    pub account: Option<AccountId>,
    pub conversation: Option<ConversationId>,
    /// The compositor's token for the focus, when the desktop gave one.
    pub token: Option<String>,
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
            states: Mutex::default(),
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

    /// A window's `window_state`, kept for its connection. The account it
    /// looks at, when it is focused on one: "he looked" (daily-use.md,
    /// section 1.6).
    pub fn set_state(
        &self,
        peer: &Peer,
        focused: bool,
        account: Option<AccountId>,
    ) -> Option<AccountId> {
        let mut states = lock(&self.states);
        states.retain(|(p, _)| !p.is_gone() && !p.same(peer));
        let looked = account.clone().filter(|_| focused);
        states.push((peer.clone(), State { focused, account }));
        looked
    }

    /// Whether a window is focused on `account`. A window gone counts as
    /// unfocused.
    pub fn focused_on(&self, account: &AccountId) -> bool {
        let mut states = lock(&self.states);
        states.retain(|(p, _)| !p.is_gone());
        states
            .iter()
            .any(|(_, s)| s.focused && s.account.as_ref() == Some(account))
    }

    /// Shows the window, on `showing`'s account and conversation when it
    /// names them: the window connected last is told; with none, the
    /// program is started with `--account ID --conversation ID`, and the
    /// compositor's token in its environment.
    pub fn show(&self, showing: Showing) -> Shown {
        let told = {
            let mut peers = lock(&self.peers);
            peers.retain(|p| !p.is_gone());
            peers.iter().rev().any(|peer| {
                peer.push(Event::Show {
                    account: showing.account.clone(),
                    conversation: showing.conversation,
                    activation_token: showing.token.clone(),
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
        if let Some(account) = &showing.account {
            command.arg("--account").arg(account.as_str());
            if let Some(conversation) = showing.conversation {
                command.arg("--conversation").arg(conversation.to_string());
            }
        }
        // Only the token given now: one this process was started with is
        // spent.
        match &showing.token {
            Some(token) => command.env(ACTIVATION_TOKEN, token),
            None => command.env_remove(ACTIVATION_TOKEN),
        };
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
