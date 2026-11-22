//! The background process's state: the configuration, each account with
//! its writer or its error and its sync, and the link's [`Handler`], which
//! turns requests into the writers' jobs. The logic of a gesture, an undo
//! or a check is the store's, the copy's owl-sync's; this only routes and
//! words.

use std::collections::BTreeMap;
use std::path::PathBuf;
use std::sync::{Arc, Mutex, RwLock};

use owl_config::{Config, ConfigFile, Paths};
use owl_imap::Wire;
use owl_link::{
    AccountStatus, CheckAnswer, CopyAction, CopyAnswer, Event, GestureAnswer, Handler, Hello, Peer,
    Problem, Request, StatusAnswer, StoreAt, SubscribeAnswer, SyncStatus, UndoAnswer, WireStatus,
};
use owl_store::{GestureError, Pace, Pause, StoreState, Who};
use owl_types::{AccountId, Actor, Origin};
use serde::Serialize;
use serde_json::Value;
use tokio::sync::watch;

use crate::adding::{Network, NewAccount};
use crate::code;
use crate::reading::Reading;
use crate::syncing::{self, Spawner, Syncing};
use crate::windows::Windows;
use crate::writer::{Allowed, Opening, Stopped, Writer, size_on_disk};

/// An account's settings, and its store's folder or why it is not open.
pub(crate) type Listed = (owl_config::Account, Result<PathBuf, String>);

/// One account: its writer, or why its store would not open.
#[derive(Debug)]
enum Account {
    Open(Arc<Writer>),
    Broken { dir: PathBuf, words: String },
}

impl Account {
    fn dir(&self) -> &std::path::Path {
        match self {
            Account::Open(writer) => writer.dir(),
            Account::Broken { dir, .. } => dir,
        }
    }
}

