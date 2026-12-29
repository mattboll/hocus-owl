//! Notifications for important mail (daily-use.md, section 1): one per
//! conversation through the desktop's freedesktop Notifications server,
//! closed by hocus-owl once the user looks at that account's mail.
//!
//! What notifies is the store's to say ([`owl_store::Store::take_to_tell`],
//! on the account's writer, its new mail done with in the same commit);
//! this decides the rest on the event loop, at most once a second after
//! the stores change, as the tray's dot: the account's mode, a window
//! focused on it, more than three at once grouped. Its state (the ids it
//! holds open, by account and conversation) lives here, in memory only: an
//! id is the server's for its session, and one left over after a crash is
//! never closed, as it could be another application's by now.
//!
//! The buttons are the user's own gestures, recorded by the writer as the
//! window's are, and sent by the sender; Annuler undoes the record named.
//! Logs count and name ids, never a summary, a body or an address.
//!
//! After an upgrade (daily-use.md, section 3.5) the ids held open are
//! handed to the program run next, with their account and conversation
//! (never a subject): it takes them while the same server owns the name.
//!
//! The same server tells two more things the user would miss with the
//! window closed (sections 4 and 5): an account that needs signing in
//! again, once an episode, from its sync's state; and a send stuck or
//! refused, once each state it reaches (the store keeps when it was told).
//! Each is told by its own file (`mail.rs`, `signin.rs`, `stuck.rs`); this
//! one holds the server, the ids open, the passes and the buttons.

#[cfg(target_os = "linux")]
mod bus;
#[cfg(target_os = "linux")]
mod mail;
#[cfg(target_os = "linux")]
pub mod said;
#[cfg(target_os = "linux")]
mod signin;
#[cfg(target_os = "linux")]
mod stuck;

use std::collections::{BTreeMap, HashMap, HashSet};
use std::sync::{Arc, Mutex};
use std::time::Duration;

use owl_config::Presence;
use owl_link::{NotificationsStatus, ShowPlace, ShowSheet};
use owl_store::RecordId;
use owl_sync::Storage;
use owl_types::{AccountId, ConversationId, Gesture, GestureKind, LocalId, OutboxId, OutboxState};
use owl_words::Lang;
use serde::{Deserialize, Serialize};
use tokio::sync::{mpsc, oneshot};
use tokio::time::Instant;
#[cfg(target_os = "linux")]
use zbus::export::futures_core::Stream;

use crate::daemon::{Daemon, lock, read, wall_now};
#[cfg(target_os = "linux")]
use crate::tray::pixmap;
use crate::windows::Showing;
#[cfg(target_os = "linux")]
use bus::{Icon, Present, ServerProxy};
#[cfg(target_os = "linux")]
use said::{Note, key};
#[cfg(target_os = "linux")]
use signin::Episode;

/// The stores are looked at again at most this often.
const EVERY: Duration = Duration::from_secs(1);
/// A new mail without its body yet waits this long for its verdict; past
/// it, it is told without its subject.
const WAIT_FOR_BODY: Duration = Duration::from_secs(60);
/// The short notification a button leaves is closed after this: the
/// toast's time.
const UNDO_FOR: Duration = Duration::from_secs(10);
/// More than this many at once in one account: one notification for them.
const GROUPED_PAST: usize = 3;
/// Stopping, the notifications are closed within this.
const STOP_WITHIN: Duration = Duration::from_secs(3);

/// The background process's side of the notifications: what the link and
/// the tray tell them, and what `status` reads of them.
#[derive(Debug)]
pub struct Notifications {
    commands: mpsc::UnboundedSender<Command>,
    /// Taken by [`run`].
    receiver: Mutex<Option<mpsc::UnboundedReceiver<Command>>>,
    status: Mutex<NotificationsStatus>,
}

#[derive(Debug)]
enum Command {
    /// The user looks at the account's mail: its notifications go.
    Looked(AccountId),
    /// Every notification closed, then the loop ends.
    Stop(oneshot::Sender<()>),
    /// The loop ends, every notification left open, and what it holds
    /// given for the program run next.
    HandOver(oneshot::Sender<Handed>),
}

