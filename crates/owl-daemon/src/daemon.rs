//! The background process's state: the configuration, each account with
//! its writer or its error and its sync, and the link's [`Handler`], which
//! turns requests into the writers' jobs. The logic of a gesture, an undo
//! or a check is the store's, the copy's owl-sync's; this only routes and
//! words.

use std::collections::BTreeMap;
use std::path::PathBuf;
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::{Arc, Mutex, RwLock, Weak};
use std::time::Duration;

use owl_config::{Appearance, Config, ConfigError, ConfigFile, Paths};
use owl_imap::Wire;
use owl_link::{
    AccountStatus, AddAccount, CheckAnswer, CopyAction, CopyAnswer, Event, Handler, Hello, Kinds,
    Peer, Phase, Problem, Request, ShowAnswer, StatusAnswer, StoreAt, SubscribeAnswer, SyncStatus,
    WireStatus,
};
use owl_store::{GestureError, Pace, Pause, StoreState, Who};
use owl_types::{AccountId, Actor, Origin};
use serde::Serialize;
use serde_json::Value;
use tokio::sync::{broadcast, mpsc, watch};

use crate::adding::{Chosen, Network, Signing};
use crate::code;
use crate::reading::Reading;
use crate::syncing::{self, GoaFound, Spawner, Syncing};
use crate::windows::{Showing, Shown, Windows};
use crate::writer::{Allowed, Feed, Opening, Settings, Stopped, Writer, size_on_disk};
use crate::{attempts, gestures, settings};

/// An account's settings, and its store's folder or why it is not open.
pub(crate) type Listed = (owl_config::Account, Result<PathBuf, String>);

/// One account: its writer, its copy kept without one, or why its store
/// would not open.
#[derive(Debug)]
enum Account {
    Open(Arc<Writer>),
    /// Removed, its copy kept (window-reading.md, section 9): read by the
    /// readers, written by no one, never connected.
    Kept {
        dir: PathBuf,
    },
    Broken {
        dir: PathBuf,
        words: String,
    },
}

impl Account {
    fn dir(&self) -> &std::path::Path {
        match self {
            Account::Open(writer) => writer.dir(),
            Account::Kept { dir } | Account::Broken { dir, .. } => dir,
        }
    }

    /// Whether it is what `settings` ask: a kept copy, or an account.
    fn fits(&self, settings: &owl_config::Account) -> bool {
        settings.kept == matches!(self, Account::Kept { .. })
    }
}

/// What the process says of itself in `status` (daily-use.md, section
/// 3.8).
#[derive(Debug, Clone, Default)]
pub struct About {
    /// Its program's path, read at start.
    pub program: Option<PathBuf>,
    /// It runs as the user's systemd service.
    pub service: bool,
}

#[derive(Debug)]
pub struct Daemon {
    pub(crate) paths: Paths,
    about: About,
    /// Every client connected, for the events every one is told.
    clients: Mutex<Vec<Peer>>,
    /// The new version, while what is in flight finishes before it runs.
    restarting: Mutex<Option<String>>,
    /// Stopping: no sync starts any more.
    winding: AtomicBool,
    file: Mutex<ConfigFile>,
    /// The last good configuration, for the requests.
    pub(crate) config: RwLock<Config>,
    accounts: RwLock<BTreeMap<AccountId, Arc<Account>>>,
    /// Each agent's pace, across every account.
    pace: Arc<Mutex<Pace>>,
    /// Told when any store changes, or the accounts do: the attachments'
    /// queue and the tray follow it.
    pub(crate) wake: watch::Sender<()>,
    /// Told when an account's sync changes state: a sign-in that expires
    /// is told, and a repaired account followed (daily-use.md, section 4).
    pub(crate) runs: watch::Sender<()>,
    /// When the user last looked in this run, in milliseconds since the
    /// epoch, UTC: mail that came before is no longer new to the tray's
    /// dot (daily-use.md, section 7.2). Each store keeps it too.
    pub(crate) looked: watch::Sender<Option<i64>>,
    /// The windows connected, to show one when asked.
    pub(crate) windows: Windows,
    /// The desktop's notifications for important mail.
    pub(crate) notifications: crate::notify::Notifications,
    /// Each store's last pruning, for `status`.
    pub(crate) prunes: crate::prune::Prunes,
    /// The user's programs that asked `accounts`, told each change.
    followers: Mutex<Vec<Peer>>,
    /// Sign-ins tried for accounts not added yet, held in memory.
    pub(crate) attempts: crate::attempts::Attempts,
    /// GNOME's accounts, as last listed, and who follows them.
    pub(crate) desktop: crate::desktop::Desktop,
    pub(crate) network: Network,
    /// One change of the configuration at a time (an account added, the
    /// agents' rights set, the file read again at SIGHUP): each is read,
    /// written and taken whole, so no two take a new account's store.
    pub(crate) configuring: tokio::sync::Mutex<()>,
    /// Each open account's sync.
    syncs: Mutex<BTreeMap<AccountId, Syncing>>,
    /// What each account's connections sent, across its syncs' restarts.
    wires: Mutex<BTreeMap<AccountId, Wire>>,
    /// Each account's last `sync` object, for the subscribers: kept across
    /// its syncs' restarts.
    reports: Mutex<BTreeMap<AccountId, watch::Sender<Option<SyncStatus>>>>,
    /// Where the syncs tell GNOME's ids signing in found, to write them.
    goa_found: mpsc::UnboundedSender<GoaFound>,
    spawner: Spawner,
    /// What the reading requests keep: each agent's pace, the last
    /// attachments' texts.
    pub(crate) reading: Reading,
    /// The files agents are giving for their drafts, by connection.
    pub(crate) staged: Mutex<crate::drafts::Staged>,
    /// The drafts open in a composer, by connection: closed with it.
    pub(crate) held: Arc<crate::drafts::Held>,
    /// One attachments' worker at a time, the queue's or a reader's.
    pub(crate) worker: tokio::sync::Mutex<()>,
    /// A window said its reader runs without namespaces of its own: the
    /// system's `errno`, kept for `status` while this process runs.
    pub(crate) reader_refused: Mutex<Option<i32>>,
    /// What of the user's waits on each account, counted once a change.
    pub(crate) waits: crate::signing::Waits,
}