#[derive(Debug)]
pub struct Daemon {
    pub(crate) paths: Paths,
    file: Mutex<ConfigFile>,
    /// The last good configuration, for the requests.
    pub(crate) config: RwLock<Config>,
    accounts: RwLock<BTreeMap<AccountId, Arc<Account>>>,
    /// Each agent's pace, across every account.
    pace: Arc<Mutex<Pace>>,
    /// Told when any store changes, or the accounts do: the attachments'
    /// queue and the tray follow it.
    pub(crate) wake: watch::Sender<()>,
    /// The windows connected, to show one when asked.
    pub(crate) windows: Windows,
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
    spawner: Spawner,
    /// What the reading requests keep: each agent's pace, the last
    /// attachments' texts.
    pub(crate) reading: Reading,
    /// One attachments' worker at a time, the queue's or a reader's.
    pub(crate) worker: tokio::sync::Mutex<()>,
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
    ) -> Arc<Daemon> {
        let config = file.config().clone();
        let daemon = Arc::new(Daemon {
            paths,
            file: Mutex::new(file),
            config: RwLock::new(Config::default()),
            accounts: RwLock::default(),
            pace: Arc::default(),
            wake: watch::Sender::new(()),
            windows,
            network,
            configuring: tokio::sync::Mutex::new(()),
            syncs: Mutex::default(),
            wires: Mutex::default(),
            reports: Mutex::default(),
            spawner,
            reading: Reading::default(),
            worker: tokio::sync::Mutex::new(()),
        });
        daemon.take(config).await;
        daemon
    }

    /// Takes `config`: opens the stores of accounts new to it, stops the
    /// writers of accounts gone from it (their stores stay on disk), and
    /// starts or restarts each account's sync whose settings changed.
    /// Called under `configuring`, but at start.
    pub(crate) async fn take(&self, config: Config) {
        let (new, gone): (Vec<AccountId>, Vec<Arc<Account>>) = {
            let mut accounts = write(&self.accounts);
            let new = config
                .accounts
                .iter()
                .map(|a| a.id.clone())
                .filter(|id| !accounts.contains_key(id))
                .collect();
            let gone_ids: Vec<AccountId> = accounts
                .keys()
                .filter(|id| !config.accounts.iter().any(|a| &a.id == *id))
                .cloned()
                .collect();
            let gone = gone_ids
                .iter()
                .filter_map(|id| accounts.remove(id))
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
            .map(|id| {
                let dir = self.paths.store_dir(&id);
                let opening = Writer::start(&id, &dir, self.pace.clone(), self.wake.clone());
                (id, dir, opening)
            })
            .collect();
        for (id, dir, opening) in opening {
            let account = match opening.ready().await {
                Ok(writer) => {
                    tracing::info!(account = %id, "store open");
                    Account::Open(Arc::new(writer))
                }
                Err(words) => Account::Broken { dir, words },
            };
            write(&self.accounts).insert(id, Arc::new(account));
        }
        self.resync(&config, &[]).await;
        self.wake.send_replace(());
    }

    /// Each open account of `config` gets a sync with its settings: one
    /// whose settings changed, or named in `again`, is started again.
    /// Syncs of accounts gone or broken are stopped.
    async fn resync(&self, config: &Config, again: &[AccountId]) {
        let writers: BTreeMap<AccountId, Arc<Writer>> = read(&self.accounts)
            .iter()
            .filter_map(|(id, account)| match &**account {
                Account::Open(writer) => Some((id.clone(), writer.clone())),
                Account::Broken { .. } => None,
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
        let mut syncs = lock(&self.syncs);
        for settings in &config.accounts {
            let Some(writer) = writers.get(&settings.id) else {
                continue;
            };
            if syncs.contains_key(&settings.id) {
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
                reports,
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

    /// Writes `config` in place of the file, off the event loop; what went
    /// wrong, in words, for the caller's problem. Under `configuring`.
    pub(crate) async fn save_config(self: &Arc<Self>, config: Config) -> Result<(), String> {
        let daemon = Arc::clone(self);
        match tokio::task::spawn_blocking(move || lock(&daemon.file).save(config)).await {
            Ok(Ok(())) => Ok(()),
            Ok(Err(e)) => {
                tracing::error!(error = %e, "writing the configuration");
                Err(e.to_string())
            }
            Err(e) => {
                tracing::error!(error = %e, "writing the configuration: its thread ended badly");
                Err(e.to_string())
            }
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

    /// The writers of the accounts whose store is open.
    pub fn writers(&self) -> Vec<Arc<Writer>> {
        read(&self.accounts)
            .values()
            .filter_map(|account| match &**account {
                Account::Open(writer) => Some(writer.clone()),
                Account::Broken { .. } => None,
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
        let config = read(&self.config);
        let settings = config.accounts.iter().find(|a| &a.id == id);
        let account = read(&self.accounts).get(id).cloned();
        match (settings, account) {
            (Some(settings), Some(account)) => Ok((
                account,
                Allowed {
                    name: settings.name.clone(),
                    agents_on: config.agents.on,
                    agents_do: settings.agents_do,
                },
            )),
            _ => Err(Problem::new(
                code::NO_SUCH_ACCOUNT,
                format!("There is no account \"{id}\" in hocus-owl."),
            )),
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
                Account::Open(writer) => {
                    Ok((settings.clone(), writer.dir().to_owned(), config.agents.on))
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
                    Account::Open(writer) => Ok(writer.dir().to_owned()),
                    Account::Broken { words, .. } => Err(words.clone()),
                };
                Some((settings.clone(), found))
            })
            .collect();
        (list, config.agents.on)
    }

    /// The account's last `sync` object: how complete its copy is.
    pub(crate) fn last_sync(&self, id: &AccountId) -> Option<SyncStatus> {
        self.reports_of(id).borrow().clone()
    }

    /// The account's writer, or why it takes no request.
    pub(crate) fn writer(&self, id: &AccountId) -> Result<(Arc<Writer>, Allowed), Problem> {
        let (account, allowed) = self.account(id)?;
        match &*account {
            Account::Open(writer) => Ok((writer.clone(), allowed)),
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
                        Some(run) => syncing::sync_status(writer, &run, &settings).await,
                        None => None,
                    }
                }
                Account::Broken { .. } => None,
            };
            let counts = self.wire(&id).counts();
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
            });
        }
        StatusAnswer { accounts }
    }
}

/// Whether two settings of an account sync it the same way: its agents'
/// rights and its colour are not the sync's.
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
}

pub(crate) fn paused_words(pause: Pause) -> &'static str {
    let words = match pause {
        Pause::DiskFull => owl_words::status::DISK_FULL,
        Pause::DiskError => owl_words::status::DISK_ERROR,
    };
    words.get(owl_words::Lang::English)
}

fn who(peer: &Peer) -> Who {
    let hello = peer.hello();
    Who {
        actor: match &hello.agent {
            Some(agent) => Actor::Agent(agent.clone()),
            None => Actor::User,
        },
        origin: hello.client,
    }
}

/// The user's alone: an agent asking is refused with `words`.
pub(crate) fn only_the_user(peer: &Peer, words: &str) -> Result<(), Problem> {
    if peer.hello().client == Origin::Mcp {
        return Err(Problem::new(code::NOT_ALLOWED, words));
    }
    Ok(())
}

pub(crate) fn stopping(name: &str) -> Problem {
    Problem::new(
        code::STOPPING,
        format!("{name} takes no change now: the background process is stopping."),
    )
}

fn gesture_problem(name: &str, error: GestureError) -> Problem {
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
    async fn welcome(&self, hello: &Hello) -> Result<Vec<StoreAt>, Problem> {
        if hello.client == Origin::Mcp && hello.agent.is_none() {
            return Err(Problem::new(
                code::AGENT_UNNAMED,
                "An MCP server names the agent it speaks for (hocus-owl mcp --agent NAME).",
            ));
        }
        Ok(read(&self.0.accounts)
            .iter()
            .map(|(id, account)| StoreAt {
                id: id.clone(),
                store: account.dir().join(owl_store::DATABASE),
            })
            .collect())
    }

    fn joined(&self, peer: &Peer) {
        self.0.windows.joined(peer);
    }

    async fn request(&self, peer: &Peer, request: Request) -> Result<Value, Problem> {
        let daemon = &self.0;
        match request {
            Request::Status => answer(daemon.status().await),
            Request::Gesture { account, gesture } => {
                let (writer, allowed) = daemon.writer(&account)?;
                let name = allowed.name.clone();
                match writer.gesture(who(peer), gesture, allowed).await {
                    Err(Stopped) => Err(stopping(&name)),
                    Ok(Ok(recorded)) => answer(GestureAnswer {
                        journal: recorded.id.0,
                    }),
                    Ok(Err(e)) => Err(gesture_problem(&name, e)),
                }
            }
            Request::Undo { account } => {
                let (writer, allowed) = daemon.writer(&account)?;
                let name = allowed.name.clone();
                match writer.undo(who(peer), allowed).await {
                    Err(Stopped) => Err(stopping(&name)),
                    Ok(Ok(undone)) => answer(UndoAnswer {
                        undone: undone.record.0,
                        words: undone.to_string(),
                    }),
                    Ok(Err(e)) => Err(gesture_problem(&name, e)),
                }
            }
            Request::Subscribe { account: id, after } => {
                let (writer, _) = daemon.writer(&id)?;
                let seq = writer.seq();
                let now = *seq.borrow();
                let reports = daemon.reports_of(&id).subscribe();
                tokio::spawn(follow(peer.clone(), id, seq, after, reports));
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
            Request::AddAccount {
                name,
                address,
                sign_in,
                presence,
                app_password,
            } => {
                let new = NewAccount {
                    name,
                    address,
                    sign_in,
                    presence,
                    app_password,
                };
                answer(daemon.add_account(new).await?)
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
            request => crate::reading::read(daemon, peer, request).await,
        }
    }
}

/// Pushes `changed` to `peer` each time the account's change feed moves
/// past what it was told, and `sync` each time the account's sync changes
/// (its reporter keeps those to one a second), until it leaves or the
/// writer stops. Changes close together make one event: the reader reads
/// the feed from its last `seq` anyway.
async fn follow(
    peer: Peer,
    account: AccountId,
    mut seq: watch::Receiver<i64>,
    after: i64,
    mut reports: watch::Receiver<Option<SyncStatus>>,
) {
    let mut told = after;
    // The account's sync as it is now, then as it changes.
    let mut due = true;
    let mut reporting = true;
    loop {
        let last = *seq.borrow_and_update();
        if last > told {
            if peer.push(Event::Changed {
                account: account.clone(),
                seq: last,
            }) {
                told = last;
            } else if peer.is_gone() {
                return;
            }
            // Otherwise its outbox is full: the next change tells it again.
        }
        if due {
            due = false;
            let sync = reports.borrow_and_update().clone();
            if let Some(sync) = sync
                && !peer.push(Event::Sync {
                    account: account.clone(),
                    sync,
                })
                && peer.is_gone()
            {
                return;
            }
        }
        tokio::select! {
            changed = seq.changed() => if changed.is_err() { return },
            changed = reports.changed(), if reporting => match changed {
                Ok(()) => due = true,
                Err(_) => reporting = false,
            },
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

fn lock<T>(mutex: &Mutex<T>) -> std::sync::MutexGuard<'_, T> {
    mutex.lock().unwrap_or_else(|e| e.into_inner())
}
