//! The window, shown when the user asks (window-reading.md, section 2):
//! the tray's click, Sprint 5's `show_window`, a notification's click
//! (daily-use.md, section 1.4). A connected window is told `show`; with
//! none, the window's program is started, detached. And what each window
//! connected says of itself (`window_state`): whether it has the focus, on
//! which account. The tray's click closes a window that has the focus
//! (#133).

use std::path::PathBuf;
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::{Arc, Mutex};
use std::time::{Duration, Instant};

use owl_link::{Event, Peer, ShowPlace, ShowSheet};
use owl_types::{AccountId, ConversationId, LocalId, Origin, OutboxId};

use crate::daemon::lock;

/// The window's program, beside the background process's.
pub const PROGRAM: &str = "hocus-owl-window";
/// The variable a Wayland compositor's token reaches a program by.
const ACTIVATION_TOKEN: &str = "XDG_ACTIVATION_TOKEN";
/// A window that lost the focus this recently still has it for the tray's
/// click. On some desktops the click itself takes the keyboard (a shell's
/// panel, as it is pressed) before the item hears `Activate`, and the
/// window's `window_state` saying so may come first: without this, a
/// window in front would never close. Short, so that a click on the owl
/// soon after going to another window still brings this one back.
pub const FOCUS_GRACE: Duration = Duration::from_secs(1);
/// A window shown or started this recently is not in front for the tray's
/// click: it is shown again. The click that brought it (a host's second
/// `Activate` for one press, a second press while it comes up) would else
/// close it at once (#172).
pub const SHOW_GRACE: Duration = Duration::from_secs(1);

/// The connected windows, and the one started last.
#[derive(Debug)]
pub struct Windows {
    program: Option<PathBuf>,
    /// Running as the user's service: the session's bus, whose service
    /// manager moves each window started into a scope of its own
    /// (daily-use.md, section 3.1).
    scopes: Option<String>,
    peers: Mutex<Vec<Peer>>,
    /// Each connected window's last `window_state`.
    states: Mutex<Vec<(Peer, State)>>,
    /// While it runs, a window started is not started again; its end is
    /// logged, with its status.
    started: Mutex<Option<Arc<AtomicBool>>>,
    /// When a window was last told to show itself, or started.
    shown_at: Mutex<Option<Instant>>,
}

/// What a window said of itself last.
#[derive(Debug, Clone, PartialEq, Eq)]
struct State {
    focused: bool,
    account: Option<AccountId>,
    /// When it last lost the focus, on the monotonic clock.
    unfocused_at: Option<Instant>,
}

impl State {
    /// Whether the tray's click finds it in front.
    fn in_front(&self, now: Instant) -> bool {
        self.focused
            || self
                .unfocused_at
                .is_some_and(|at| now.saturating_duration_since(at) < FOCUS_GRACE)
    }
}