impl Daemon {
    /// Reads the configuration, then opens each account's store (migrated,
    /// recovered), each in its own writer thread, all at once.
    pub async fn start(
        paths: Paths,
        file: ConfigFile,
        network: Network,
        spawner: Spawner,
        windows: Windows,
        about: About,
    ) -> Arc<Daemon> {
        let config = file.config().clone();
        let (goa_found, found) = mpsc::unbounded_channel();
        let daemon = Arc::new(Daemon {
            paths,
            about,
            clients: Mutex::default(),
            restarting: Mutex::default(),
            winding: AtomicBool::new(false),
            file: Mutex::new(file),
            config: RwLock::new(Config::default()),
            accounts: RwLock::default(),
            pace: Arc::default(),
            wake: watch::Sender::new(()),
            runs: watch::Sender::new(()),
            looked: watch::Sender::new(None),
            windows,
            notifications: crate::notify::Notifications::default(),
            prunes: crate::prune::Prunes::default(),
            followers: Mutex::default(),
            attempts: crate::attempts::Attempts::default(),
            desktop: crate::desktop::Desktop::default(),
            network,
            configuring: tokio::sync::Mutex::new(()),
            syncs: Mutex::default(),
            wires: Mutex::default(),
            reports: Mutex::default(),
            goa_found,
            spawner,
            reading: Reading::default(),
            staged: Mutex::default(),
            held: Arc::default(),
            worker: tokio::sync::Mutex::new(()),
            reader_refused: Mutex::new(None),
            waits: crate::signing::Waits::default(),
        });
        tokio::spawn(keep_goa_ids(Arc::downgrade(&daemon), found));
        daemon.take(config).await;
        daemon
    }

    /// Takes `config`: opens the stores of accounts new to it, stops the
    /// writers of accounts gone from it or kept (their stores stay on
    /// disk), and starts or restarts each account's sync whose settings
    /// changed; then tells the followers. Called under `configuring`, but
    /// at start.
    pub(crate) async fn take(self: &Arc<Self>, config: Config) {
        let (new, gone): (Vec<owl_config::Account>, Vec<Arc<Account>>) = {
            let mut accounts = write(&self.accounts);
            let gone_ids: Vec<AccountId> = accounts
                .iter()
                .filter(|(id, account)| {
                    !config
                        .accounts
                        .iter()
                        .any(|a| &a.id == *id && account.fits(a))
                })
                .map(|(id, _)| id.clone())
                .collect();
            let gone = gone_ids
                .iter()
                .filter_map(|id| accounts.remove(id))
                .collect();
            let new = config
                .accounts
                .iter()
                .filter(|a| !accounts.contains_key(&a.id))
                .cloned()
                .collect();
            (new, gone)
        };
        *write(&self.config) = config.clone();
        // Their syncs first: nothing more reaches their writers.
        self.resync(&config, &[]).await;
        for account in gone {
            if let Account::Open(writer) = &*account {
                writer.stop().await;
            }
        }
        let opening: Vec<(AccountId, PathBuf, Opening)> = new
            .into_iter()
            .filter_map(|settings| {
                let id = settings.id;
                let dir = self.paths.store_dir(&id);
                if settings.kept {
                    tracing::info!(account = %id, "copy kept, read-only");
                    write(&self.accounts).insert(id, Arc::new(Account::Kept { dir }));
                    return None;
                }
                let opening = Writer::start(&id, &dir, self.pace.clone(), self.wake.clone());
                Some((id, dir, opening))
            })
            .collect();
        for (id, dir, opening) in opening {
            let account = match opening.ready().await {
                Ok(writer) => {
                    tracing::info!(account = %id, "store open");
                    crate::send_as::watch(self, id.clone(), writer.events());
                    Account::Open(Arc::new(writer))
                }
                Err(words) => Account::Broken { dir, words },
            };
            write(&self.accounts).insert(id, Arc::new(account));
        }
        self.resync(&config, &[]).await;
        self.wake.send_replace(());
        self.tell_accounts().await;
        // GNOME's accounts may answer slowly: the next change does not wait.
        tokio::spawn(crate::desktop::accounts_changed(Arc::clone(self)));
    }

    /// `peer` is told each change of the accounts' settings.
    pub(crate) fn follow_accounts(&self, peer: &Peer) {
        let mut followers = lock(&self.followers);
        followers.retain(|p| !p.is_gone());
        if !followers.iter().any(|p| p.same(peer)) {
            followers.push(peer.clone());
        }
    }

    /// The accounts as the user's programs see them, to each follower.
    async fn tell_accounts(self: &Arc<Self>) {
        let followers: Vec<Peer> = {
            let mut followers = lock(&self.followers);
            followers.retain(|p| !p.is_gone());
            followers.clone()
        };
        if followers.is_empty() {
            return;
        }
        let answer = crate::reading::accounts(self, None).await;
        for peer in followers {
            peer.push(Event::Accounts(answer.clone()));
        }
    }

    /// Each open account of `config` gets a sync with its settings: one
    /// whose settings changed, or named in `again`, is started again.
    /// Syncs of accounts gone or broken are stopped.
    async fn resync(&self, config: &Config, again: &[AccountId]) {
        let writers: BTreeMap<AccountId, Arc<Writer>> = read(&self.accounts)
            .iter()
            .filter_map(|(id, account)| match &**account {
                Account::Open(writer) => Some((id.clone(), writer.clone())),
                Account::Kept { .. } | Account::Broken { .. } => None,
            })
            .collect();
        let stopped: Vec<Syncing> = {
            let mut syncs = lock(&self.syncs);
            let ending: Vec<AccountId> = syncs
                .iter()
                .filter(|(id, sync)| {
                    let keep = writers.contains_key(*id)
                        && !again.contains(*id)
                        && config
                            .accounts
                            .iter()
                            .any(|a| &a.id == *id && same_sync(a, &sync.settings));
                    !keep
                })
                .map(|(id, _)| id.clone())
                .collect();
            ending.iter().filter_map(|id| syncs.remove(id)).collect()
        };
        for sync in stopped {
            sync.stop().await;
        }
        if self.winding.load(Ordering::SeqCst) {
            return;
        }
        let mut syncs = lock(&self.syncs);
        for settings in &config.accounts {
            let Some(writer) = writers.get(&settings.id) else {
                continue;
            };
            if let Some(sync) = syncs.get(&settings.id) {
                // What hocus-owl owns is read when a record is sent.
                sync.follow(settings);
                continue;
            }
            let wire = lock(&self.wires)
                .entry(settings.id.clone())
                .or_default()
                .clone();
            let reports = self.reports_of(&settings.id);
            let sync = Syncing::start(
                &self.spawner,
                settings.clone(),
                writer.clone(),
                &self.network,
                wire,
                syncing::Told {
                    reports,
                    goa_found: self.goa_found.clone(),
                    moved: self.runs.clone(),
                },
            );
            syncs.insert(settings.id.clone(), sync);
        }
    }

    /// The account's channel of `sync` objects.
    fn reports_of(&self, id: &AccountId) -> watch::Sender<Option<SyncStatus>> {
        lock(&self.reports)
            .entry(id.clone())
            .or_insert_with(|| watch::channel(None).0)
            .clone()
    }

