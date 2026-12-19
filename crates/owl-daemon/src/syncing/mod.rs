//! Each account's sync in the background process (copy.md sections 6, 7
//! and 10, triage.md section 3): from the user's go, owl-sync's runner
//! copies, keeps up (IDLE, catch-ups) and sends the gestures over the
//! account's writer thread, the watch connection beside the copy, so a
//! gesture never waits for it; [`Runner::keep_up`] hands the account to it
//! and turns its states into the link's. A reporter turns where it is into
//! the link's `sync` object, at most once a second for the subscribers.

use std::sync::Arc;
use std::time::Duration;

use owl_config::{Account, SignInMethod};
use owl_imap::{Owned, Server, Wire};
use owl_link::SyncStatus;
use owl_secrets::{AppPasswordSignIn, GoaSignIn, Keyring, SignIn, SignInOutcome, Who};
use owl_store::{CopyPhase, Pause, StoreState};
use owl_sync::{
    Clock, Control, FetchedNow, Opener, RunSettings, Schedule, State, Storage, SystemClock, Wanted,
};
use owl_types::{AccountId, SendTrouble, Words};
use tokio::sync::{Notify, mpsc, oneshot, watch};
use tokio::task::JoinHandle;

use crate::adding::Network;
use crate::finding::GMAIL;
use crate::writer::Writer;

mod report;

use report::report;
pub(crate) use report::sync_status;

/// A store that refused, or a setting only the user mends: tried again this
/// often, or at the user's next request.
const SLOW_RETRY: Duration = Duration::from_secs(5 * 60);
/// A disk that was full is looked at again this often.
const DISK_EVERY: Duration = Duration::from_secs(60);
/// A test's variable: a send perhaps sent is looked for this many seconds.
const CHECK_FOR: &str = "OWL_TEST_CHECK_FOR";
/// A test's variable: the account by this id panics in its first two
/// turns, so that its `error` lasts both backoffs.
const ACCOUNT_PANICS: &str = "OWL_TEST_ACCOUNT_PANICS";

/// Where an account's runner is: the state the link reports, before the
/// store's counts are added.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum Run {
    /// Not yet looked at the store.
    Starting,
    WaitingToStart,
    /// Signing in; the words of the last failure while trying again.
    Connecting(Option<Words>),
    Copying,
    Paused,
    /// Nothing before `resumes_at` (UTC seconds): the day's budget is spent
    /// (no words), or the server throttles the account (its words).
    Limited {
        resumes_at: i64,
        words: Option<Words>,
    },
    UpToDate,
    Offline(Words),
    NeedsSignIn(Words),
    Unavailable(Words),
    DiskFull(Pause),
    Error(Words),
}

/// Where a runner is, and since when (UTC seconds): the state's start,
/// not the last try's; and what its submission server lacks, if anything
/// (opening.md section 3.2), a warning of its `sync`.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Running {
    pub run: Run,
    pub since: i64,
    pub trouble: Option<SendTrouble>,
}

impl Running {
    fn now(run: Run, trouble: Option<SendTrouble>) -> Running {
        Running {
            run,
            since: SystemClock.now(),
            trouble,
        }
    }
}

impl Run {
    /// Its name, for logs, which never hold its words.
    fn name(&self) -> &'static str {
        match self {
            Run::Starting => "starting",
            Run::WaitingToStart => "waiting_to_start",
            Run::Connecting(_) => "connecting",
            Run::Copying => "copying",
            Run::Paused => "paused",
            Run::Limited { .. } => "limited",
            Run::UpToDate => "up_to_date",
            Run::Offline(_) => "offline",
            Run::NeedsSignIn(_) => "needs_sign_in",
            Run::Unavailable(_) => "unavailable",
            Run::DiskFull(_) => "disk_full",
            Run::Error(_) => "error",
        }
    }
}

/// Starts the runners on the event loop's own thread: owl-sync's copy is a
/// future the compiler cannot prove `Send` through its closures' lifetimes
/// (rust-lang/rust#64552), and the loop has one thread anyway. The runner
/// itself is `Send`, so a request's task hands it over here.
#[derive(Debug, Clone)]
pub struct Spawner(mpsc::UnboundedSender<(Runner, oneshot::Sender<JoinHandle<()>>)>);

impl Spawner {
    /// The spawner, and what serves it: run it with `spawn_local` inside
    /// the loop's `LocalSet`.
    pub fn new() -> (Spawner, impl Future<Output = ()>) {
        let (tx, mut rx) = mpsc::unbounded_channel::<(Runner, oneshot::Sender<JoinHandle<()>>)>();
        let serve = async move {
            while let Some((runner, started)) = rx.recv().await {
                let _ = started.send(tokio::task::spawn_local(runner.run()));
            }
        };
        (Spawner(tx), serve)
    }
}