/// What to show.
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct Showing {
    pub account: Option<AccountId>,
    pub conversation: Option<ConversationId>,
    /// The mail in it a notification told of: the page opens on it.
    pub message: Option<LocalId>,
    /// The compositor's token for the focus, when the desktop gave one.
    pub token: Option<String>,
    /// A sheet over the account: signing it in again (daily-use.md,
    /// section 4.6).
    pub sheet: Option<ShowSheet>,
    /// A place of the account, and the outbox entry whose bar comes first
    /// (section 5.3).
    pub place: Option<ShowPlace>,
    pub outbox: Option<OutboxId>,
    /// A `mailto:` link the desktop handed `hocus-owl` (daily-use.md,
    /// section 6.3): a new message on it.
    pub mailto: Option<String>,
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
            scopes: None,
            peers: Mutex::default(),
            states: Mutex::default(),
            started: Mutex::default(),
            shown_at: Mutex::default(),
        }
    }

    /// Each window started is moved into a scope of its own by the service
    /// manager on `bus`: a restart or a stop of the service never takes it.
    pub fn in_scopes(mut self, bus: Option<String>) -> Windows {
        self.scopes = bus;
        self
    }

    /// The window's program: `OWL_TEST_WINDOW` when a test names one, else
    /// beside this program.
    pub fn program() -> Option<PathBuf> {
        if let Some(program) = owl_link::test_switch::var_os("OWL_TEST_WINDOW") {
            return Some(PathBuf::from(program));
        }
        let program = owl_config::program::beside(PROGRAM);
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
        states.retain(|(p, _)| !p.is_gone());
        let before = states
            .iter()
            .position(|(p, _)| p.same(peer))
            .map(|at| states.remove(at).1);
        let unfocused_at = match before {
            _ if focused => None,
            Some(State { focused: true, .. }) => Some(Instant::now()),
            Some(before) => before.unfocused_at,
            None => None,
        };
        let looked = account.clone().filter(|_| focused);
        states.push((
            peer.clone(),
            State {
                focused,
                account,
                unfocused_at,
            },
        ));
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

    /// Whether a window is focused, on any account: he is looking
    /// (daily-use.md, section 7.2).
    pub fn any_focused(&self) -> bool {
        let mut states = lock(&self.states);
        states.retain(|(p, _)| !p.is_gone());
        states.iter().any(|(_, s)| s.focused)
    }

    /// The tray's click (window-reading.md, section 11): a window in front
    /// (focused, or for [`FOCUS_GRACE`] after it lost the focus) is told to
    /// close; else the window is shown, or started, as [`Windows::show`]
    /// does. A window shown or started less than [`SHOW_GRACE`] ago is
    /// shown again, never closed.
    pub fn clicked(&self, showing: Showing) {
        let now = Instant::now();
        let shown = lock(&self.shown_at).map(|at| now.saturating_duration_since(at));
        if let Some(ago) = shown.filter(|ago| *ago < SHOW_GRACE) {
            tracing::info!(
                ms = ago.as_millis() as u64,
                "the tray's click on a window shown just now: shown again"
            );
            self.show(showing);
            return;
        }
        let closed = {
            let mut states = lock(&self.states);
            states.retain(|(p, _)| !p.is_gone());
            // Each told, though one window is the rule.
            states
                .iter()
                .filter(|(_, s)| s.in_front(now))
                .fold(false, |told, (peer, s)| {
                    tracing::info!(
                        focused = s.focused,
                        unfocused_ms = s
                            .unfocused_at
                            .map(|at| now.saturating_duration_since(at).as_millis() as u64),
                        "the tray's click on the window in front"
                    );
                    peer.push(Event::Close) || told
                })
        };
        if closed {
            tracing::info!("the window in front told to close");
        } else {
            self.show(showing);
        }
    }

    /// Shows the window, on `showing`'s account (its conversation, sheet,
    /// place and outbox entry) when it names them: the window connected
    /// last is told; with none, the program is started with `--account ID`
    /// and `--conversation` (and its `--message`), `--sheet`, `--place`,
    /// `--outbox` as named, `--mailto` for a link, the compositor's token
    /// in its environment.
    pub fn show(&self, showing: Showing) -> Shown {
        let told = {
            let mut peers = lock(&self.peers);
            peers.retain(|p| !p.is_gone());
            peers.iter().rev().any(|peer| {
                peer.push(Event::Show {
                    account: showing.account.clone(),
                    conversation: showing.conversation,
                    message: showing.message,
                    activation_token: showing.token.clone(),
                    sheet: showing.sheet,
                    place: showing.place,
                    outbox: showing.outbox,
                    mailto: showing.mailto.clone(),
                })
            })
        };
        if told {
            tracing::info!("the window told to show itself");
            *lock(&self.shown_at) = Some(Instant::now());
            return Shown::Told;
        }
        let mut started = lock(&self.started);
        if started
            .as_ref()
            .is_some_and(|running| running.load(Ordering::Acquire))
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
        // Held at its start until it is in its scope, when one is made.
        let mut command = match &self.scopes {
            Some(_) => crate::session::held(program),
            None => tokio::process::Command::new(program),
        };
        if let Some(account) = &showing.account {
            command.arg("--account").arg(account.as_str());
            if let Some(conversation) = showing.conversation {
                command.arg("--conversation").arg(conversation.to_string());
                if let Some(message) = showing.message {
                    command.arg("--message").arg(message.0.to_string());
                }
            }
            if let Some(sheet) = showing.sheet {
                command.arg("--sheet").arg(sheet.name());
            }
            if let Some(place) = showing.place {
                command.arg("--place").arg(place.name());
            }
            if let Some(entry) = showing.outbox {
                command.arg("--outbox").arg(entry.0.to_string());
            }
        }
        if let Some(link) = &showing.mailto {
            command.arg("--mailto").arg(link);
        }
        // Only the token given now: one this process was started with is
        // spent.
        match &showing.token {
            Some(token) => command.env(ACTIVATION_TOKEN, token),
            None => command.env_remove(ACTIVATION_TOKEN),
        };
        if self.scopes.is_none() {
            command.stdin(std::process::Stdio::null());
        }
        // Its own process group: a signal to the background process's
        // group does not reach the window, which outlives it. Nothing of
        // this process's own run: a background process the window starts
        // is not the unit's.
        command
            .env_remove(crate::lock::HANDOVER)
            .env_remove(crate::session::INVOCATION)
            .process_group(0);
        match command.spawn() {
            Ok(mut child) => {
                tracing::info!(pid = child.id(), "the window started");
                *lock(&self.shown_at) = Some(Instant::now());
                if let (Some(bus), Some(pid), Some(release)) =
                    (&self.scopes, child.id(), child.stdin.take())
                {
                    tokio::spawn(crate::session::into_scope(bus.clone(), pid, release));
                }
                let running = Arc::new(AtomicBool::new(true));
                tokio::spawn(ended(child, running.clone()));
                *started = Some(running);
                Shown::Started
            }
            Err(e) => {
                tracing::error!(program = %program.display(), error = %e, "starting the window");
                Shown::Nothing
            }
        }
    }
}

/// Waits for a window started to end, and says how: a window gone by
/// itself reads in the background process's log (its own lines are its
/// scope's, #172).
async fn ended(mut child: tokio::process::Child, running: Arc<AtomicBool>) {
    let pid = child.id();
    match child.wait().await {
        Ok(status) if status.success() => tracing::info!(pid, "the window ended"),
        Ok(status) => tracing::warn!(pid, %status, "the window ended in error"),
        Err(e) => tracing::warn!(pid, error = %e, "the window's end"),
    }
    running.store(false, Ordering::Release);
}