    /// What the process kept of an erased account: its last report and
    /// its wire's counts. An account added again with its id starts anew.
    pub(crate) fn forget(&self, id: &AccountId) {
        lock(&self.reports).remove(id);
        lock(&self.wires).remove(id);
    }

    /// What the account's connections sent; the same counts across its
    /// syncs.
    pub(crate) fn wire(&self, id: &AccountId) -> Wire {
        lock(&self.wires).entry(id.clone()).or_default().clone()
    }

    /// Tells the account's sync the user acted: started or resumed its
    /// copy, or signed in again.
    pub(crate) fn nudge(&self, id: &AccountId) {
        if let Some(sync) = lock(&self.syncs).get(id) {
            sync.nudge();
        }
    }

    /// The account's sync's state now, when it runs.
    pub(crate) fn running(&self, id: &AccountId) -> Option<syncing::Running> {
        lock(&self.syncs).get(id).map(Syncing::run)
    }

    /// A catch-up now for the account's sync; false when it has none.
    pub(crate) fn catch_up(&self, id: &AccountId) -> bool {
        lock(&self.syncs).get(id).map(Syncing::catch_up).is_some()
    }

    /// Asks the account's sync for `message` whole.
    pub(crate) fn want(
        &self,
        id: &AccountId,
        message: owl_types::LocalId,
    ) -> Option<tokio::sync::oneshot::Receiver<owl_sync::FetchedNow>> {
        lock(&self.syncs).get(id).map(|sync| sync.want(message))
    }

    /// The configuration's agents switch, and every account's status, for
    /// the report.
    pub(crate) async fn report_status(&self) -> (bool, StatusAnswer) {
        let on = read(&self.config).agents.on;
        (on, self.status().await)
    }

    /// The copy panel's pause or resume (copy.md section 7, choice 4).
    async fn copy(&self, id: &AccountId, action: CopyAction) -> Result<CopyAnswer, Problem> {
        let (writer, allowed) = self.writer(id)?;
        let name = allowed.name;
        let paused = action == CopyAction::Pause;
        match owl_sync::set_paused(&*writer, paused).await {
            Ok(()) => {}
            Err(owl_sync::CopyError::Gone) => return Err(stopping(&name)),
            Err(e) => {
                tracing::error!(account = %id, error = %e, "pausing or resuming the copy");
                return Err(Problem::new(
                    code::STORE_ERROR,
                    format!("{name}'s copy could not be paused or resumed: {e}."),
                ));
            }
        }
        self.nudge(id);
        tracing::info!(account = %id, paused, "copy paused or resumed");
        let lang = owl_words::Lang::English;
        let words = if paused {
            owl_words::status::paused_kept(lang, &name)
        } else {
            owl_words::status::resumes(lang, &name)
        };
        Ok(CopyAnswer { words })
    }

    /// Changes the configuration by `change`, writes it and takes it, one
    /// change at a time: the settings each request names, written by this
    /// process alone and applied at once (window-reading.md, section 9).
    /// The change starts from the file as it is now and is made in its
    /// text: a person's edits since the last reading are kept, and taken
    /// with it. A file that no longer reads is not written.
    pub(crate) async fn configure(
        self: &Arc<Self>,
        change: impl FnOnce(&mut Config) -> Result<(), Problem>,
    ) -> Result<Config, Problem> {
        let _one_change = self.configuring.lock().await;
        let problem = |e: String| {
            Problem::new(
                code::CONFIG,
                format!("The setting could not be written: {e}."),
            )
        };
        let base = self.config_now().await.map_err(problem)?;
        let mut config = base.clone();
        change(&mut config)?;
        let config = self.write_config(base, config).await.map_err(problem)?;
        self.take(config.clone()).await;
        Ok(config)
    }

    /// [`Daemon::configure`] for one account's settings: the account as
    /// it now is.
    pub(crate) async fn configure_account(
        self: &Arc<Self>,
        id: &AccountId,
        change: impl FnOnce(&mut owl_config::Account) -> Result<(), Problem>,
    ) -> Result<owl_config::Account, Problem> {
        let config = self
            .configure(
                |config| match config.accounts.iter_mut().find(|a| &a.id == id) {
                    Some(account) => change(account),
                    None => Err(no_such_account(id.as_str())),
                },
            )
            .await?;
        config
            .accounts
            .into_iter()
            .find(|a| &a.id == id)
            .ok_or_else(|| no_such_account(id.as_str()))
    }

    /// The file's configuration as it is now, off the event loop: what a
    /// change starts from. What went wrong, in words, for the caller's
    /// problem. Under `configuring`.
    pub(crate) async fn config_now(self: &Arc<Self>) -> Result<Config, String> {
        let daemon = Arc::clone(self);
        let read = tokio::task::spawn_blocking(move || lock(&daemon.file).current()).await;
        settled(read, "reading the configuration")
    }

    /// The change from `base` to `config` made in the file as it is now,
    /// off the event loop: the configuration the file then says. Under
    /// `configuring`.
    pub(crate) async fn write_config(
        self: &Arc<Self>,
        base: Config,
        config: Config,
    ) -> Result<Config, String> {
        let daemon = Arc::clone(self);
        let written =
            tokio::task::spawn_blocking(move || lock(&daemon.file).change(&base, config)).await;
        settled(written, "writing the configuration")
    }

    /// GNOME's id of an account as its sync found it, written to the
    /// configuration (copy.md section 5) unless it is there already.
    async fn goa_found(self: &Arc<Self>, found: GoaFound) {
        let GoaFound {
            account: id,
            goa_account,
        } = found;
        let there = read(&self.config)
            .accounts
            .iter()
            .any(|a| a.id == id && a.goa_account.as_ref() == Some(&goa_account));
        if there {
            return;
        }
        // The sync that found it goes on: the configuration taken with the
        // id does not start it again.
        if let Some(sync) = lock(&self.syncs).get_mut(&id) {
            sync.settings.goa_account = Some(goa_account.clone());
        }
        let written = self
            .configure_account(&id, |account| {
                account.goa_account = Some(goa_account.clone());
                Ok(())
            })
            .await;
        match written {
            Ok(_) => tracing::info!(
                account = %id,
                goa = goa_account,
                "GNOME's account id written to the configuration"
            ),
            Err(problem) => tracing::warn!(
                account = %id,
                goa = goa_account,
                error = problem.words,
                "GNOME's account id not written to the configuration"
            ),
        }
    }