/// Where a sync tells the process what it does: its `sync` objects, GNOME's
/// ids signing in found, and each change of its state.
#[derive(Debug)]
pub struct Told {
    pub reports: watch::Sender<Option<SyncStatus>>,
    pub goa_found: mpsc::UnboundedSender<GoaFound>,
    pub moved: watch::Sender<()>,
}

/// An account's sync: its runner and its reporter, and how to reach them.
#[derive(Debug)]
pub struct Syncing {
    pub settings: Account,
    run: watch::Receiver<Running>,
    nudge: Arc<Notify>,
    /// The user opened an account on demand: a catch-up now.
    catch_up: Arc<Notify>,
    /// Messages the user wants whole now.
    wanted: Wanted,
    /// What hocus-owl owns on the account, as the settings name it now.
    owned: watch::Sender<Owned>,
    /// Tells the reporter the store changed in a way its change feed does
    /// not say (the survey, the phase, the pause).
    look_again: Arc<Notify>,
    /// True once the process asks the runner to end without cutting what
    /// is in flight.
    drain: watch::Sender<bool>,
    runner: oneshot::Receiver<JoinHandle<()>>,
    reporter: JoinHandle<()>,
}

impl Syncing {
    /// Starts the account's runner and its reporter, which tells the
    /// process through `told`.
    pub fn start(
        spawner: &Spawner,
        settings: Account,
        writer: Arc<Writer>,
        network: &Network,
        wire: Wire,
        told: Told,
    ) -> Syncing {
        let Told {
            reports,
            goa_found,
            moved,
        } = told;
        let (run_tx, run) = watch::channel(Running::now(Run::Starting, None));
        let nudge = Arc::new(Notify::new());
        let catch_up = Arc::new(Notify::new());
        let wanted = Wanted::default();
        let owned = watch::Sender::new(owned_of(&settings));
        let drain = watch::Sender::new(false);
        let (server, server_problem) = match server(&settings, network) {
            Ok(server) => (server, None),
            // Never reached: the runner says why instead.
            Err(words) => (Server::tls(GMAIL.0, GMAIL.1), Some(words)),
        };
        let runner = Runner {
            settings: settings.clone(),
            server,
            network: network.clone(),
            wire: wire.clone(),
            server_problem,
            writer: writer.clone(),
            run: run_tx,
            nudge: nudge.clone(),
            catch_up: catch_up.clone(),
            wanted: wanted.clone(),
            owned: owned.subscribe(),
            goa_known: std::sync::Mutex::new(settings.goa_account.clone()),
            goa_found,
            drain: drain.subscribe(),
            moved,
        };
        let look_again = Arc::new(Notify::new());
        let reporter = tokio::spawn(report(
            writer,
            run.clone(),
            look_again.clone(),
            settings.clone(),
            wire,
            reports,
        ));
        let (started, runner_task) = oneshot::channel();
        if spawner.0.send((runner, started)).is_err() {
            tracing::error!(account = %settings.id, "the sync cannot start: the process stops");
        }
        Syncing {
            settings,
            run,
            nudge,
            catch_up,
            wanted,
            owned,
            look_again,
            drain,
            runner: runner_task,
            reporter,
        }
    }

    /// A catch-up now, for an account opened on demand; a copy running
    /// goes on.
    pub fn catch_up(&self) {
        self.catch_up.notify_one();
    }

    /// The settings changed without restarting the sync: the names
    /// hocus-owl owns (`archive-folder`, `later-label`,
    /// `important-label`) are those of the next record sent.
    pub fn follow(&self, settings: &Account) {
        let now = owned_of(settings);
        self.owned.send_if_modified(|owned| {
            let changed = *owned != now;
            *owned = now;
            changed
        });
    }

    /// Asks for `message` whole, over the session the account holds.
    pub fn want(&self, message: owl_types::LocalId) -> oneshot::Receiver<FetchedNow> {
        self.wanted.ask(message)
    }

    /// The user did something the runner may be waiting for: started or
    /// resumed the copy, or signed in again.
    pub fn nudge(&self) {
        self.nudge.notify_one();
        self.look_again.notify_one();
    }

    pub fn run(&self) -> Running {
        self.run.borrow().clone()
    }

