//! Each account's sync in the background process (copy.md sections 6, 7
//! and 10): a runner per account signs in, runs owl-sync's copy over the
//! account's writer thread, and waits, reconnects or stops as the outcome
//! says; a reporter turns where it is into the link's `sync` object, at
//! most once a second for the subscribers.
//!
//! Keeping up (IDLE, catch-ups: ticket 8) is owl-sync's own runner, which
//! [`Runner::keep_up`] hands the account to once the copy has nothing left
//! to fetch, or is paused; its states become the link's.

use std::sync::Arc;
use std::time::{Duration, Instant};

use owl_config::{Account, Provider, SignInMethod};
use owl_imap::{Class, Kind, Server, Wire};
use owl_link::{BudgetStatus, CopyFacts, CopyStatus, Phase, SyncState, SyncStatus};
use owl_secrets::{
    AppPasswordSignIn, GoaSignIn, Keyring, SignIn, SignInOutcome, Who, words as signing,
};
use owl_store::{CopyPhase, CopyProgress, Pause, StoreState};
use owl_sync::survey::{self, RECENT_DAYS};
use owl_sync::{
    Clock, Control, Copy, CopyError, Opener, Outcome, RunSettings, Schedule, Settings, State,
    Stopped, Storage, SystemClock,
};
use tokio::sync::{Notify, mpsc, oneshot, watch};
use tokio::task::JoinHandle;

use crate::adding::Network;
use crate::writer::Writer;

/// Events about an account's sync, at most this often (copy.md section 10).
const REPORT_EVERY: Duration = Duration::from_secs(1);
/// After a failure, the next try waits this long, doubling to
/// [`BACKOFF_MOST`], give or take a fifth (copy.md section 7).
const BACKOFF_FIRST: Duration = Duration::from_secs(2);
const BACKOFF_MOST: Duration = Duration::from_secs(5 * 60);
/// A store that refused, or a setting only the user mends: tried again this
/// often, or at the user's next request.
const SLOW_RETRY: Duration = Duration::from_secs(5 * 60);
/// Gmail's limits: an hour, doubling to a day (copy.md section 6).
const LIMITED_MOST: Duration = Duration::from_secs(24 * 60 * 60);
/// A disk that was full is looked at again this often.
const DISK_EVERY: Duration = Duration::from_secs(60);
/// The goodbye after a copy is not waited on longer than this.
const LOGOUT_WITHIN: Duration = Duration::from_secs(10);

const DAY: u64 = 24 * 60 * 60;

/// Gmail's IMAP server, when nothing says otherwise.
const GMAIL: (&str, u16) = ("imap.gmail.com", 993);

/// Where an account's runner is: the state the link reports, before the
/// store's counts are added.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum Run {
    /// Not yet looked at the store.
    Starting,
    WaitingToStart,
    /// Signing in; the words of the last failure while trying again.
    Connecting(Option<String>),
    Copying,
    Paused,
    /// Nothing before `resumes_at` (UTC seconds): the day's budget is spent
    /// (no words), or the server throttles the account (its words).
    Limited {
        resumes_at: i64,
        words: Option<String>,
    },
    UpToDate,
    Offline(String),
    NeedsSignIn(String),
    Unavailable(String),
    DiskFull(Pause),
    Error(String),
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

/// An account's sync: its runner and its reporter, and how to reach them.
#[derive(Debug)]
pub struct Syncing {
    pub settings: Account,
    run: watch::Receiver<Run>,
    nudge: Arc<Notify>,
    /// Tells the reporter the store changed in a way its change feed does
    /// not say (the survey, the phase, the pause).
    look_again: Arc<Notify>,
    runner: oneshot::Receiver<JoinHandle<()>>,
    reporter: JoinHandle<()>,
}