    /// SIGHUP: the configuration read again; an invalid file leaves the
    /// last good configuration in use.
    pub async fn reload(self: &Arc<Self>) {
        let _one_change = self.configuring.lock().await;
        let daemon = Arc::clone(self);
        let read = tokio::task::spawn_blocking(move || {
            let mut file = daemon.file.lock().unwrap_or_else(|e| e.into_inner());
            let read = file.reload();
            (file.config().clone(), read)
        })
        .await;
        match read {
            Ok((config, Ok(()))) => {
                self.take(config).await;
                tracing::info!("configuration read again");
            }
            Ok((_, Err(e))) => tracing::error!(
                error = %e,
                "the configuration does not read: kept the last good one"
            ),
            Err(e) => tracing::error!(error = %e, "reading the configuration again"),
        }
    }

    /// Every sync ended without cutting what is in flight, by `deadline`
    /// (daily-use.md, sections 3.3 and 3.5); none starts again. The writers
    /// go on: reading, gestures and drafts are still recorded.
    pub async fn drain(&self, deadline: tokio::time::Instant) {
        self.winding.store(true, Ordering::SeqCst);
        let syncs: Vec<Syncing> = std::mem::take(&mut *lock(&self.syncs))
            .into_values()
            .collect();
        for sync in &syncs {
            sync.drain();
        }
        for sync in syncs {
            sync.drained(deadline).await;
        }
    }

    /// Waits until no sign-in attempt is held (window-reading.md, section
    /// 8): one lives in this process's memory, with its window's
    /// connection, until it is used or forgotten (30 minutes at most).
    pub async fn attempts_settled(&self) {
        if self.attempts.count() == 0 {
            return;
        }
        tracing::info!("a sign-in attempt is held: the upgrade waits for it");
        while self.attempts.count() > 0 {
            tokio::time::sleep(std::time::Duration::from_secs(1)).await;
        }
    }

    /// The new version, while the drain before it lasts.
    pub fn set_restarting(&self, version: &str) {
        *lock(&self.restarting) = Some(version.to_owned());
    }

    /// A client welcomed, kept for the events every one is told.
    fn joined(&self, peer: &Peer) {
        let mut clients = lock(&self.clients);
        clients.retain(|p| !p.is_gone());
        clients.push(peer.clone());
    }

    /// `event` to every client connected.
    pub fn tell_everyone(&self, event: &Event) {
        let mut clients = lock(&self.clients);
        clients.retain(|p| !p.is_gone());
        for peer in clients.iter() {
            peer.push(event.clone());
        }
    }

    /// Waits until no window is connected, `within` at most; whether they
    /// all left.
    pub async fn windows_left(&self, within: std::time::Duration) -> bool {
        let deadline = tokio::time::Instant::now() + within;
        loop {
            let windows = {
                let mut clients = lock(&self.clients);
                clients.retain(|p| !p.is_gone());
                clients
                    .iter()
                    .filter(|p| p.hello().origin() == Origin::Window)
                    .count()
            };
            if windows == 0 {
                return true;
            }
            if tokio::time::Instant::now() >= deadline {
                return false;
            }
            tokio::time::sleep(std::time::Duration::from_millis(20)).await;
        }
    }

    /// Every sync stopped, then every writer, the jobs already sent done.
    pub async fn stop(&self) {
        let syncs: Vec<Syncing> = std::mem::take(&mut *lock(&self.syncs))
            .into_values()
            .collect();
        for sync in syncs {
            sync.stop().await;
        }
        let accounts: Vec<Arc<Account>> = write(&self.accounts).values().cloned().collect();
        for account in accounts {
            if let Account::Open(writer) = &*account {
                writer.stop().await;
            }
        }
    }

    /// He looked: a window is shown and focused, on any account. Every
    /// account's new mail stops being new now, and each store keeps when
    /// (daily-use.md, section 7.2).
    pub(crate) fn look(&self) {
        self.looked.send_replace(Some(self.looking()));
    }

    /// He is looking, a window still focused: the same as [`Daemon::look`]
    /// without waking the tray again, which reads this as it reads the
    /// stores.
    pub(crate) fn still_looking(&self) {
        let at = self.looking();
        self.looked.send_if_modified(|looked| {
            *looked = Some(at);
            false
        });
    }

    /// Now, told to every writer: when he looked, in milliseconds since
    /// the epoch.
    fn looking(&self) -> i64 {
        let at = owl_types::wall::millis();
        for writer in self.writers() {
            writer.looked(at);
        }
        at
    }

    /// The writers of the accounts whose store is open.
    pub fn writers(&self) -> Vec<Arc<Writer>> {
        read(&self.accounts)
            .values()
            .filter_map(|account| match &**account {
                Account::Open(writer) => Some(writer.clone()),
                Account::Kept { .. } | Account::Broken { .. } => None,
            })
            .collect()
    }

    /// Who an account's mail is for, and its server, as its facts need
    /// them; `None` once it left the configuration.
    pub(crate) fn facts_account(&self, id: &AccountId) -> Option<owl_facts::Account> {
        read(&self.config)
            .accounts
            .iter()
            .find(|a| &a.id == id)
            .map(owl_sync::facts_account)
    }

    pub fn account_count(&self) -> usize {
        read(&self.accounts).len()
    }

    fn account(&self, id: &AccountId) -> Result<(Arc<Account>, Allowed), Problem> {
        let allowed = self.allowed(id);
        let account = read(&self.accounts).get(id).cloned();
        match (allowed, account) {
            (Some(allowed), Some(account)) => Ok((account, allowed)),
            _ => Err(no_such_account(&id.to_string())),
        }
    }

    /// The account a reading request names, by its id: its settings and
    /// its store's folder; or why it cannot be read, in words that list
    /// the accounts.
    pub(crate) fn readable(
        &self,
        id: &str,
    ) -> Result<(owl_config::Account, PathBuf, bool), Problem> {
        let config = read(&self.config);
        let accounts = read(&self.accounts);
        let settings = config.accounts.iter().find(|a| a.id.as_str() == id);
        match settings.and_then(|s| accounts.get(&s.id).map(|a| (s, a))) {
            Some((settings, account)) => match &**account {
                Account::Open(_) | Account::Kept { .. } => {
                    Ok((settings.clone(), account.dir().to_owned(), config.agents.on))
                }
                Account::Broken { words, .. } => Err(Problem::new(
                    code::ACCOUNT_ERROR,
                    format!("{} cannot be read: {words}", settings.name),
                )),
            },
            None => {
                let list: Vec<String> = config
                    .accounts
                    .iter()
                    .map(|a| format!("{} ({})", a.name, a.id))
                    .collect();
                Err(Problem::new(
                    code::NO_SUCH_ACCOUNT,
                    format!(
                        "There is no account \"{id}\". Accounts: {}.",
                        if list.is_empty() {
                            "none yet".to_owned()
                        } else {
                            list.join(", ")
                        }
                    ),
                ))
            }
        }
    }

