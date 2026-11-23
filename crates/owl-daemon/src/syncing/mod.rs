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
use owl_link::SyncStatus;
use owl_secrets::{
    AppPasswordSignIn, GoaSignIn, Keyring, SignIn, SignInOutcome, Who, words as signing,
};
use owl_store::{CopyPhase, Pause, StoreState};
use owl_sync::{
    Clock, Control, Copy, CopyError, FetchedNow, Opener, Outcome, RunSettings, Schedule, Settings,
    State, Stopped, Storage, SystemClock, Wanted,
};
use owl_types::{AccountId, Words};
use tokio::sync::{Notify, mpsc, oneshot, watch};
use tokio::task::JoinHandle;

use crate::adding::Network;
use crate::finding::GMAIL;
use crate::writer::Writer;

mod report;

use report::report;
pub(crate) use report::sync_status;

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
/// not the last try's.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Running {
    pub run: Run,
    pub since: i64,
}

impl Running {
    fn now(run: Run) -> Running {
        Running {
            run,
            since: SystemClock.now(),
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
        goa_found: mpsc::UnboundedSender<GoaFound>,
    ) -> Syncing {
        let (run_tx, run) = watch::channel(Running::now(Run::Starting));
        let nudge = Arc::new(Notify::new());
        let catch_up = Arc::new(Notify::new());
        let wanted = Wanted::default();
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
            wire: wire.clone(),
            server_problem,
            writer: writer.clone(),
            run: run_tx,
            nudge: nudge.clone(),
            catch_up: catch_up.clone(),
            wanted: wanted.clone(),
            limited_for: None,
            goa_known: std::sync::Mutex::new(settings.goa_account.clone()),
            goa_found,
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
            look_again,
            runner: runner_task,
            reporter,
        }
    }

    /// A catch-up now, for an account opened on demand; a copy running
    /// goes on.
    pub fn catch_up(&self) {
        self.catch_up.notify_one();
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
    opener: Opener<Signer>,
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
    /// Gmail's last limit, doubled at the next.
    limited_for: Option<Duration>,
    /// GNOME's id of the account as last told.
    goa_known: std::sync::Mutex<Option<String>>,
    /// Where an id signing in found is told, for the configuration.
    goa_found: mpsc::UnboundedSender<GoaFound>,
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
        self.opener.account()
    }

    fn set(&self, run: Run) {
        let changed = self.run.send_if_modified(|now| {
            let changed = now.run != run;
            if now.run.name() != run.name() {
                *now = Running::now(run.clone());
            } else {
                now.run = run.clone();
            }
            changed
        });
        if changed {
            tracing::info!(account = %self.settings().id, sync = run.name(), "sync");
        }
    }

    async fn nudged(&self) {
        self.nudge.notified().await;
    }

    /// Tells the process GNOME's id of the account as signing in found it,
    /// once each time it differs from what it was.
    fn found(&self, account: Option<Account>) {
        let Some(Account {
            id,
            goa_account: Some(goa_account),
            ..
        }) = account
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
            self.set(Run::Error(Words::new(words.clone())));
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
        self.found(Some(self.settings().clone()));
        self.set(Run::Copying);
        let mut session = opened.session;
        let settings = Settings {
            budget: self.settings().daily_budget(),
            account: owl_sync::facts_account(self.settings()),
        };
        let gmail = session.is_gmail();
        let wanted = self.wanted.clone();
        let yield_when = move || wanted.is_waiting();
        let copy = Copy::new(&*self.writer, &SystemClock, settings).yielding(&yield_when);
        // The copy yields to a message the user wants whole now, served
        // over this same session (SYNC-51), then goes on.
        let outcome = loop {
            if let Err(e) = self.wanted.serve(&copy, &mut session, gmail).await {
                break Err(e);
            }
            match copy.run(&mut session).await {
                Ok(Outcome::Yielded) if self.wanted.is_waiting() => {}
                outcome => break outcome,
            }
        };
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
            Err(CopyError::Unusable(what)) => {
                let settings = self.settings();
                tracing::error!(account = %settings.id, what, "the server's answer is not usable");
                self.set(Run::Error(signing::unusable(&settings.name, what)));
                self.wait(SLOW_RETRY).await;
            }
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
                account: owl_sync::facts_account(&settings),
            },
        )
        .wanting(self.wanted.clone())
        .sending(self.writer.outbox());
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
                        if now == State::UpToDate {
                            self.found(runner.account());
                        }
                        self.set(run_of(now));
                    }
                    () = self.nudged() => {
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

    /// Signing in failed: section 5's outcomes, each waited out its way.
    async fn not_open(&mut self, stopped: Stopped, backoff: &mut Backoff) {
        match stopped {
            Stopped::NeedsSignIn { words } => {
                // Told once; nothing reaches the server until the user acts.
                self.set(Run::NeedsSignIn(words));
                self.nudged().await;
                self.opener.signed_in_again();
            }
            Stopped::Unavailable { words } => {
                self.set(Run::Unavailable(words));
                self.wait(backoff.next()).await;
            }
            Stopped::UserAction { words } => {
                self.set(Run::Error(words));
                self.wait(SLOW_RETRY).await;
            }
            Stopped::Retry { after, words, .. } => {
                self.set(Run::Connecting(Some(words)));
                self.wait(after.max(backoff.next())).await;
            }
            Stopped::Limited { until, words } => {
                let left = until.saturating_duration_since(Instant::now());
                self.set(Run::Limited {
                    resumes_at: SystemClock.now() + left.as_secs() as i64,
                    words: Some(words),
                });
                tokio::time::sleep(left).await;
            }
            Stopped::Offline { words } => {
                self.set(Run::Offline(words));
                self.wait(backoff.next()).await;
            }
            Stopped::Bug { words } => {
                self.set(Run::Error(words));
                self.nudged().await;
            }
        }
    }

    /// The copy ended on the server's or the connection's error (SYNC-52).
    async fn imap_failed(&mut self, error: &owl_imap::Error, backoff: &mut Backoff) {
        let settings = self.settings().clone();
        tracing::warn!(account = %settings.id, %error, "the copy stopped");
        let service = signing::service(settings.provider == Provider::Gmail);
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
                    words: Some(signing::limited(
                        service,
                        &settings.address,
                        &until.format("%H:%M").to_string(),
                    )),
                });
                tokio::time::sleep(wait).await;
            }
            Class::Reauth => {
                // The next sign-in asks for a new token, once.
                self.set(Run::Connecting(None));
                self.wait(backoff.next()).await;
            }
            Class::UserAction(_) => {
                self.set(Run::Error(signing::imap_off(&settings.address)));
                self.wait(SLOW_RETRY).await;
            }
            Class::Bug => {
                self.set(Run::Error(signing::bug(&settings.name, &error.to_string())));
                self.nudged().await;
            }
            Class::Retry { after } => {
                if matches!(error.kind(), Kind::Offline(_)) {
                    self.set(Run::Offline(signing::offline(&settings.name)));
                } else {
                    self.set(Run::Connecting(Some(Words::new(
                        owl_words::status::connection_broke(
                            owl_words::Lang::English,
                            &settings.name,
                        ),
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

fn store_words(name: &str, error: &owl_store::StoreError) -> Words {
    Words::new(owl_words::status::store_refused(
        owl_words::Lang::English,
        owl_words::status::StoreRefused { error, name },
    ))
}

#[cfg(test)]
mod tests {
    use super::*;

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