impl Syncing {
    /// Starts the account's runner and its reporter, which tells `reports`.
    pub fn start(
        spawner: &Spawner,
        settings: Account,
        writer: Arc<Writer>,
        network: &Network,
        wire: Wire,
        reports: watch::Sender<Option<SyncStatus>>,
    ) -> Syncing {
        let (run_tx, run) = watch::channel(Run::Starting);
        let nudge = Arc::new(Notify::new());
        let (server, server_problem) = match server(&settings, network) {
            Ok(server) => (server, None),
            // Never reached: the runner says why instead.
            Err(words) => (Server::tls(GMAIL.0, GMAIL.1), Some(words)),
        };
        let runner = Runner {
            opener: Opener::new(
                settings.clone(),
                server.clone(),
                Signer::new(&settings, network),
                wire.clone(),
            ),
            server,
            network: network.clone(),
            wire,
            server_problem,
            writer: writer.clone(),
            run: run_tx,
            nudge: nudge.clone(),
            limited_for: None,
        };
        let look_again = Arc::new(Notify::new());
        let reporter = tokio::spawn(report(
            writer,
            run.clone(),
            look_again.clone(),
            settings.clone(),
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
            look_again,
            runner: runner_task,
            reporter,
        }
    }

    /// The user did something the runner may be waiting for: started or
    /// resumed the copy, or signed in again.
    pub fn nudge(&self) {
        self.nudge.notify_one();
        self.look_again.notify_one();
    }

    pub fn run(&self) -> Run {
        self.run.borrow().clone()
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

/// The account's server: the tests' one, Gmail's, or the configuration's.
fn server(settings: &Account, network: &Network) -> Result<Server, String> {
    if let Some(addr) = network.test_imap {
        return Server::loopback(addr).map_err(|e| format!("OWL_TEST_IMAP is refused: {e}"));
    }
    match settings.provider {
        Provider::Gmail => Ok(Server::tls(GMAIL.0, GMAIL.1)),
        Provider::Imap => {
            let Some(at) = settings.imap.as_deref() else {
                return Err(format!(
                    "{} has no IMAP server in its settings (imap = \"host:port\").",
                    settings.name
                ));
            };
            let (host, port) = at
                .rsplit_once(':')
                .and_then(|(host, port)| Some((host, port.parse().ok()?)))
                .ok_or_else(|| {
                    format!(
                        "{}'s IMAP server, \"{at}\", is not a host and a port (imap.example.com:993).",
                        settings.name
                    )
                })?;
            Ok(Server::tls(host, port))
        }
    }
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
    opener: Opener<Signer>,
    /// What keeping up opens its own sessions with.
    server: Server,
    network: Network,
    wire: Wire,
    /// Why the account has no server to reach, from its settings.
    server_problem: Option<String>,
    writer: Arc<Writer>,
    run: watch::Sender<Run>,
    nudge: Arc<Notify>,
    /// Gmail's last limit, doubled at the next.
    limited_for: Option<Duration>,
}

/// What the runner does next.
enum Next {
    Go,
    /// The writer has stopped: the account is gone, or the process stops.
    End,
}

impl Runner {
    fn settings(&self) -> &Account {
        self.opener.account()
    }

    fn set(&self, run: Run) {
        let changed = self.run.send_if_modified(|now| {
            let changed = *now != run;
            *now = run.clone();
            changed
        });
        if changed {
            tracing::info!(account = %self.settings().id, sync = run.name(), "sync");
        }
    }

    async fn nudged(&self) {
        self.nudge.notified().await;
    }

    /// Waits `long`, or less when nudged.
    async fn wait(&self, long: Duration) {
        let _ = tokio::time::timeout(long, self.nudged()).await;
    }

    async fn run(mut self) {
        let mut backoff = Backoff::default();
        loop {
            match self.once(&mut backoff).await {
                Next::Go => {}
                Next::End => return,
            }
        }
    }

    /// One turn: what the store says, then signing in and copying.
    async fn once(&mut self, backoff: &mut Backoff) -> Next {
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
        if state.phase == CopyPhase::Done {
            self.set(Run::UpToDate);
            self.keep_up(Handover::Connecting).await;
            return Next::Go;
        }
        if state.paused {
            // Pause stops the copy only (copy.md section 7): new mail and
            // changes keep coming, through owl-sync's runner, which takes
            // the copy up again when it is resumed.
            self.keep_up(Handover::Connecting).await;
            return Next::Go;
        }
        if let Some(words) = &self.server_problem {
            self.set(Run::Error(words.clone()));
            self.nudged().await;
            return Next::Go;
        }

        self.set(Run::Connecting(None));
        let opened = match self.opener.open().await {
            Ok(opened) => opened,
            Err(stopped) => {
                self.not_open(stopped, backoff).await;
                return Next::Go;
            }
        };
        backoff.reset();
        self.set(Run::Copying);
        let mut session = opened.session;
        let settings = Settings {
            budget: self.settings().daily_budget(),
        };
        let outcome = Copy::new(&*self.writer, &SystemClock, settings)
            .run(&mut session)
            .await;
        if outcome.is_ok() {
            match tokio::time::timeout(LOGOUT_WITHIN, session.logout()).await {
                Ok(Ok(())) => {}
                Ok(Err(error)) => tracing::debug!(%error, "logging out after the copy"),
                Err(_) => tracing::debug!("logging out after the copy: no answer"),
            }
        }
        match outcome {
            Ok(Outcome::Limited { resumes_at }) => {
                self.limited_for = None;
                self.set(Run::Limited {
                    resumes_at,
                    words: None,
                });
                tokio::select! {
                    () = SystemClock.sleep_until(resumes_at) => {}
                    () = self.nudged() => {}
                }
            }
            Ok(Outcome::Done | Outcome::Incomplete(_)) => {
                self.limited_for = None;
                self.set(Run::UpToDate);
                self.keep_up(Handover::UpToDate).await;
            }
            // The store says so at the next turn.
            Ok(
                Outcome::WaitingToStart | Outcome::Paused | Outcome::DiskFull | Outcome::Yielded,
            ) => {
                self.limited_for = None;
            }
            Err(CopyError::Gone) => return Next::End,
            Err(CopyError::Store(e)) => {
                tracing::error!(account = %self.settings().id, error = %e, "the copy's store");
                self.set(Run::Error(store_words(&self.settings().name, &e)));
                self.wait(SLOW_RETRY).await;
            }
            Err(CopyError::Imap(e)) => self.imap_failed(&e, backoff).await,
        }
        Next::Go
    }

    /// Keeping up (copy.md section 7), once the copy has nothing left to
    /// fetch: owl-sync's runner, with IDLE on INBOX, the catch-ups and
    /// sweeps, reconnections and suspends, and the copy's queue for what
    /// new mail leaves to it, over `self.writer`, for as long as the
    /// account runs. A nudge (resumed, signed in again) is told to it; its
    /// states are the link's, but for its first connection after a copy
    /// that just ended (`handover`).
    async fn keep_up(&mut self, handover: Handover) {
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
                schedule: Schedule::default(),
            },
        );
        let (controls, received) = mpsc::unbounded_channel();
        let (states, mut state) = watch::channel(State::UpToDate);
        let running = runner.run(received, &states);
        let mut first = Some(handover);
        let follow = async {
            loop {
                tokio::select! {
                    changed = state.changed() => {
                        if changed.is_err() {
                            return;
                        }
                        let now = state.borrow_and_update().clone();
                        if first.take() == Some(Handover::UpToDate) && now == State::Connecting {
                            continue;
                        }
                        self.set(run_of(now));
                    }
                    () = self.nudged() => {
                        let _ = controls.send(Control::CopyChanged);
                        let _ = controls.send(Control::SignedInAgain);
                    }
                }
            }
        };
        tokio::select! {
            () = running => {}
            () = follow => {}
        }
    }

    /// Signing in failed: section 5's outcomes, each waited out its way.
    async fn not_open(&mut self, stopped: Stopped, backoff: &mut Backoff) {
        match stopped {
            Stopped::NeedsSignIn { words } => {
                // Told once; nothing reaches the server until the user acts.
                self.set(Run::NeedsSignIn(words.to_string()));
                self.nudged().await;
                self.opener.signed_in_again();
            }
            Stopped::Unavailable { words } => {
                self.set(Run::Unavailable(words.to_string()));
                self.wait(backoff.next()).await;
            }
            Stopped::UserAction { words } => {
                self.set(Run::Error(words.to_string()));
                self.wait(SLOW_RETRY).await;
            }
            Stopped::Retry { after, words, .. } => {
                self.set(Run::Connecting(Some(words.to_string())));
                self.wait(after.max(backoff.next())).await;
            }
            Stopped::Limited { until, words } => {
                let left = until.saturating_duration_since(Instant::now());
                self.set(Run::Limited {
                    resumes_at: SystemClock.now() + left.as_secs() as i64,
                    words: Some(words.to_string()),
                });
                tokio::time::sleep(left).await;
            }
            Stopped::Offline { words } => {
                self.set(Run::Offline(words.to_string()));
                self.wait(backoff.next()).await;
            }
            Stopped::Bug { words } => {
                self.set(Run::Error(words.to_string()));
                self.nudged().await;
            }
        }
    }

    /// The copy ended on the server's or the connection's error (SYNC-52).
    async fn imap_failed(&mut self, error: &owl_imap::Error, backoff: &mut Backoff) {
        let settings = self.settings().clone();
        tracing::warn!(account = %settings.id, %error, "the copy stopped");
        let service = match settings.provider {
            Provider::Gmail => "Gmail",
            Provider::Imap => "The server",
        };
        match error.class() {
            Class::Limited { at_least } => {
                // Gmail's limit stops the whole account: an hour, doubling.
                let wait = match self.limited_for {
                    Some(last) => (last * 2).min(LIMITED_MOST),
                    None => at_least,
                };
                self.limited_for = Some(wait);
                let until = chrono::Local::now()
                    + chrono::Duration::from_std(wait).unwrap_or(chrono::Duration::MAX);
                self.set(Run::Limited {
                    resumes_at: SystemClock.now() + wait.as_secs() as i64,
                    words: Some(
                        signing::limited(
                            service,
                            &settings.address,
                            &until.format("%H:%M").to_string(),
                        )
                        .to_string(),
                    ),
                });
                tokio::time::sleep(wait).await;
            }
            Class::Reauth => {
                // The next sign-in asks for a new token, once.
                self.set(Run::Connecting(None));
                self.wait(backoff.next()).await;
            }
            Class::UserAction(_) => {
                self.set(Run::Error(signing::imap_off(&settings.address).to_string()));
                self.wait(SLOW_RETRY).await;
            }
            Class::Bug => {
                self.set(Run::Error(
                    signing::bug(&settings.name, &error.to_string()).to_string(),
                ));
                self.nudged().await;
            }
            Class::Retry { after } => {
                if matches!(error.kind(), Kind::Offline(_)) {
                    self.set(Run::Offline(signing::offline(&settings.name).to_string()));
                } else {
                    self.set(Run::Connecting(Some(format!(
                        "The connection broke while {} was copying. Trying again.",
                        settings.name
                    ))));
                }
                self.wait(after.max(backoff.next())).await;
            }
            Class::Moot => {
                self.set(Run::Connecting(None));
                self.wait(backoff.next()).await;
            }
        }
    }
}

/// How keeping up starts, as the account shows it while the runner
/// connects the first time.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum Handover {
    /// The copy just fetched everything: the account is up to date, and
    /// the runner's first connection is a planned one, untold, as its
    /// renewals are. Told, it would show "connecting" for the seconds of
    /// its first catch-up between two "up to date" (#76).
    UpToDate,
    /// Started over a store already copied, or paused: the runner says it
    /// connects.
    Connecting,
}