    /// Every account of the configuration, in its order, with its store's
    /// folder when it is open, or why not; and whether agents are on.
    pub(crate) fn every_account(&self) -> (Vec<Listed>, bool) {
        let config = read(&self.config);
        let accounts = read(&self.accounts);
        let list = config
            .accounts
            .iter()
            .filter_map(|settings| {
                let found = match &**accounts.get(&settings.id)? {
                    account @ (Account::Open(_) | Account::Kept { .. }) => {
                        Ok(account.dir().to_owned())
                    }
                    Account::Broken { words, .. } => Err(words.clone()),
                };
                Some((settings.clone(), found))
            })
            .collect();
        (list, config.agents.on)
    }

    /// "Apparence": the window's light or dark, as the configuration
    /// says it now.
    pub(crate) fn appearance(&self) -> Appearance {
        read(&self.config).window.appearance
    }

    /// The account's last `sync` object: how complete its copy is.
    pub(crate) fn last_sync(&self, id: &AccountId) -> Option<SyncStatus> {
        self.reports_of(id).borrow().clone()
    }

    /// What the account's settings allow agents now; `None` once it left
    /// the configuration.
    fn allowed(&self, id: &AccountId) -> Option<Allowed> {
        let config = read(&self.config);
        let settings = config.accounts.iter().find(|a| &a.id == id)?;
        Some(Allowed {
            name: settings.name.clone(),
            agents_on: config.agents.on,
            agents_do: settings.agents_do,
            agents_read: owl_sync::apart::audience(Origin::Mcp, settings),
        })
    }

    /// The account's settings as a gesture's job reads them when it
    /// writes: the configuration then, so the kill switch wins over a
    /// request made before it. An account gone meanwhile, or a daemon
    /// stopping, lets agents do nothing.
    pub(crate) fn settings(self: &Arc<Self>, id: &AccountId, asked: Allowed) -> Settings {
        let daemon = Arc::downgrade(self);
        let id = id.clone();
        Box::new(move || {
            daemon
                .upgrade()
                .and_then(|d| d.allowed(&id))
                .unwrap_or_else(|| Allowed {
                    agents_on: false,
                    ..asked.clone()
                })
        })
    }

    /// The account's writer, or why it takes no request.
    pub(crate) fn writer(&self, id: &AccountId) -> Result<(Arc<Writer>, Allowed), Problem> {
        let (account, allowed) = self.account(id)?;
        match &*account {
            Account::Open(writer) => Ok((writer.clone(), allowed)),
            Account::Kept { .. } => Err(Problem::new(
                code::KEPT,
                format!(
                    "{} is a kept copy: it is read-only, and never connected. Reconnect the \
                     account to change it.",
                    allowed.name
                ),
            )),
            Account::Broken { words, .. } => Err(Problem::new(
                code::ACCOUNT_ERROR,
                format!("{} cannot be used: {words}", allowed.name),
            )),
        }
    }

    async fn status(&self) -> StatusAnswer {
        let listed: Vec<owl_config::Account> = read(&self.config).accounts.clone();
        let mut accounts = Vec::new();
        for settings in listed {
            let (id, name) = (settings.id.clone(), settings.name.clone());
            let Some(account) = read(&self.accounts).get(&id).cloned() else {
                // Added by a reload still opening it.
                continue;
            };
            let dir = account.dir().to_owned();
            let size = tokio::task::spawn_blocking(move || size_on_disk(&dir))
                .await
                .ok()
                .and_then(Result::ok)
                .unwrap_or(0);
            let (state, words, messages) = match &*account {
                Account::Broken { words, .. } => ("error", Some(capital(words)), 0),
                Account::Kept { dir } => {
                    let (dir, id) = (dir.clone(), id.clone());
                    let messages = tokio::task::spawn_blocking(move || {
                        owl_store::Reader::open(&dir, &id).map(|r| r.count())
                    })
                    .await;
                    let messages = match messages {
                        Ok(Ok(Ok(n))) => n,
                        _ => 0,
                    };
                    (
                        "kept",
                        Some(format!(
                            "{name}'s copy is kept: read-only, never connected."
                        )),
                        messages,
                    )
                }
                Account::Open(writer) => match writer.status().await {
                    Err(Stopped) => ("stopping", None, 0),
                    Ok(shape) => {
                        let messages = shape.messages.unwrap_or_else(|e| {
                            tracing::error!(account = %id, error = %e, "counting messages");
                            0
                        });
                        match shape.state {
                            StoreState::Writing => ("ready", None, messages),
                            StoreState::Paused(pause) => {
                                ("paused", Some(paused_words(pause).to_owned()), messages)
                            }
                        }
                    }
                },
            };
            let sync = match &*account {
                Account::Open(writer) => {
                    let run = lock(&self.syncs).get(&id).map(Syncing::run);
                    match run {
                        Some(run) => {
                            syncing::sync_status(writer, &run, &settings, &self.wire(&id)).await
                        }
                        None => None,
                    }
                }
                Account::Kept { .. } | Account::Broken { .. } => None,
            };
            let counts = self.wire(&id).counts();
            let pruned = self.prunes.of(&id);
            accounts.push(AccountStatus {
                id,
                name,
                state: state.to_owned(),
                words,
                messages,
                size,
                address: Some(settings.address.clone()),
                sync,
                wire: Some(WireStatus {
                    sent: counts.sent,
                    refused: counts.refused,
                    received: counts.received,
                }),
                pruned,
            });
        }
        StatusAnswer {
            accounts,
            reader_refused: *lock(&self.reader_refused),
            notifications: Some(self.notifications.status()),
            version: Some(owl_link::version().to_owned()),
            program: self.about.program.clone(),
            service: self.about.service.then(|| "systemd".to_owned()),
            restarting: lock(&self.restarting).clone(),
        }
    }
}

/// Whether two settings of an account sync it the same way: its agents'
/// rights and its colour are not the sync's.
/// Writes the GNOME's ids the syncs found, one after the other, while the
/// process is there.
async fn keep_goa_ids(daemon: Weak<Daemon>, mut found: mpsc::UnboundedReceiver<GoaFound>) {
    while let Some(found) = found.recv().await {
        let Some(daemon) = daemon.upgrade() else {
            return;
        };
        daemon.goa_found(found).await;
    }
}