    /// Asks the runner to end without cutting what is in flight
    /// (daily-use.md, sections 3.3 and 3.5): nothing new starts; a copy
    /// step, the record being sent and a submission signed in finish.
    pub fn drain(&self) {
        self.drain.send_replace(true);
    }

    /// Waits for the runner [`Syncing::drain`] asked to end; past
    /// `deadline`, what is left is cut as [`Syncing::stop`] cuts it.
    pub async fn drained(self, deadline: tokio::time::Instant) {
        self.drain.send_replace(true);
        if let Ok(mut runner) = self.runner.await
            && tokio::time::timeout_at(deadline, &mut runner)
                .await
                .is_err()
        {
            tracing::warn!(account = %self.settings.id, "the sync did not end in time: cut");
            runner.abort();
            let _ = runner.await;
        }
        self.reporter.abort();
        let _ = self.reporter.await;
    }

    /// Stops both tasks; what the runner queued on the writer is done.
    pub async fn stop(self) {
        if let Ok(runner) = self.runner.await {
            runner.abort();
            let _ = runner.await;
        }
        self.reporter.abort();
        let _ = self.reporter.await;
    }
}

/// The names hocus-owl owns on an account, as its settings give them:
/// Plus tard's root (both languages' recognised), the archive folder, the
/// mark's label (triage.md sections 2, 8, 9).
fn owned_of(settings: &Account) -> Owned {
    let named = |name: &str| Some(name.trim().to_owned()).filter(|n| !n.is_empty());
    let mut later: Vec<String> = named(&settings.later_label).into_iter().collect();
    for root in owl_types::LATER_LABELS {
        if !later.iter().any(|l| l == root) {
            later.push(root.to_owned());
        }
    }
    Owned {
        later,
        archive: named(&settings.archive_folder),
        important: named(&settings.important_label),
        created: Vec::new(),
    }
}

/// The account's server: the tests' one, Gmail's, or the configuration's.
fn server(settings: &Account, network: &Network) -> Result<Server, String> {
    let (host, port) = crate::adding::server_of(settings).map_err(|p| p.words)?;
    network.server_at(&host, port).map_err(|p| p.words)
}

/// How the account signs in.
#[derive(Debug)]
enum Signer {
    Goa(GoaSignIn),
    AppPassword(AppPasswordSignIn),
}

impl Signer {
    fn new(settings: &Account, network: &Network) -> Signer {
        match settings.sign_in {
            SignInMethod::Goa => Signer::Goa(GoaSignIn::session(network.session_bus.clone())),
            SignInMethod::AppPassword => {
                Signer::AppPassword(AppPasswordSignIn::new(Keyring::session()))
            }
        }
    }
}

impl SignIn for Signer {
    async fn credentials(&self, who: &Who<'_>) -> SignInOutcome {
        match self {
            Signer::Goa(goa) => goa.credentials(who).await,
            Signer::AppPassword(keyring) => keyring.credentials(who).await,
        }
    }
}

/// One account's runner.
#[derive(Debug)]
pub struct Runner {
    settings: Account,
    /// What keeping up opens its own sessions with.
    server: Server,
    network: Network,
    wire: Wire,
    /// Why the account has no server to reach, from its settings.
    server_problem: Option<String>,
    writer: Arc<Writer>,
    run: watch::Sender<Running>,
    nudge: Arc<Notify>,
    catch_up: Arc<Notify>,
    wanted: Wanted,
    owned: watch::Receiver<Owned>,
    /// GNOME's id of the account as last told.
    goa_known: std::sync::Mutex<Option<String>>,
    /// Where an id signing in found is told, for the configuration.
    goa_found: mpsc::UnboundedSender<GoaFound>,
    /// True once the process asks it to end.
    drain: watch::Receiver<bool>,
    /// Told each change of state.
    moved: watch::Sender<()>,
}

/// GNOME's id of an account, as signing in found it: when the
/// configuration had none, or GNOME's accounts gave the account a new one
/// (copy.md section 5). The background process writes it.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct GoaFound {
    pub account: AccountId,
    pub goa_account: String,
}

/// What the runner does next.
enum Next {
    Go,
    /// The writer has stopped: the account is gone, or the process stops.
    End,
}

impl Runner {
    fn settings(&self) -> &Account {
        &self.settings
    }

    fn set(&self, run: Run) {
        let changed = self.run.send_if_modified(|now| {
            let changed = now.run != run;
            if now.run.name() != run.name() {
                *now = Running::now(run.clone(), now.trouble);
            } else {
                now.run = run.clone();
            }
            changed
        });
        if changed {
            tracing::info!(account = %self.settings().id, sync = run.name(), "sync");
            self.moved.send_replace(());
        }
    }