/// What owl-sync's runner says, as the link says it.
fn run_of(state: State) -> Run {
    match state {
        State::WaitingToStart => Run::WaitingToStart,
        State::Connecting => Run::Connecting(None),
        State::Retrying { words } => Run::Connecting(Some(words.to_string())),
        State::Copying => Run::Copying,
        State::Paused => Run::Paused,
        State::Limited { resumes_at, words } => Run::Limited {
            resumes_at,
            words: words.map(|w| w.to_string()),
        },
        State::UpToDate => Run::UpToDate,
        State::Offline { words } => Run::Offline(words.to_string()),
        State::NeedsSignIn { words } => Run::NeedsSignIn(words.to_string()),
        State::Unavailable { words } => Run::Unavailable(words.to_string()),
        State::DiskFull => Run::DiskFull(Pause::DiskFull),
        State::Error { words } => Run::Error(words.to_string()),
    }
}

/// The account's backoff: 2 s doubling to 5 minutes, give or take a
/// fifth, on the monotonic clock (copy.md section 7).
#[derive(Debug, Default)]
struct Backoff {
    last: Option<Duration>,
}

impl Backoff {
    fn next(&mut self) -> Duration {
        let next = match self.last {
            Some(last) => (last * 2).min(BACKOFF_MOST),
            None => BACKOFF_FIRST,
        };
        self.last = Some(next);
        jittered(next)
    }