/// A configuration file's work, done on a blocking thread: logged when it
/// failed, and said in words for the caller's problem.
fn settled<T>(
    done: Result<Result<T, ConfigError>, tokio::task::JoinError>,
    doing: &str,
) -> Result<T, String> {
    match done {
        Ok(Ok(done)) => Ok(done),
        Ok(Err(e @ ConfigError::Invalid { .. })) => {
            tracing::error!(
                error = %e,
                "{doing}: the file does not read, so it is not written; kept the last good one"
            );
            Err(format!(
                "{e}. The file is left as it is, and the last good configuration stays in use"
            ))
        }
        Ok(Err(e)) => {
            tracing::error!(error = %e, "{doing}");
            Err(e.to_string())
        }
        Err(e) => {
            tracing::error!(error = %e, "{doing}: its thread ended badly");
            Err(e.to_string())
        }
    }
}

fn same_sync(a: &owl_config::Account, b: &owl_config::Account) -> bool {
    a.id == b.id
        && a.name == b.name
        && a.address == b.address
        && a.presence == b.presence
        && a.provider == b.provider
        && a.sign_in == b.sign_in
        && a.goa_account == b.goa_account
        && a.daily_budget_mb == b.daily_budget_mb
        && a.imap == b.imap
        && a.smtp == b.smtp
        && a.smtp_tls == b.smtp_tls
        && a.user == b.user
}

pub(crate) fn paused_words(pause: Pause) -> &'static str {
    let words = match pause {
        Pause::DiskFull => owl_words::status::DISK_FULL,
        Pause::DiskError => owl_words::status::DISK_ERROR,
    };
    words.get(owl_words::Lang::English)
}

impl Daemon {
    /// Each agent's pace, across every account: a draft's job takes from
    /// it as a gesture's does.
    pub(crate) fn pace(&self) -> Arc<Mutex<Pace>> {
        Arc::clone(&self.pace)
    }
}

pub(crate) fn who(peer: &Peer) -> Who {
    let hello = peer.hello();
    Who {
        actor: match hello.agent() {
            Some(agent) => Actor::Agent(agent.clone()),
            None => Actor::User,
        },
        origin: hello.origin(),
    }
}

/// The user's alone: an agent asking is refused with `words`.
pub(crate) fn only_the_user(peer: &Peer, words: &str) -> Result<(), Problem> {
    if peer.hello().origin() == Origin::Mcp {
        return Err(Problem::new(code::NOT_ALLOWED, words));
    }
    Ok(())
}

pub(crate) fn no_such_account(id: &str) -> Problem {
    Problem::new(
        code::NO_SUCH_ACCOUNT,
        format!("There is no account \"{id}\" in Hocus Owl."),
    )
}

pub(crate) fn stopping(name: &str) -> Problem {
    Problem::new(
        code::STOPPING,
        format!("{name} takes no change now: the background process is stopping."),
    )
}

pub(crate) fn gesture_problem(name: &str, error: GestureError) -> Problem {
    match error {
        GestureError::Refused(refusal) => Problem::new(refusal.code(), refusal.to_string()),
        GestureError::Store(e) => Problem::new(
            code::STORE_ERROR,
            format!("{name}: the change could not be written: {e}."),
        ),
    }
}

/// The link's handler, over the shared state.
pub struct Link(pub Arc<Daemon>);

impl Handler for Link {
    async fn welcome(&self, _hello: &Hello) -> Result<Vec<StoreAt>, Problem> {
        Ok(read(&self.0.accounts)
            .iter()
            .map(|(id, account)| StoreAt {
                id: id.clone(),
                store: account.dir().join(owl_store::DATABASE),
            })
            .collect())
    }

    fn joined(&self, peer: &Peer) {
        self.0.joined(peer);
        self.0.windows.joined(peer);
        crate::drafts::watch(&self.0, peer);
    }