/// The notifications held open, for the program run next after an
/// upgrade: ids and what they name, never what they say.
#[derive(Debug, Clone, Default, PartialEq, Eq, Serialize, Deserialize)]
pub struct Handed {
    /// The notification server's unique name on the bus: another owner
    /// holds other ids.
    pub owner: Option<String>,
    pub open: Vec<HandedNote>,
    /// The accounts in an episode of signing in (section 4.1), and whether
    /// it was told: an upgrade does not tell it again.
    #[serde(default)]
    pub signing_in: Vec<HandedEpisode>,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct HandedEpisode {
    pub account: AccountId,
    pub told: bool,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct HandedNote {
    pub id: u32,
    pub account: AccountId,
    #[serde(flatten)]
    pub shows: HandedShows,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(tag = "shows", rename_all = "snake_case")]
pub enum HandedShows {
    Conversation {
        conversation: ConversationId,
        messages: Vec<LocalId>,
    },
    Grouped,
    Undo {
        record: i64,
    },
    SignIn,
    Stuck {
        entry: OutboxId,
        state: OutboxState,
    },
}

impl Default for Notifications {
    fn default() -> Self {
        let (commands, receiver) = mpsc::unbounded_channel();
        Notifications {
            commands,
            receiver: Mutex::new(Some(receiver)),
            status: Mutex::new(NotificationsStatus {
                open: 0,
                server: None,
            }),
        }
    }
}

impl Notifications {
    /// A window focused on `account` (daily-use.md, section 1.5).
    pub fn looked(&self, account: AccountId) {
        let _ = self.commands.send(Command::Looked(account));
    }

    pub fn status(&self) -> NotificationsStatus {
        lock(&self.status).clone()
    }

    /// Closes every notification held, before the process stops.
    pub async fn stop(&self) {
        let (done, closed) = oneshot::channel();
        if self.commands.send(Command::Stop(done)).is_ok() {
            let _ = tokio::time::timeout(STOP_WITHIN, closed).await;
        }
    }

    /// Stops following them, every one left open: what the program run
    /// next takes over.
    pub async fn hand_over(&self) -> Handed {
        let (done, handed) = oneshot::channel();
        if self.commands.send(Command::HandOver(done)).is_err() {
            return Handed::default();
        }
        tokio::time::timeout(STOP_WITHIN, handed)
            .await
            .ok()
            .and_then(Result::ok)
            .unwrap_or_default()
    }
}

/// What a notification held open shows.
#[derive(Debug, Clone)]
enum Shown {
    Conversation {
        account: AccountId,
        conversation: ConversationId,
        /// The messages it told of: what its buttons act on.
        messages: Vec<LocalId>,
        /// Its body, for the short one a button leaves.
        body: String,
    },
    /// Many at once in one account.
    Grouped { account: AccountId },
    /// The short one after a button, with Annuler on `record`.
    Undo {
        account: AccountId,
        record: RecordId,
    },
    /// The account needs signing in again.
    SignIn { account: AccountId },
    /// A send that needs the user, in the state it was told in.
    Stuck {
        account: AccountId,
        entry: OutboxId,
        state: OutboxState,
    },
}

impl Shown {
    fn account(&self) -> &AccountId {
        match self {
            Shown::Conversation { account, .. }
            | Shown::Grouped { account }
            | Shown::Undo { account, .. }
            | Shown::SignIn { account }
            | Shown::Stuck { account, .. } => account,
        }
    }

    /// Important mail's, which only an account that notifies shows.
    fn of_mail(&self) -> bool {
        matches!(
            self,
            Shown::Conversation { .. } | Shown::Grouped { .. } | Shown::Undo { .. }
        )
    }
}

/// The session's bus, and the server's proxy on it.
#[cfg(target_os = "linux")]
struct Desktop {
    connection: zbus::Connection,
    server: ServerProxy<'static>,
}

/// The signals followed, each `None` without a bus: the name's owner, and
/// the server's own, in the order it sent them (a click's token comes
/// just before its action).
#[cfg(target_os = "linux")]
struct Signals {
    owners: Option<zbus::proxy::OwnerChangedStream<'static>>,
    server: Option<zbus::proxy::SignalStream<'static>>,
}

/// One of the server's signals.
#[cfg(target_os = "linux")]
enum Said {
    Closed(u32),
    Action(u32, String),
    Token(u32, String),
}

#[cfg(target_os = "linux")]
impl Said {
    fn of(message: &zbus::Message) -> Option<Said> {
        let header = message.header();
        let body = message.body();
        match header.member()?.as_str() {
            "NotificationClosed" => {
                let (id, _reason): (u32, u32) = body.deserialize().ok()?;
                Some(Said::Closed(id))
            }
            "ActionInvoked" => {
                let (id, key): (u32, String) = body.deserialize().ok()?;
                Some(Said::Action(id, key))
            }
            "ActivationToken" => {
                let (id, token): (u32, String) = body.deserialize().ok()?;
                Some(Said::Token(id, token))
            }
            _ => None,
        }
    }
}

#[cfg(target_os = "linux")]
struct Notifier {
    daemon: Arc<Daemon>,
    lang: Lang,
    desktop: Option<Desktop>,
    present: Option<Present>,
    /// The server's unique name, while one owns the name.
    owner: Option<String>,
    open: BTreeMap<u32, Shown>,
    /// The token the server gave just before an action, by id.
    tokens: HashMap<u32, String>,
    /// The change feed's `seq` each account was last looked at.
    looked_at: HashMap<AccountId, i64>,
    /// New mail without its body, since when, by account.
    waiting: HashMap<(AccountId, LocalId), Instant>,
    /// When the stores are looked at next.
    pass_at: Option<Instant>,
    last_pass: Option<Instant>,
    /// The short notifications to close, and when.
    closing: Vec<(Instant, u32)>,
    icons: HashMap<String, Icon>,
    /// The accounts that need signing in again.
    episodes: HashMap<AccountId, Episode>,
}

/// Follows the stores and the desktop's server until the process stops,
/// with what the program before this one handed over.
#[cfg(target_os = "linux")]
pub async fn run(daemon: Arc<Daemon>, address: Option<String>, handed: Option<Handed>) {
    let Some(mut commands) = lock(&daemon.notifications.receiver).take() else {
        return;
    };
    let mut wake = daemon.wake.subscribe();
    let mut runs = daemon.runs.subscribe();
    let (desktop, mut signals) = match address {
        Some(address) => connect(&address).await,
        None => (None, Signals::none()),
    };
    let mut notifier = Notifier {
        daemon,
        lang: Lang::from_env(),
        desktop,
        present: None,
        owner: None,
        open: BTreeMap::new(),
        tokens: HashMap::new(),
        looked_at: HashMap::new(),
        waiting: HashMap::new(),
        pass_at: Some(Instant::now()),
        last_pass: None,
        closing: Vec::new(),
        icons: HashMap::new(),
        episodes: HashMap::new(),
    };
    notifier.server_changed().await;
    if let Some(handed) = handed {
        notifier.take_over(handed);
    }
    loop {
        let timer = notifier.next_timer();
        tokio::select! {
            changed = wake.changed() => {
                if changed.is_err() {
                    return;
                }
                notifier.due();
            }
            changed = runs.changed() => {
                if changed.is_err() {
                    return;
                }
                notifier.due();
            }
            command = commands.recv() => match command {
                Some(Command::Looked(account)) => notifier.looked(&account).await,
                Some(Command::Stop(done)) => {
                    notifier.close_all().await;
                    let _ = done.send(());
                    return;
                }
                Some(Command::HandOver(done)) => {
                    let _ = done.send(notifier.handed());
                    return;
                }
                None => return,
            },
            Some(_) = next(&mut signals.owners) => notifier.server_changed().await,
            Some(message) = next(&mut signals.server) => match Said::of(&message) {
                Some(Said::Token(id, token)) => {
                    notifier.tokens.insert(id, token);
                }
                Some(Said::Action(id, key)) => notifier.on_action(id, &key).await,
                Some(Said::Closed(id)) => notifier.on_closed(id),
                None => {}
            },
            () = sleep_until(timer) => notifier.on_timer().await,
        }
    }
}

/// The session's bus and the server's signals; nothing when the bus
/// refuses (logged).
#[cfg(target_os = "linux")]
async fn connect(address: &str) -> (Option<Desktop>, Signals) {
    let connected = async {
        let connection = zbus::connection::Builder::address(address).build().await?;
        let server = ServerProxy::builder(&connection)
            .cache_properties(zbus::proxy::CacheProperties::No)
            .build()
            .await?;
        // Followed before the first look, so none is missed between.
        let signals = Signals {
            owners: Some(server.inner().receive_owner_changed().await?),
            server: Some(server.inner().receive_all_signals().await?),
        };
        Ok::<_, zbus::Error>((Desktop { connection, server }, signals))
    };
    match connected.await {
        Ok((desktop, signals)) => (Some(desktop), signals),
        Err(e) => {
            tracing::warn!(error = %e, "no notifications: the session's bus refused them");
            (None, Signals::none())
        }
    }
}

#[cfg(target_os = "linux")]
impl Signals {
    fn none() -> Signals {
        Signals {
            owners: None,
            server: None,
        }
    }
}

#[cfg(target_os = "linux")]
impl Notifier {
    /// The stores changed: looked at within a second of the last look.
    fn due(&mut self) {
        if self.pass_at.is_none() {
            let earliest = self
                .last_pass
                .map_or_else(Instant::now, |at| at + crate::test_timers::look(EVERY));
            self.pass_at = Some(earliest.max(Instant::now()));
        }
    }

    fn next_timer(&self) -> Option<Instant> {
        // Never sooner than a look after the last: a store that fails to
        // answer is not asked in a loop.
        let earliest = self
            .last_pass
            .map(|at| at + crate::test_timers::look(EVERY));
        let waiting = self
            .waiting
            .values()
            .map(|since| (*since + WAIT_FOR_BODY).max(earliest.unwrap_or(*since)));
        let closing = self.closing.iter().map(|(at, _)| *at);
        self.pass_at.into_iter().chain(waiting).chain(closing).min()
    }

    async fn on_timer(&mut self) {
        let now = Instant::now();
        let due: Vec<u32> = self
            .closing
            .iter()
            .filter(|(at, _)| *at <= now)
            .map(|(_, id)| *id)
            .collect();
        self.closing.retain(|(at, _)| *at > now);
        for id in due {
            self.close(id).await;
        }
        let overdue = self
            .waiting
            .values()
            .any(|since| *since + WAIT_FOR_BODY <= now);
        if overdue || self.pass_at.is_some_and(|at| at <= now) {
            self.pass_at = None;
            self.last_pass = Some(now);
            self.pass().await;
        }
    }

    /// The server's name changed hands: what it holds is gone with the
    /// one before; the new one is read.
    async fn server_changed(&mut self) {
        self.open.clear();
        self.tokens.clear();
        self.closing.clear();
        self.present = match &self.desktop {
            Some(desktop) => bus::present(&desktop.connection, &desktop.server).await,
            None => None,
        };
        self.owner = match (&self.desktop, &self.present) {
            (Some(desktop), Some(_)) => bus::owner(&desktop.connection).await,
            _ => None,
        };
        match &self.present {
            Some(present) => tracing::info!(actions = present.actions, "a notification server"),
            None => tracing::info!("no notification server"),
        }
        self.told();
    }

    /// What it holds, for the program run next.
    fn handed(&self) -> Handed {
        let open = self
            .open
            .iter()
            .map(|(id, shown)| HandedNote {
                id: *id,
                account: shown.account().clone(),
                shows: match shown {
                    Shown::Conversation {
                        conversation,
                        messages,
                        ..
                    } => HandedShows::Conversation {
                        conversation: *conversation,
                        messages: messages.clone(),
                    },
                    Shown::Grouped { .. } => HandedShows::Grouped,
                    Shown::Undo { record, .. } => HandedShows::Undo { record: record.0 },
                    Shown::SignIn { .. } => HandedShows::SignIn,
                    Shown::Stuck { entry, state, .. } => HandedShows::Stuck {
                        entry: *entry,
                        state: *state,
                    },
                },
            })
            .collect();
        tracing::info!(
            notifications = self.open.len(),
            "the notifications handed over"
        );
        Handed {
            owner: self.owner.clone(),
            open,
            signing_in: self
                .episodes
                .iter()
                .map(|(account, episode)| HandedEpisode {
                    account: account.clone(),
                    told: episode.told,
                })
                .collect(),
        }
    }

    /// What the program before this one held, taken while the same server
    /// owns the name: its ids are this one's to close. A short note's
    /// Annuler is closed after its time, from now.
    fn take_over(&mut self, handed: Handed) {
        // The episodes are the account's, whatever the server: an upgrade
        // does not tell one again (section 4.1).
        for episode in handed.signing_in {
            self.episodes
                .insert(episode.account, Episode { told: episode.told });
        }
        if handed.owner.is_none() || handed.owner != self.owner {
            tracing::info!("the notifications handed over are another server's: left alone");
            return;
        }
        let n = handed.open.len();
        for note in handed.open {
            let account = note.account;
            let shown = match note.shows {
                HandedShows::Conversation {
                    conversation,
                    messages,
                } => Shown::Conversation {
                    account,
                    conversation,
                    messages,
                    // The subject never leaves memory: a button's short
                    // note says only when it comes back.
                    body: String::new(),
                },
                HandedShows::Grouped => Shown::Grouped { account },
                HandedShows::SignIn => Shown::SignIn { account },
                HandedShows::Stuck { entry, state } => Shown::Stuck {
                    account,
                    entry,
                    state,
                },
                HandedShows::Undo { record } => {
                    self.closing
                        .push((Instant::now() + crate::test_timers::undo(UNDO_FOR), note.id));
                    Shown::Undo {
                        account,
                        record: RecordId(record),
                    }
                }
            };
            self.open.insert(note.id, shown);
        }
        tracing::info!(notifications = n, "the notifications handed over, taken");
        self.told();
    }

    /// What `status` says.
    fn told(&self) {
        *lock(&self.daemon.notifications.status) = NotificationsStatus {
            open: self.open.len() as u64,
            server: self.present.as_ref().map(|p| p.name.clone()),
        };
    }

    /// Each open account whose store changed (or whose new mail waited
    /// long enough for its body) looked at: what to tell, what is done.
    async fn pass(&mut self) {
        let (accounts, _) = self.daemon.every_account();
        let notifying: HashSet<AccountId> = accounts
            .iter()
            .filter(|(a, _)| a.presence == Presence::Notify && !a.kept)
            .map(|(a, _)| a.id.clone())
            .collect();
        let open_accounts: HashSet<AccountId> = accounts
            .iter()
            .filter(|(a, _)| !a.kept)
            .map(|(a, _)| a.id.clone())
            .collect();
        // An account that stopped notifying: its mail's notifications go;
        // one removed, or kept, all of them.
        let stopped: Vec<u32> = self
            .open
            .iter()
            .filter(|(_, shown)| {
                !open_accounts.contains(shown.account())
                    || (shown.of_mail() && !notifying.contains(shown.account()))
            })
            .map(|(id, _)| *id)
            .collect();
        for id in stopped {
            self.close(id).await;
        }
        self.episodes
            .retain(|account, _| open_accounts.contains(account));
        let many = notifying.len() > 1;
        let sending = accounts
            .iter()
            .filter(|(a, _)| !a.kept && self.daemon.network.submission(a).is_some())
            .count()
            > 1;
        let now = Instant::now();
        let mut read = Vec::new();
        for (settings, _) in accounts {
            if settings.kept {
                continue;
            }
            let Ok((writer, _)) = self.daemon.writer(&settings.id) else {
                continue;
            };
            let sign_in = self.daemon.sign_in(&settings.id);
            self.signing_in(&settings, &writer, sign_in).await;
            let seq = *writer.seq().borrow();
            read.push((settings.id.clone(), seq, sign_in));
            let overdue = self
                .waiting
                .iter()
                .any(|((a, _), since)| a == &settings.id && *since + WAIT_FOR_BODY <= now);
            if self.looked_at.get(&settings.id) == Some(&seq) && !overdue {
                continue;
            }
            self.looked_at.insert(settings.id.clone(), seq);
            let id = settings.id.clone();
            let open = self.conversations_of(&id);
            let waited: HashSet<LocalId> = self
                .waiting
                .iter()
                .filter(|((a, _), since)| a == &id && **since + WAIT_FOR_BODY <= now)
                .map(|((_, m), _)| *m)
                .collect();
            let at = wall_now();
            let telling = writer
                .run(move |store| store.take_to_tell(at, &waited, &open))
                .await;
            let telling = match telling {
                Ok(Ok(telling)) => telling,
                Ok(Err(e)) => {
                    tracing::error!(account = %id, error = %e, "looking for mail to notify");
                    continue;
                }
                Err(owl_sync::Gone) => continue,
            };
            self.tell(&settings, telling, many).await;
            let open = self.stuck_of(&id);
            let stuck = writer
                .run(move |store| store.take_stuck_sends(at, &open))
                .await;
            match stuck {
                Ok(Ok(stuck)) => self.tell_stuck(&settings, stuck, sending).await,
                Ok(Err(e)) => {
                    tracing::error!(account = %id, error = %e, "looking for sends to tell");
                }
                Err(owl_sync::Gone) => {}
            }
        }
        self.told();
        // Logged once all is told: what a pass at a seq saw is on the
        // server by then (a test's proof that nothing comes).
        if crate::test_timers::passes() {
            for (account, seq, sign_in) in read {
                tracing::info!(account = %account, ?sign_in, seq, "the notifier's pass");
            }
        }
    }

    async fn send(
        &mut self,
        note: &Note,
        replaces: u32,
        icon: &Icon,
        opens: bool,
        shown: Shown,
    ) -> Option<u32> {
        let (Some(desktop), Some(present)) = (&self.desktop, &self.present) else {
            return None;
        };
        let sending = bus::Sending {
            replaces,
            icon,
            opens,
        };
        let account = shown.account().clone();
        match bus::send(&desktop.server, present, note, sending).await {
            Ok(id) => {
                if replaces != 0 && replaces != id {
                    self.open.remove(&replaces);
                }
                self.open.insert(id, shown);
                tracing::info!(account = %account, id, replaces, "notification sent");
                self.told();
                Some(id)
            }
            Err(e) => {
                tracing::warn!(account = %account, error = %e, "the notification server refused one");
                None
            }
        }
    }

    /// A window focused on `account`: he looks. Its notifications go, and
    /// its sign-in, if it needs one, is told by the window's banner.
    async fn looked(&mut self, account: &AccountId) {
        if let Some(episode) = self.episodes.get_mut(account) {
            episode.told = true;
        }
        self.close_account(account).await;
    }

    /// The account's notifications, closed: he looks at its mail.
    async fn close_account(&mut self, account: &AccountId) {
        let ids: Vec<u32> = self
            .open
            .iter()
            .filter(|(_, s)| s.account() == account)
            .map(|(id, _)| *id)
            .collect();
        if !ids.is_empty() {
            tracing::info!(account = %account, notifications = ids.len(), "the account's notifications closed: he looks");
        }
        for id in ids {
            self.close(id).await;
        }
    }

    async fn close_all(&mut self) {
        let ids: Vec<u32> = self.open.keys().copied().collect();
        for id in ids {
            self.close(id).await;
        }
    }

    /// Closes one of ours, held in this run; it leaves the table either
    /// way.
    async fn close(&mut self, id: u32) {
        if self.open.remove(&id).is_none() {
            return;
        }
        self.tokens.remove(&id);
        self.closing.retain(|(_, i)| *i != id);
        if let (Some(desktop), Some(_)) = (&self.desktop, &self.present)
            && let Err(e) = desktop.server.close_notification(id).await
        {
            tracing::warn!(id, error = %e, "closing a notification");
        }
        self.told();
    }

    /// The server closed it, whatever the reason.
    fn on_closed(&mut self, id: u32) {
        if self.open.remove(&id).is_some() {
            self.tokens.remove(&id);
            self.closing.retain(|(_, i)| *i != id);
            self.told();
        }
    }

    /// A click or a button, on one of ours.
    async fn on_action(&mut self, id: u32, action: &str) {
        let Some(shown) = self.open.get(&id).cloned() else {
            return;
        };
        let token = self.tokens.remove(&id);
        tracing::info!(account = %shown.account(), id, action, "a notification's action");
        match (action, shown) {
            (
                key::OPEN,
                Shown::Conversation {
                    account,
                    conversation,
                    messages,
                    ..
                },
            ) => {
                self.daemon.windows.show(Showing {
                    account: Some(account.clone()),
                    conversation: Some(conversation),
                    // The first it told of: where the reading starts.
                    message: messages.iter().min().copied(),
                    token,
                    ..Showing::default()
                });
                self.looked(&account).await;
            }
            (key::OPEN, Shown::Grouped { account }) => {
                self.daemon.windows.show(Showing {
                    account: Some(account.clone()),
                    token,
                    ..Showing::default()
                });
                self.looked(&account).await;
            }
            // Both open the window on the account, its reconnecting sheet
            // over it (section 4.2).
            (key::OPEN | key::RECONNECT, Shown::SignIn { account }) => {
                self.daemon.windows.show(Showing {
                    account: Some(account.clone()),
                    token,
                    sheet: Some(ShowSheet::Reconnect),
                    ..Showing::default()
                });
                self.looked(&account).await;
            }
            // Boîte d'envoi, the entry's bar first (section 5.2).
            (key::OPEN, Shown::Stuck { account, entry, .. }) => {
                self.daemon.windows.show(Showing {
                    account: Some(account.clone()),
                    token,
                    place: Some(ShowPlace::Outbox),
                    outbox: Some(entry),
                    ..Showing::default()
                });
                self.looked(&account).await;
            }
            (
                key @ (key::LATER | key::ARCHIVE),
                Shown::Conversation {
                    account,
                    messages,
                    body,
                    ..
                },
            ) => {
                self.close(id).await;
                self.button(key, &account, messages, &body).await;
            }
            (key::UNDO, Shown::Undo { account, record }) => {
                self.close(id).await;
                if let Err(problem) =
                    crate::gestures::undo_record(&self.daemon, &account, record).await
                {
                    tracing::warn!(account = %account, record = record.0, code = problem.code, "a notification's Annuler refused");
                }
            }
            _ => {}
        }
    }

    /// "Dans 3 h" or "Ranger": the user's gesture on the messages shown,
    /// then the short notification with its Annuler.
    async fn button(
        &mut self,
        action: &str,
        account: &AccountId,
        messages: Vec<LocalId>,
        body: &str,
    ) {
        let now = wall_now();
        let (gesture, until) = if action == key::LATER {
            let until = said::in_three_hours(now);
            (
                Gesture::on_messages(GestureKind::Later, messages).until(until),
                Some(until),
            )
        } else {
            (Gesture::on_messages(GestureKind::Archive, messages), None)
        };
        let recorded = match crate::gestures::users(&self.daemon, account, gesture).await {
            Ok(recorded) => recorded,
            Err(problem) => {
                tracing::warn!(account = %account, action, code = problem.code, "a notification's button refused");
                return;
            }
        };
        let note = match until {
            Some(until) => said::back(until, now, body, self.lang),
            None => said::archived(body, self.lang),
        };
        let colour = read(&self.daemon.config)
            .accounts
            .iter()
            .find(|a| &a.id == account)
            .map(|a| a.colour.as_str().to_owned())
            .unwrap_or_default();
        let icon = self.icon(&colour);
        let shown = Shown::Undo {
            account: account.clone(),
            record: recorded.id,
        };
        if let Some(id) = self.send(&note, 0, &icon, false, shown).await {
            self.closing
                .push((Instant::now() + crate::test_timers::undo(UNDO_FOR), id));
        }
    }

    /// The owl on the account's colour, made once a colour.
    fn icon(&mut self, colour: &str) -> Icon {
        self.icons
            .entry(colour.to_owned())
            .or_insert_with(|| {
                let side = pixmap::BADGE;
                Icon {
                    side: side as i32,
                    rgba: pixmap::badge(rgb(colour)).concat(),
                }
            })
            .clone()
    }
}

/// `#rrggbb`, else the default account colour.
fn rgb(colour: &str) -> [u8; 3] {
    owl_sanitize::colour(colour).unwrap_or([0x3b, 0x6e, 0xa8])
}

#[cfg(target_os = "linux")]
async fn sleep_until(at: Option<Instant>) {
    match at {
        Some(at) => tokio::time::sleep_until(at).await,
        None => std::future::pending().await,
    }
}

/// The stream's next item; never, without a stream.
#[cfg(target_os = "linux")]
async fn next<S: Stream + Unpin>(stream: &mut Option<S>) -> Option<S::Item> {
    match stream {
        Some(stream) => {
            std::future::poll_fn(|cx| std::pin::Pin::new(&mut *stream).poll_next(cx)).await
        }
        None => std::future::pending().await,
    }
}

/// No notification server off Linux yet (`UNUserNotificationCenter` on
/// macOS, docs/spikes/14-macos.md): the commands answered, nothing shown.
#[cfg(not(target_os = "linux"))]
pub async fn run(daemon: Arc<Daemon>, _address: Option<String>, _handed: Option<Handed>) {
    let Some(mut commands) = lock(&daemon.notifications.receiver).take() else {
        return;
    };
    while let Some(command) = commands.recv().await {
        match command {
            Command::Looked(_) => {}
            Command::Stop(done) => {
                let _ = done.send(());
                return;
            }
            Command::HandOver(done) => {
                let _ = done.send(Handed::default());
                return;
            }
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn an_account_s_colour_is_read_as_written() {
        assert_eq!(rgb("#8fb3ff"), [0x8f, 0xb3, 0xff]);
        assert_eq!(rgb("nonsense"), [0x3b, 0x6e, 0xa8]);
    }
}