    fn reset(&mut self) {
        self.last = None;
    }
}

/// `d`, give or take a fifth: accounts that broke together do not come back
/// together.
fn jittered(d: Duration) -> Duration {
    use std::hash::{BuildHasher, RandomState};
    let draw = RandomState::new().hash_one(Instant::now()) % 1_000;
    // From 0.8 to 1.2 of `d`.
    d.mul_f64(0.8 + 0.4 * draw as f64 / 1_000.0)
}

/// Tells `reports` the account's sync whenever its runner or its store
/// moved, at most once a second.
async fn report(
    writer: Arc<Writer>,
    mut run: watch::Receiver<Run>,
    look_again: Arc<Notify>,
    settings: Account,
    reports: watch::Sender<Option<SyncStatus>>,
) {
    let mut seq = writer.seq();
    loop {
        seq.borrow_and_update();
        let now = run.borrow_and_update().clone();
        let Some((status, took)) = measured_status(&writer, &now, &settings).await else {
            return;
        };
        // On a large account the counts take the writer a while: they
        // never take it more than a tenth of its time. Their own time, not
        // their wait behind the copy's writes, nor the machine's load: that
        // would space the reports by seconds for nothing.
        let rest = REPORT_EVERY.max(took * 10);
        reports.send_if_modified(|told| {
            let changed = told.as_ref() != Some(&status);
            *told = Some(status);
            changed
        });
        tokio::time::sleep(rest).await;
        tokio::select! {
            changed = run.changed() => if changed.is_err() { return },
            changed = seq.changed() => if changed.is_err() { return },
            () = look_again.notified() => {}
        }
    }
}