    async fn request(&self, peer: &Peer, request: Request) -> Result<Value, Problem> {
        let daemon = &self.0;
        match request {
            Request::Status => answer(daemon.status().await),
            Request::Gesture { account, gesture } => {
                gestures::gesture(daemon, peer, &account, gesture).await
            }
            Request::Opened {
                account,
                conversation,
                spam,
            } => gestures::opened(daemon, peer, &account, conversation, spam).await,
            Request::Undo { account } => gestures::undo(daemon, peer, &account).await,
            Request::Retry { account, record } => {
                gestures::retry(daemon, peer, &account, record).await
            }
            Request::Drop { account, record } => {
                gestures::drop_refused(daemon, peer, &account, record).await
            }
            Request::Subscribe { account: id, after } => {
                let (writer, _) = daemon.writer(&id)?;
                let feed = writer.feed();
                let now = feed.borrow().seq;
                let reports = daemon.reports_of(&id).subscribe();
                let followed = Followed {
                    feed,
                    reports,
                    events: writer.events(),
                };
                tokio::spawn(follow(peer.clone(), id, after, followed));
                answer(SubscribeAnswer { seq: now })
            }
            Request::Check { account } => {
                let (writer, allowed) = daemon.writer(&account)?;
                match writer.check().await {
                    Err(Stopped) => Err(stopping(&allowed.name)),
                    Ok(Ok(checked)) => answer(CheckAnswer {
                        messages: checked.messages,
                        good_files: checked.good_blobs,
                        altered_files: checked.altered_blobs,
                        damaged: checked.damaged,
                    }),
                    Ok(Err(e)) => Err(Problem::new(
                        code::STORE_ERROR,
                        format!("{}: the check could not finish: {e}.", allowed.name),
                    )),
                }
            }
            Request::AddAccount(AddAccount::Direct {
                name,
                address,
                sign_in,
                presence,
                app_password,
            }) => {
                only_the_user(
                    peer,
                    "Agents cannot add an account: the user does, in Hocus Owl's window.",
                )?;
                let signing = Signing {
                    address,
                    sign_in,
                    goa_account: None,
                    server: None,
                    app_password,
                    smtp: None,
                    smtp_tls: None,
                    user: None,
                };
                let chosen = Chosen {
                    name,
                    colour: None,
                    presence,
                };
                answer(daemon.add_directly(signing, chosen).await?)
            }
            Request::AddAccount(AddAccount::Attempt {
                attempt,
                name,
                colour,
                presence,
            }) => answer(
                attempts::add_from_attempt(daemon, peer, attempt, name, colour, presence).await?,
            ),
            Request::TrySignIn {
                address,
                sign_in,
                goa_account,
                server,
                app_password,
                smtp,
                smtp_tls,
                user,
            } => {
                let trying = attempts::Trying {
                    address,
                    sign_in,
                    goa_account,
                    server,
                    app_password,
                    smtp,
                    smtp_tls,
                    user,
                };
                answer(attempts::try_sign_in(daemon, peer, trying).await?)
            }
            Request::ForgetAttempt { attempt } => answer(attempts::forget(daemon, peer, attempt)?),
            Request::FindServer { address } => {
                only_the_user(peer, "Agents do not add accounts.")?;
                answer(crate::finding::find_server(&daemon.network, &address).await?)
            }
            Request::DesktopAccounts => crate::desktop::desktop_accounts(daemon, peer).await,
            Request::SetAccount {
                account,
                name,
                colour,
                presence,
                set_apart_secrets,
                set_apart_confidential,
                agents_do,
                archive_folder,
                display_name,
                signature,
                imap,
                smtp,
                smtp_tls,
                user,
                addresses,
            } => {
                let change = settings::Change {
                    name,
                    colour,
                    presence,
                    set_apart_secrets,
                    set_apart_confidential,
                    agents_do,
                    archive_folder,
                    display_name,
                    signature,
                    servers: crate::servers::Servers {
                        imap,
                        smtp,
                        smtp_tls,
                        user,
                    },
                    addresses,
                };
                settings::set_account(daemon, peer, &account, change).await
            }
            Request::SetApartSenders { account, senders } => {
                settings::set_apart_senders(daemon, peer, &account, senders).await
            }
            Request::SetAgents { on } => settings::set_agents(daemon, peer, on).await,
            Request::SetAppearance { appearance } => {
                settings::set_appearance(daemon, peer, appearance).await
            }
            Request::AllowImages {
                account,
                message,
                on,
            } => settings::allow_images(daemon, peer, &account, message, on).await,
            Request::Reconnect {
                account,
                app_password,
            } => crate::adding::reconnect(daemon, peer, &account, app_password).await,
            Request::RemoveAccount { account, keep } => {
                crate::removing::remove_account(daemon, peer, &account, keep).await
            }
            Request::EraseCopy { account } => {
                crate::removing::erase_copy(daemon, peer, &account).await
            }
            Request::CatchUp { account } => crate::now::catch_up(daemon, peer, &account).await,
            Request::FetchNow { account, message } => {
                crate::now::fetch_now(daemon, peer, &account, message).await
            }
            Request::ShowWindow { account, mailto } => {
                only_the_user(peer, "Agents cannot show Hocus Owl's window.")?;
                let showing = Showing {
                    account,
                    mailto,
                    ..Showing::default()
                };
                let shown = match daemon.windows.show(showing) {
                    Shown::Told => ShowAnswer::Told,
                    Shown::Started => ShowAnswer::Started,
                    Shown::Starting => ShowAnswer::Starting,
                    Shown::Nothing => ShowAnswer::Nothing,
                };
                answer(shown)
            }
            Request::WindowState { focused, account } => {
                if peer.hello().origin() != Origin::Window {
                    return Err(Problem::new(
                        code::NOT_ALLOWED,
                        "Only Hocus Owl's window says where it is.",
                    ));
                }
                if focused {
                    daemon.look();
                }
                if let Some(account) = daemon.windows.set_state(peer, focused, account) {
                    daemon.notifications.looked(account);
                }
                answer(owl_link::DoneAnswer {
                    words: "Noted.".to_owned(),
                })
            }
            Request::Report => crate::diagnosis::report(daemon, peer).await,
            Request::Damaged { account, message } => {
                crate::diagnosis::damaged(daemon, peer, &account, message).await
            }
            Request::ReaderRefused { errno } => {
                crate::diagnosis::reader_refused(daemon, peer, errno)
            }
            Request::StartCopy { account } => answer(daemon.start_copy(&account).await?),
            Request::Copy { account, action } => answer(daemon.copy(&account, action).await?),
            Request::SetApart {
                account,
                conversation,
                on,
            } => answer(daemon.set_apart(peer, &account, &conversation, on).await?),
            Request::SetApartList { account, cursor } => {
                answer(daemon.set_apart_list(peer, &account, cursor).await?)
            }
            Request::SetAgentsRights { account, read } => {
                crate::rights::set_agents_rights(daemon, peer, &account, read).await
            }
            Request::DraftOpen {
                account,
                mode,
                conversation,
                message,
                draft,
                mailto,
            } => {
                let opening = crate::drafts::Opening {
                    mode,
                    conversation,
                    message,
                    draft,
                    mailto,
                };
                crate::drafts::draft_open(daemon, peer, &account, opening).await
            }
            Request::DraftSave {
                account,
                draft,
                fields,
            } => crate::drafts::draft_save(daemon, peer, &account, draft, fields).await,
            Request::DraftFrom {
                account,
                draft,
                from,
            } => crate::drafts::draft_from(daemon, peer, &account, draft, from).await,
            Request::DraftAttach {
                account,
                draft,
                path,
            } => crate::drafts::draft_attach(daemon, peer, &account, draft, path).await,
            Request::DraftDetach {
                account,
                draft,
                attachment,
            } => crate::drafts::draft_detach(daemon, peer, &account, draft, attachment).await,
            Request::DraftClose { account, draft } => {
                crate::drafts::draft_close(daemon, peer, &account, draft).await
            }
            Request::DraftDiscard { account, draft } => {
                crate::drafts::draft_discard(daemon, peer, &account, draft).await
            }
            Request::DraftChoose {
                account,
                draft,
                choice,
            } => crate::drafts::draft_choose(daemon, peer, &account, draft, choice).await,
            Request::DraftAttachBytes {
                account,
                name,
                mime_type,
                staged,
                piece,
                last,
            } => {
                let piece = crate::drafts::Piece {
                    name,
                    mime_type,
                    staged,
                    piece,
                    last,
                };
                crate::drafts::draft_attach_bytes(daemon, peer, &account, piece).await
            }
            Request::FindGmailSignature {
                account,
                address,
                skip,
            } => {
                crate::signatures::find_gmail_signature(daemon, peer, &account, address, skip).await
            }
            Request::SignatureBytes {
                account,
                staged,
                piece,
                last,
            } => {
                crate::signatures::signature_bytes(daemon, peer, &account, staged, piece, last)
                    .await
            }
            Request::SetSignature {
                account,
                address,
                html,
                html_staged,
                images,
            } => {
                crate::signatures::set_signature(
                    daemon,
                    peer,
                    &account,
                    address,
                    html,
                    html_staged,
                    images,
                )
                .await
            }
            Request::CreateDraft {
                account,
                conversation,
                reply_all,
                to,
                cc,
                subject,
                text,
                attachments,
            } => {
                let asked = crate::drafts::Creating {
                    conversation,
                    reply_all,
                    to,
                    cc,
                    subject,
                    text,
                    attachments,
                };
                crate::drafts::create_draft(daemon, peer, &account, asked).await
            }
            Request::UpdateDraft {
                account,
                draft,
                to,
                cc,
                subject,
                text,
                attachments,
            } => {
                let asked = crate::drafts::Updating {
                    draft,
                    to,
                    cc,
                    subject,
                    text,
                    attachments,
                };
                crate::drafts::update_draft(daemon, peer, &account, asked).await
            }
            Request::Send { account, draft } => {
                crate::drafts::send(daemon, peer, &account, draft).await
            }
            Request::Outbox {
                account,
                entry,
                action,
            } => crate::drafts::outbox(daemon, peer, &account, entry, action).await,
            request => crate::reading::read(daemon, peer, request).await,
        }
    }
}