    /// What the submission server lacks, as the runner last found it.
    fn troubled(&self, trouble: Option<SendTrouble>) {
        let changed = self.run.send_if_modified(|now| {
            let changed = now.trouble != trouble;
            now.trouble = trouble;
            changed
        });
        if changed {
            tracing::info!(
                account = %self.settings().id,
                trouble = trouble.map(SendTrouble::as_str),
                "the submission server"
            );
            self.moved.send_replace(());
        }
    }

    /// A nudge, or the process asking it to end.
    async fn nudged(&self) {
        let mut drain = self.drain.clone();
        tokio::select! {
            () = self.nudge.notified() => {}
            _ = drain.wait_for(|on| *on) => {}
        }
    }

    fn draining(&self) -> bool {
        *self.drain.borrow()
    }

    /// Tells the process GNOME's id of the account as signing in found it,
    /// once each time it differs from what it was.
    fn found(&self, account: Account) {
        let Account {
            id,
            goa_account: Some(goa_account),
            ..
        } = account
        else {
            return;
        };
        let mut known = self.goa_known.lock().unwrap_or_else(|e| e.into_inner());
        if known.as_ref() != Some(&goa_account) {
            *known = Some(goa_account.clone());
            let _ = self.goa_found.send(GoaFound {
                account: id,
                goa_account,
            });
        }
    }

    /// Waits `long`, or less when nudged.
    async fn wait(&self, long: Duration) {
        let _ = tokio::time::timeout(long, self.nudged()).await;
    }

    /// Turns until the process or the account's removal ends it: never by
    /// itself. A panic is the account's alone (copy.md section 7, #287):
    /// `error` with a bug's words, then the turn again after the account's
    /// backoff, sooner at the user's nudge; the other accounts go on. What
    /// the turn held dies with it: an owl-sync runner, sessions, and
    /// channels the next turn makes anew.
    async fn run(mut self) {
        let mut backoff = owl_sync::Backoff::new(&schedule());
        let mut turns: u32 = 0;
        loop {
            if self.draining() {
                return;
            }
            let panics = turns < 2 && made_to_panic(&self.settings().id);
            turns = turns.saturating_add(1);
            let turn = async {
                if panics {
                    // Words the log must never show: a panic's message
                    // may quote a mail.
                    #[allow(clippy::panic, reason = "a test's panic, to show it is caught")]
                    {
                        panic!("a test's panic, words the log never shows");
                    }
                }
                self.once().await
            };
            match crate::tasks::caught(turn).await {
                Some(Next::Go) => backoff.reset(),
                Some(Next::End) => return,
                None => {
                    let wait = backoff.next(Duration::ZERO);
                    tracing::error!(
                        account = %self.settings().id,
                        again_in_ms = wait.as_millis() as u64,
                        "the account's sync panicked: started again"
                    );
                    let name = self.settings().name.clone();
                    self.set(Run::Error(owl_secrets::words::bug(
                        &name,
                        "its sync stopped short",
                    )));
                    self.wait(wait).await;
                }
            }
        }
    }

    /// One turn: what the store says, then owl-sync's runner for as long
    /// as the account runs.
    async fn once(&mut self) -> Next {
        let looked = self
            .writer
            .run(|s| {
                s.resume_if_space();
                (s.sync_state(), s.state())
            })
            .await;
        let (state, store) = match looked {
            Err(_) => return Next::End,
            Ok((Err(e), _)) => {
                tracing::error!(account = %self.settings().id, error = %e, "reading the copy's state");
                self.set(Run::Error(store_words(&self.settings().name, &e)));
                self.wait(SLOW_RETRY).await;
                return Next::Go;
            }
            Ok((Ok(state), store)) => (state, store),
        };
        if let StoreState::Paused(pause) = store {
            self.set(Run::DiskFull(pause));
            self.wait(DISK_EVERY).await;
            return Next::Go;
        }
        if state.phase == CopyPhase::NotStarted {
            self.set(Run::WaitingToStart);
            self.nudged().await;
            return Next::Go;
        }
        if let Some(words) = &self.server_problem {
            self.set(Run::Error(Words::new(words.clone())));
            self.nudged().await;
            return Next::Go;
        }
        // The copy, keeping up and the gestures are owl-sync's runner's,
        // from the user's go on: a gesture never waits for the copy, on the
        // watch connection beside it (triage.md section 3).
        if state.phase == CopyPhase::Done {
            self.set(Run::UpToDate);
        }
        self.keep_up().await;
        Next::Go
    }