/// The link's `sync` object (copy.md section 10): the runner's state with
/// the store's counts and the budget. `None` once the writer has stopped.
pub async fn sync_status(writer: &Writer, run: &Run, settings: &Account) -> Option<SyncStatus> {
    measured_status(writer, run, settings)
        .await
        .map(|(status, _)| status)
}

/// [`sync_status`], and how long its counts took the writer.
async fn measured_status(
    writer: &Writer,
    run: &Run,
    settings: &Account,
) -> Option<(SyncStatus, Duration)> {
    let now = SystemClock.now();
    let since = now - RECENT_DAYS * 24 * 60 * 60;
    let ((state, progress, spent), took) = Storage::run(writer, move |s| {
        let counting = Instant::now();
        let counts = (s.sync_state(), s.copy_progress(since), s.spent_bytes(now));
        (counts, counting.elapsed())
    })
    .await
    .ok()?;
    let account = &settings.id;
    let state = state
        .inspect_err(|e| tracing::error!(%account, error = %e, "reading the copy's state"))
        .unwrap_or_default();
    let progress = progress
        .inspect_err(|e| tracing::error!(%account, error = %e, "measuring the copy"))
        .unwrap_or_default();
    let spent = spent
        .inspect_err(|e| tracing::error!(%account, error = %e, "reading the budget's ledger"))
        .unwrap_or(0);
    let facts: Option<CopyFacts> = state
        .survey
        .as_deref()
        .and_then(|json| serde_json::from_str(json).ok());
    let budget = settings.daily_budget();
    let mut copy = copy_status(state.phase, &progress, facts.as_ref(), budget);
    if let Run::Limited { resumes_at, .. } = run
        && let Some(left) = copy.seconds_left.as_mut()
    {
        // The estimate starts from a fresh window; this one opens later.
        *left += resumes_at.saturating_sub(now).max(0) as u64;
        copy.days_left = Some((*left + DAY / 2) / DAY);
    }
    let mut warnings: Vec<String> = match state.warnings.as_deref() {
        Some(json) => serde_json::from_str(json).unwrap_or_default(),
        None => facts
            .as_ref()
            .map(|f| f.warnings.clone())
            .unwrap_or_default(),
    };
    if let Some(quota) = facts.as_ref().and_then(|f| f.quota)
        && quota.limit > 0
        && quota.used.saturating_mul(10) > quota.limit.saturating_mul(9)
    {
        warnings.push("quota".to_owned());
    }
    // Before the runner looked, the store says enough.
    let run = match (run, state.phase) {
        (Run::Starting, CopyPhase::NotStarted) => &Run::WaitingToStart,
        (Run::Starting, CopyPhase::Done) => &Run::UpToDate,
        (Run::Starting, _) => &Run::Connecting(None),
        (run, _) => run,
    };
    let (sync_state, words) = words(run, &copy, &warnings, settings);
    let status = SyncStatus {
        state: sync_state,
        words,
        budget: BudgetStatus {
            used: spent,
            of: budget,
            resumes_at: match run {
                Run::Limited { resumes_at, .. } => chrono::DateTime::from_timestamp(*resumes_at, 0)
                    .map(|t| t.to_rfc3339_opts(chrono::SecondsFormat::Secs, true)),
                _ => None,
            },
        },
        copy,
        warnings,
    };
    Some((status, took))
}