/// What a subscriber follows of an account.
struct Followed {
    feed: watch::Receiver<Feed>,
    reports: watch::Receiver<Option<SyncStatus>>,
    /// The store's `gesture`, `draft` and `outbox` events.
    events: broadcast::Receiver<Event>,
}

/// While a copy runs, what it alone changed is told with its sync report,
/// once a second (the reporter's pace), or after so long if no report
/// comes (smoothness.md, section 1.3).
const COPY_PACE: Duration = Duration::from_secs(2);
/// How often the count of `changed` sent is logged.
const CHANGED_COUNTED: Duration = Duration::from_secs(60);

/// Pushes `changed` to `peer` each time the account's change feed moves
/// past what it was told, with what moved since; `sync` each time the
/// account's sync changes (its reporter keeps those to one a second); and
/// each `gesture`, `draft` and `outbox` event, until it leaves or the
/// writer stops. Changes close together make one event: the reader reads
/// the feed from its last `seq` anyway. While the copy lists headers,
/// what it changed waits for the next sync report (at most
/// [`COPY_PACE`]); while it brings bodies (its `Recent` and `Rest`
/// phases), what changes only content does. A new mail, a gesture, an
/// undo never wait.
async fn follow(peer: Peer, account: AccountId, after: i64, followed: Followed) {
    let Followed {
        mut feed,
        mut reports,
        mut events,
    } = followed;
    let mut told = after;
    let mut paced = Paced::default();
    // The account's sync as it is now, then as it changes.
    let mut due = true;
    let mut reporting = true;
    let mut gesturing = true;
    loop {
        let now = *feed.borrow_and_update();
        let mut held = None;
        // A paced change goes with the sync report: the window draws
        // once for both, not once for each.
        let reporting_now = due && reports.borrow().is_some();
        if now.seq > told {
            let kinds = now.since(told);
            match paced.held(kinds, now.prompt_since(told), copy_phase(&reports)) {
                Some(until) if !reporting_now => held = Some(until),
                _ => {
                    if peer.push(Event::Changed {
                        account: account.clone(),
                        seq: now.seq,
                        kinds,
                    }) {
                        told = now.seq;
                        paced.sent(&account);
                    } else if peer.is_gone() {
                        return;
                    }
                    // Otherwise its outbox is full: the next change tells it again.
                }
            }
        }
        if due {
            due = false;
            let sync = reports.borrow_and_update().clone();
            if let Some(sync) = sync
                && !peer.push(Event::Sync {
                    account: account.clone(),
                    sync: Box::new(sync),
                })
                && peer.is_gone()
            {
                return;
            }
        }
        let pace = async {
            match held {
                Some(until) => tokio::time::sleep_until(until).await,
                None => std::future::pending().await,
            }
        };
        tokio::select! {
            changed = feed.changed() => if changed.is_err() { return },
            () = pace => {}
            changed = reports.changed(), if reporting => match changed {
                Ok(()) => due = true,
                Err(_) => reporting = false,
            },
            event = events.recv(), if gesturing => match event {
                Ok(event) => {
                    if !peer.push(event) && peer.is_gone() {
                        return;
                    }
                }
                Err(broadcast::error::RecvError::Lagged(missed)) => {
                    tracing::warn!(account = %account, missed, "a subscriber missed the store's events");
                }
                Err(broadcast::error::RecvError::Closed) => gesturing = false,
            },
        }
    }
}

/// Where the account's copy is, as its sync last said.
fn copy_phase(reports: &watch::Receiver<Option<SyncStatus>>) -> Option<Phase> {
    reports.borrow().as_ref().map(|sync| sync.copy.phase)
}

/// A subscriber's `changed`, paced: when the last went, and how many
/// went since the count was last logged.
#[derive(Default)]
struct Paced {
    last: Option<tokio::time::Instant>,
    counted_from: Option<tokio::time::Instant>,
    sent: u32,
}

impl Paced {
    /// Until when a change of `kinds` waits; `None`: it goes now. While
    /// the copy lists headers, the rows it adds would reread the list 300
    /// times a second; while it brings bodies, it adds content only.
    fn held(
        &self,
        kinds: Kinds,
        prompt: bool,
        copy: Option<Phase>,
    ) -> Option<tokio::time::Instant> {
        let paced = match copy {
            Some(Phase::Headers) => true,
            Some(Phase::Recent | Phase::Rest) => kinds.content_only(),
            Some(Phase::NotStarted | Phase::Done) | None => false,
        };
        if prompt || !paced {
            return None;
        }
        let until = self.last? + COPY_PACE;
        (until > tokio::time::Instant::now()).then_some(until)
    }

    fn sent(&mut self, account: &AccountId) {
        let now = tokio::time::Instant::now();
        self.last = Some(now);
        self.sent += 1;
        let from = *self.counted_from.get_or_insert(now);
        if now.duration_since(from) >= CHANGED_COUNTED {
            tracing::debug!(account = %account, sent = self.sent, "changed sent in the last minute");
            self.counted_from = Some(now);
            self.sent = 0;
        }
    }
}

pub(crate) fn answer(value: impl Serialize) -> Result<Value, Problem> {
    serde_json::to_value(value).map_err(|e| {
        tracing::error!(error = %e, "writing an answer");
        Problem::new(code::STORE_ERROR, "The answer could not be written.")
    })
}

fn capital(words: &str) -> String {
    let mut chars = words.chars();
    match chars.next() {
        Some(first) => first.to_uppercase().chain(chars).collect(),
        None => String::new(),
    }
}

pub(crate) fn read<T>(lock: &RwLock<T>) -> std::sync::RwLockReadGuard<'_, T> {
    // Nothing panics while holding these locks; a poisoned one still holds
    // good data.
    lock.read().unwrap_or_else(|e| e.into_inner())
}

fn write<T>(lock: &RwLock<T>) -> std::sync::RwLockWriteGuard<'_, T> {
    lock.write().unwrap_or_else(|e| e.into_inner())
}

pub(crate) fn lock<T>(mutex: &Mutex<T>) -> std::sync::MutexGuard<'_, T> {
    mutex.lock().unwrap_or_else(|e| e.into_inner())
}

/// Now, in seconds since the epoch, UTC: for what people read and what
/// the stores keep, never for a timeout.
pub(crate) use owl_types::wall::secs as wall_now;