    /// The copy and keeping up (copy.md section 7): owl-sync's runner, with
    /// the copy's batches, IDLE on INBOX, the catch-ups and sweeps,
    /// reconnections and suspends, and the gestures sent (triage.md section
    /// 3), over `self.writer`, for as long as the account runs. A nudge
    /// (started, resumed, signed in again) is told to it; its states are
    /// the link's.
    async fn keep_up(&mut self) {
        let settings = self.settings().clone();
        let opener = Opener::new(
            settings.clone(),
            self.server.clone(),
            Signer::new(&settings, &self.network),
            self.wire.clone(),
        );
        let runner = owl_sync::Runner::new(
            opener,
            self.writer.clone(),
            SystemClock,
            RunSettings {
                budget: settings.daily_budget(),
                schedule: schedule(),
                account: owl_sync::facts_account(&settings),
            },
        )
        .wanting(self.wanted.clone())
        .sending(self.writer.outbox())
        .owning(self.owned.clone())
        .draining(self.drain.clone());
        let runner = match self.network.submission(&settings) {
            Some(server) => runner.submitting(server, self.writer.post()),
            None => runner,
        };
        let (controls, received) = mpsc::unbounded_channel();
        let (states, mut state) = watch::channel(State::UpToDate);
        // A runner says it again once it tries: a former one's is gone.
        self.troubled(None);
        let mut trouble = runner.send_trouble();
        let running = runner.run(received, &states);
        let follow = async {
            loop {
                tokio::select! {
                    changed = state.changed() => {
                        if changed.is_err() {
                            return;
                        }
                        let now = state.borrow_and_update().clone();
                        if now == State::UpToDate {
                            self.found(runner.account());
                        }
                        self.set(run_of(now));
                    }
                    Ok(()) = trouble.changed() => {
                        let now = *trouble.borrow_and_update();
                        self.troubled(now);
                    }
                    () = self.nudge.notified() => {
                        let _ = controls.send(Control::CopyChanged);
                        let _ = controls.send(Control::SignedInAgain);
                    }
                    () = self.catch_up.notified() => {
                        let _ = controls.send(Control::CatchUp);
                    }
                }
            }
        };
        tokio::select! {
            () = running => {}
            () = follow => {}
        }
    }
}

/// The runner's schedule: the spec's; a test shrinks how long a send
/// perhaps sent is looked for in All Mail (`OWL_TEST_CHECK_FOR`, seconds),
/// and looks every second meanwhile, and Envoyer's hold and IDLE's
/// gathering ([`crate::test_timers`]).
pub(crate) fn schedule() -> Schedule {
    let mut schedule = Schedule::default();
    schedule.hold = crate::test_timers::hold(schedule.hold);
    schedule.gather = crate::test_timers::gather(schedule.gather);
    let shrunk = owl_link::test_switch::var(CHECK_FOR).and_then(|s| s.parse::<u64>().ok());
    if let Some(seconds) = shrunk {
        schedule.check_for = Duration::from_secs(seconds);
        schedule.check_every = Duration::from_secs(1).min(schedule.check_for);
    }
    schedule
}

/// Whether a test made `account`'s sync panic (`OWL_TEST_ACCOUNT_PANICS`);
/// never in a release build.
fn made_to_panic(account: &AccountId) -> bool {
    owl_link::test_switch::var(ACCOUNT_PANICS).is_some_and(|id| id == account.as_str())
}

/// What owl-sync's runner says, as the link says it.
fn run_of(state: State) -> Run {
    match state {
        State::WaitingToStart => Run::WaitingToStart,
        State::Connecting => Run::Connecting(None),
        State::Retrying { words } => Run::Connecting(Some(words)),
        State::Copying => Run::Copying,
        State::Paused => Run::Paused,
        State::Limited { resumes_at, words } => Run::Limited { resumes_at, words },
        State::UpToDate => Run::UpToDate,
        State::Offline { words } => Run::Offline(words),
        State::NeedsSignIn { words } => Run::NeedsSignIn(words),
        State::Unavailable { words } => Run::Unavailable(words),
        State::DiskFull => Run::DiskFull(Pause::DiskFull),
        State::Error { words } => Run::Error(words),
    }
}

fn store_words(name: &str, error: &owl_store::StoreError) -> Words {
    Words::new(owl_words::status::store_refused(
        owl_words::Lang::English,
        owl_words::status::StoreRefused { error, name },
    ))
}