/// How far the copy is: the store's counts, and the survey's while the
/// headers are still coming.
fn copy_status(
    phase: CopyPhase,
    progress: &CopyProgress,
    facts: Option<&CopyFacts>,
    budget: u64,
) -> CopyStatus {
    let phase = match phase {
        CopyPhase::NotStarted => Phase::NotStarted,
        CopyPhase::Headers => Phase::Headers,
        CopyPhase::Recent => Phase::Recent,
        CopyPhase::Rest => Phase::Rest,
        CopyPhase::Done => Phase::Done,
    };
    let listing = matches!(phase, Phase::NotStarted | Phase::Headers);
    // While the headers come, the survey knows more than the store.
    let survey = |of_store: u64, of_survey: Option<u64>| {
        if listing {
            of_store.max(of_survey.unwrap_or(0))
        } else {
            of_store
        }
    };
    let headers = survey(progress.listed, facts.map(|f| f.messages + f.junk_messages));
    let recent = survey(
        progress.recent_full + progress.recent_waiting,
        facts.map(|f| f.recent_messages),
    );
    let rest = survey(
        progress.rest_full + progress.rest_waiting,
        facts.map(|f| f.messages.saturating_sub(f.recent_messages)),
    );
    let bytes = survey(
        progress.full_bytes + progress.waiting_bytes,
        facts.map(|f| f.bytes),
    );
    let left = bytes.saturating_sub(progress.full_bytes);
    let seconds_left =
        (phase != Phase::Done && left > 0).then(|| survey::estimate(left, budget).as_secs());
    const DAY: u64 = 24 * 60 * 60;
    CopyStatus {
        phase,
        headers: [progress.listed, headers],
        recent: [progress.recent_full, recent],
        rest: [progress.rest_full, rest],
        bytes: [progress.full_bytes, bytes],
        days_left: seconds_left.map(|s| (s + DAY / 2) / DAY),
        seconds_left,
    }
}

/// The state, and its plain words.
fn words(
    run: &Run,
    copy: &CopyStatus,
    warnings: &[String],
    settings: &Account,
) -> (SyncState, String) {
    let name = &settings.name;
    match run {
        Run::Starting | Run::Connecting(None) => (
            SyncState::Connecting,
            format!("{name} is connecting to its server."),
        ),
        Run::Connecting(Some(words)) => (SyncState::Connecting, words.clone()),
        Run::WaitingToStart => (
            SyncState::WaitingToStart,
            format!("{name}'s copy waits for your go: nothing is copied before it."),
        ),
        Run::Copying => {
            let [done, of] = match copy.phase {
                Phase::Headers | Phase::NotStarted => copy.headers,
                Phase::Recent => copy.recent,
                Phase::Rest | Phase::Done => copy.rest,
            };
            let what = match copy.phase {
                Phase::Headers | Phase::NotStarted => "the headers",
                Phase::Recent => "the last 30 days",
                Phase::Rest | Phase::Done => "the rest, newest first",
            };
            (
                SyncState::Copying,
                format!("Copying {what}: {} of {}.", grouped(done), grouped(of)),
            )
        }
        Run::Paused => (
            SyncState::Paused,
            format!("{name}'s copy is paused: nothing more is fetched until you resume it."),
        ),
        Run::Limited {
            words: Some(words), ..
        } => (SyncState::Limited, words.clone()),
        Run::Limited {
            resumes_at,
            words: None,
        } => {
            let at = chrono::DateTime::from_timestamp(*resumes_at, 0)
                .map(|t| t.with_timezone(&chrono::Local).format("%H:%M").to_string())
                .unwrap_or_default();
            (
                SyncState::Limited,
                format!(
                    "{name}'s copy fetched its {} of the last 24 hours: it resumes at about {at}.",
                    budget_size(settings.daily_budget())
                ),
            )
        }
        Run::UpToDate if warnings.iter().any(|w| w != "quota") => (
            SyncState::UpToDate,
            format!(
                "Everything the server shows of {name} is here, but Gmail may hide some of it \
                 from IMAP: the copy is not complete while its settings do."
            ),
        ),
        Run::UpToDate => (
            SyncState::UpToDate,
            format!("{name} is up to date: every message is here."),
        ),
        Run::Offline(words) => (SyncState::Offline, words.clone()),
        Run::NeedsSignIn(words) => (SyncState::NeedsSignIn, words.clone()),
        Run::Unavailable(words) => (SyncState::Unavailable, words.clone()),
        Run::DiskFull(pause) => (
            SyncState::DiskFull,
            crate::daemon::paused_words(*pause).to_owned(),
        ),
        Run::Error(words) => (SyncState::Error, words.clone()),
    }
}

fn store_words(name: &str, error: &owl_store::StoreError) -> String {
    format!("{name}'s copy stopped: its store refused ({error}). Trying again in 5 minutes.")
}

/// 48213 as "48,213".
pub fn grouped(n: u64) -> String {
    let digits = n.to_string();
    let mut out = String::new();
    for (i, c) in digits.chars().enumerate() {
        if i > 0 && (digits.len() - i).is_multiple_of(3) {
            out.push(',');
        }
        out.push(c);
    }
    out
}

/// A budget as people read it: "2 GB", "500 MB".
fn budget_size(bytes: u64) -> String {
    const UNITS: [(u64, &str); 3] = [(1_000_000_000, "GB"), (1_000_000, "MB"), (1_000, "kB")];
    for (unit, name) in UNITS {
        if bytes >= unit {
            let whole = bytes / unit;
            let tenth = (bytes % unit) * 10 / unit;
            return if tenth == 0 {
                format!("{whole} {name}")
            } else {
                format!("{whole}.{tenth} {name}")
            };
        }
    }
    format!("{bytes} B")
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn budgets_and_counts_read_as_people_read_them() {
        assert_eq!(budget_size(2_000_000_000), "2 GB");
        assert_eq!(budget_size(1_500_000_000), "1.5 GB");
        assert_eq!(budget_size(1_000_000), "1 MB");
        assert_eq!(grouped(1_904), "1,904");
    }

    #[test]
    fn the_backoff_doubles_to_five_minutes_give_or_take_a_fifth() {
        let mut backoff = Backoff::default();
        let mut expected = BACKOFF_FIRST;
        for _ in 0..12 {
            let next = backoff.next();
            assert!(next >= expected.mul_f64(0.8) && next <= expected.mul_f64(1.2));
            expected = (expected * 2).min(BACKOFF_MOST);
        }
        backoff.reset();
        assert!(backoff.next() <= BACKOFF_FIRST.mul_f64(1.2));
    }
}
