//! One account's sync, kept running (copy.md section 7): the first copy
//! and keeping up, over at most two connections (SYNC-51). *Watch* idles
//! on INBOX and wakes *work*, which runs the catch-ups, then the copy's
//! next batch. Reconnection is per account, on the monotonic clock, 2 s
//! doubling to 5 minutes with ±20% jitter; a resume from suspend closes
//! every socket without `LOGOUT`; a token is renewed before it ends; Gmail
//! closing a session at its token's end is planned, never an error.
//! Accounts never wait on each other: each has its own [`Runner`].
//!
//! The background process starts one per account ([`Runner::run`]), tells
//! it what the user did through [`Control`], and reads what it is doing as
//! a [`State`].

use std::future::Future;
use std::pin::Pin;
use std::sync::atomic::{AtomicBool, Ordering};
use std::time::{Duration, Instant};

use owl_config::{Account, Presence};
use owl_imap::{Class, Examined, Idled, Kind, ReadSession};
use owl_secrets::{SignIn, words};
use owl_store::CopyPhase;
use owl_types::Words;
use tokio::sync::{Mutex, Notify, mpsc, watch};
use tokio::time::sleep_until;

use crate::catch_up::{CatchUp, Which};
use crate::clock::Clock;
use crate::copy::{Copy, CopyError, Outcome, Settings};
use crate::open::{Opened, Opener, Stopped};
use crate::storage::{Gone, Storage};
use crate::wanted::Wanted;

mod timing;

use timing::{
    Backoff, Due, SUSPEND_SLACK, interrupted, link_broke, link_lost, planned_close,
    sleep_until_instant, sleep_until_utc, until_false, until_true,
};

/// When things happen (copy.md section 7). Tests shrink it.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct Schedule {
    /// IDLE left (`DONE`) and taken again after this long without a
    /// change: `DONE`'s answer proves the link, so a dead one is found
    /// within this and the `DONE`'s timeout (copy.md section 7, SYNC-60,
    /// #84).
    pub idle_renew: Duration,
    /// IDLE's wakes gathered this long before a catch-up.
    pub gather: Duration,
    /// Gmail: All Mail and INBOX caught up this often.
    pub regular: Duration,
    /// A plain server: the STATUS sweep.
    pub sweep: Duration,
    /// Gmail: Trash, Junk and Drafts (SYNC-61).
    pub others: Duration,
    /// An account on demand: a catch-up this often.
    pub on_demand: Duration,
    /// A `NOOP` on a *work* connection idle this long.
    pub heartbeat: Duration,
    /// Reconnection's first delay and its ceiling.
    pub backoff_first: Duration,
    pub backoff_max: Duration,
    /// "Too many connections": INBOX polled this often on *work* alone,
    /// for this long.
    pub crowded_poll: Duration,
    pub crowded_for: Duration,
    /// Gmail's limits: everything stops this long, doubling to the
    /// ceiling (copy.md section 6).
    pub limited_first: Duration,
    pub limited_max: Duration,
    /// How often a resume from suspend is looked for.
    pub suspend_check: Duration,
    /// A bug, or what only the user can mend: tried again this late.
    pub retry_error: Duration,
    /// The disk refused: the copy tried again this late.
    pub disk_retry: Duration,
}

impl Default for Schedule {
    fn default() -> Schedule {
        const MIN: u64 = 60;
        Schedule {
            idle_renew: Duration::from_secs(30),
            gather: Duration::from_secs(2),
            regular: Duration::from_secs(3 * MIN),
            sweep: Duration::from_secs(5 * MIN),
            others: Duration::from_secs(10 * MIN),
            on_demand: Duration::from_secs(30 * MIN),
            heartbeat: Duration::from_secs(4 * MIN),
            backoff_first: Duration::from_secs(2),
            backoff_max: Duration::from_secs(5 * MIN),
            crowded_poll: Duration::from_secs(2 * MIN),
            crowded_for: Duration::from_secs(60 * MIN),
            limited_first: Duration::from_secs(60 * MIN),
            limited_max: Duration::from_secs(24 * 60 * MIN),
            suspend_check: Duration::from_secs(5),
            retry_error: Duration::from_secs(30 * MIN),
            disk_retry: Duration::from_secs(5 * MIN),
        }
    }
}

/// What the user did, for the runner.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Control {
    /// Catch up now: the window opened an account on demand (Sprint 5).
    CatchUp,
    /// The copy's state changed in the store (`start_copy`, pause,
    /// resume): read it again.
    CopyChanged,
    /// The user signed in again: try.
    SignedInAgain,
    /// Stop: connections logged out, then [`Runner::run`] returns.
    Stop,
}

/// What the account is doing (copy.md section 10's `state`; its words
/// where they come from the server or the sign-in). Warnings and the
/// copy's counts are the store's.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum State {
    WaitingToStart,
    Connecting,
    Copying,
    /// The user paused the copy: new mail and changes still come.
    Paused,
    /// The budget is spent, or Gmail paused downloads: nothing more
    /// before `resumes_at` (UTC seconds), new mail aside for the budget.
    Limited {
        resumes_at: i64,
        words: Option<Words>,
    },
    UpToDate,
    Offline {
        words: Words,
    },
    NeedsSignIn {
        words: Words,
    },
    Unavailable {
        words: Words,
    },
    DiskFull,
    /// A bug of ours, or what only the user can mend.
    Error {
        words: Words,
    },
    /// The server said to try again later ("too many connections", a
    /// certificate): connecting again, in these words.
    Retrying {
        words: Words,
    },
}

/// A runner's settings.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct RunSettings {
    /// Bytes per rolling 24 hours (`daily-budget-mb`).
    pub budget: u64,
    pub schedule: Schedule,
    /// Who the mail is for, and its server: each message's facts.
    pub account: owl_facts::Account,
}

/// One account's sync.
pub struct Runner<S, C, I> {
    opener: Mutex<Opener<I>>,
    storage: S,
    clock: C,
    settings: RunSettings,
    presence: Presence,
    /// The account's name and address, for the words of its states.
    name: String,
    address: String,
    /// The user signed in again: the opener is told at its next try.
    signed_in_again: AtomicBool,
    /// Messages the user wants whole now, served by *work*'s session.
    wanted: Wanted,
}

impl<S, C, I> std::fmt::Debug for Runner<S, C, I> {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_struct("Runner")
            .field("settings", &self.settings)
            .finish_non_exhaustive()
    }
}

/// What the runner's three parts share, in one task.
struct Shared<'a> {
    state: &'a watch::Sender<State>,
    stop: watch::Sender<bool>,
    /// Resumes from suspend seen, counted.
    suspends: watch::Sender<u64>,
    /// Whether *watch* is wanted now.
    watching: watch::Sender<bool>,
    /// *Watch* heard of a change.
    woken: AtomicBool,
    wake: Notify,
    /// *Watch* was refused for too many connections.
    crowded: AtomicBool,
    /// When *watch* last found the link dead: *work*'s connection, idle
    /// since, is taken as dead too (#84).
    link_lost: watch::Sender<Option<Instant>>,
}

impl Shared<'_> {
    fn set(&self, state: State) {
        self.state.send_if_modified(|now| {
            if *now == state {
                false
            } else {
                *now = state;
                true
            }
        });
    }

    fn stopping(&self) -> bool {
        *self.stop.borrow()
    }

    fn wake(&self) {
        self.woken.store(true, Ordering::SeqCst);
        self.wake.notify_one();
    }

    /// *Watch* found the link dead: *work* is told, wherever it rests.
    fn lose_link(&self) {
        self.link_lost.send_replace(Some(Instant::now()));
        self.wake.notify_one();
    }

    /// Whether *watch* found the link dead after `last_used`, when *work*'s
    /// connection last answered.
    fn link_lost_since(&self, last_used: Instant) -> bool {
        self.link_lost.borrow().is_some_and(|at| at >= last_used)
    }
}

/// What *work* keeps across its sessions.
struct Work {
    backoff: Backoff,
    /// Every flag and label read again at the next catch-up: at start,
    /// after a break, never after a planned renewal.
    full: bool,
    /// The last session ended as planned: no state shown for the new one.
    planned: bool,
    due: Due,
    /// The copy has more to do in this session.
    copy_more: bool,
    copy_wait: CopyWait,
    /// Not before this, a new connection.
    reconnect_at: Option<Instant>,
    limit: Limit,
    crowded_until: Option<Instant>,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum CopyWait {
    None,
    /// The budget: UTC seconds.
    Budget(i64),
    /// The disk refused: UTC seconds.
    Disk(i64),
}

/// Gmail's limits: an hour, doubling to a day, never a tight retry.
struct Limit {
    until: Option<Instant>,
    next: Duration,
    first: Duration,
    max: Duration,
}

impl Limit {
    fn hit(&mut self, at_least: Instant) {
        let until = (Instant::now() + self.next).max(at_least);
        self.until = Some(until);
        self.next = (self.next * 2).min(self.max);
        tracing::warn!(
            for_secs = (until - Instant::now()).as_secs(),
            "the server limits the account: everything waits"
        );
    }

    fn passed(&mut self) {
        self.next = self.first;
    }
}

/// How a session ended.
enum End {
    /// Connect again (after `Work::reconnect_at`, if set).
    Again,
    Stop,
    /// The store's thread is gone.
    Gone,
}

/// What a wait ended on.
enum Waited {
    Time,
    Control,
    Stop,
}

impl<S: Storage, C: Clock, I: SignIn + Send + Sync> Runner<S, C, I> {
    pub fn new(opener: Opener<I>, storage: S, clock: C, settings: RunSettings) -> Self {
        let presence = opener.account().presence;
        let (name, address) = (
            opener.account().name.clone(),
            opener.account().address.clone(),
        );
        Runner {
            opener: Mutex::new(opener),
            storage,
            clock,
            settings,
            presence,
            name,
            address,
            signed_in_again: AtomicBool::new(false),
            wanted: Wanted::default(),
        }
    }

    /// Serves `wanted`, the queue the background process asks on, instead
    /// of a queue of its own.
    pub fn wanting(mut self, wanted: Wanted) -> Self {
        self.wanted = wanted;
        self
    }

    /// A new session, the opener told first if the user signed in again.
    /// Boxed, so its future is known `Send` here (rust-lang/rust#102211).
    fn open(&self) -> Pin<Box<dyn Future<Output = Result<Opened, Stopped>> + Send + '_>> {
        Box::pin(async move {
            let mut opener = self.opener.lock().await;
            if self.signed_in_again.swap(false, Ordering::SeqCst) {
                opener.signed_in_again();
            }
            opener.open().await
        })
    }

    /// The account as last signed in, GNOME's id as found (copy.md
    /// section 5), for the configuration; `None` while it signs in, which
    /// is not waited for.
    pub fn account(&self) -> Option<Account> {
        self.opener
            .try_lock()
            .ok()
            .map(|opener| opener.account().clone())
    }

    /// Runs until [`Control::Stop`] (or the controls' sender is dropped),
    /// telling what it does on `state`.
    pub async fn run(
        &self,
        mut controls: mpsc::UnboundedReceiver<Control>,
        state: &watch::Sender<State>,
    ) {
        let shared = Shared {
            state,
            stop: watch::Sender::new(false),
            suspends: watch::Sender::new(0),
            watching: watch::Sender::new(false),
            woken: AtomicBool::new(false),
            wake: Notify::new(),
            crowded: AtomicBool::new(false),
            link_lost: watch::Sender::new(None),
        };
        let work = async {
            self.work(&shared, &mut controls).await;
            shared.watching.send_replace(false);
            shared.stop.send_replace(true);
        };
        tokio::join!(work, self.watch(&shared), self.monitor(&shared));
        tracing::info!("sync stopped");
    }

    fn schedule(&self) -> &Schedule {
        &self.settings.schedule
    }

    fn on_demand(&self) -> bool {
        self.presence == Presence::OnDemand
    }

    fn copy_settings(&self) -> Settings {
        Settings {
            budget: self.settings.budget,
            account: self.settings.account.clone(),
        }
    }

    // --- work ---

    async fn work(&self, sh: &Shared<'_>, controls: &mut mpsc::UnboundedReceiver<Control>) {
        // A copy done runs again only for what a stop left by its headers.
        let copy_more = self
            .storage
            .run(|s| -> Result<bool, owl_store::StoreError> {
                Ok(s.sync_state()?.phase != CopyPhase::Done || !s.queue(None, 1, 1)?.is_empty())
            })
            .await
            .map_or(true, |more| more.unwrap_or(true));
        let now = Instant::now();
        let sched = *self.schedule();
        let mut w = Work {
            backoff: Backoff::new(&sched),
            full: true,
            planned: false,
            due: Due::start(now, &sched, self.on_demand()),
            copy_more,
            copy_wait: CopyWait::None,
            reconnect_at: None,
            limit: Limit {
                until: None,
                next: sched.limited_first,
                first: sched.limited_first,
                max: sched.limited_max,
            },
            crowded_until: None,
        };
        loop {
            if sh.stopping() {
                return;
            }
            let state = match self.storage.run(|s| s.sync_state()).await {
                Ok(Ok(state)) => state,
                Ok(Err(e)) => {
                    tracing::error!(error = %e, "reading the copy's state");
                    sh.set(State::Error {
                        words: Words::new(format!("The store cannot be read: {e}")),
                    });
                    match self
                        .wait(
                            sh,
                            controls,
                            &mut w,
                            Some(Instant::now() + sched.retry_error),
                        )
                        .await
                    {
                        Waited::Stop => return,
                        _ => continue,
                    }
                }
                Err(Gone) => return,
            };
            if state.phase == CopyPhase::NotStarted {
                sh.watching.send_replace(false);
                sh.set(State::WaitingToStart);
                match self.wait(sh, controls, &mut w, None).await {
                    Waited::Stop => return,
                    _ => continue,
                }
            }
            if let Some(until) = w.limit.until {
                if until > Instant::now() {
                    sh.watching.send_replace(false);
                    sh.set(State::Limited {
                        resumes_at: self.utc_of(until),
                        words: None,
                    });
                    match self.wait(sh, controls, &mut w, Some(until)).await {
                        Waited::Stop => return,
                        _ => continue,
                    }
                }
                w.limit.until = None;
            }
            if let Some(at) = w.reconnect_at {
                if at > Instant::now() {
                    match self.wait(sh, controls, &mut w, Some(at)).await {
                        Waited::Stop => return,
                        Waited::Time => {}
                        Waited::Control => continue,
                    }
                }
                w.reconnect_at = None;
            }
            if self.on_demand()
                && !w.full
                && w.due.all > Instant::now()
                && !w.copy_more
                && !self.wanted.is_waiting()
            {
                // Nothing to do before the next catch-up: no connection.
                sh.set(self.resting(&w, state.paused));
                let at = w.due.all;
                match self.wait(sh, controls, &mut w, Some(at)).await {
                    Waited::Stop => return,
                    _ => continue,
                }
            }
            if !w.planned {
                sh.set(State::Connecting);
            }
            let opened = self.open().await;
            match opened {
                Ok(opened) => {
                    w.planned = false;
                    match self.session(sh, controls, &mut w, opened).await {
                        End::Again => {}
                        End::Stop | End::Gone => return,
                    }
                }
                Err(stopped) => {
                    w.planned = false;
                    if let Waited::Stop = self.stopped(sh, controls, &mut w, stopped).await {
                        return;
                    }
                }
            }
        }
    }

    /// No session: says why, and waits as the reason asks.
    async fn stopped(
        &self,
        sh: &Shared<'_>,
        controls: &mut mpsc::UnboundedReceiver<Control>,
        w: &mut Work,
        stopped: Stopped,
    ) -> Waited {
        let sched = *self.schedule();
        let now = Instant::now();
        w.full = true;
        // No session: *watch* waits for one, so one backoff paces the
        // account's tries.
        sh.watching.send_replace(false);
        match stopped {
            Stopped::NeedsSignIn { words } => {
                // No network work at all until the user signed in again
                // (SYNC-70): the copy stays readable.
                sh.watching.send_replace(false);
                sh.set(State::NeedsSignIn { words });
                loop {
                    match self.wait(sh, controls, w, None).await {
                        Waited::Stop => return Waited::Stop,
                        _ if self.signed_in_again.load(Ordering::SeqCst) => {
                            return Waited::Control;
                        }
                        _ => {}
                    }
                }
            }
            Stopped::Unavailable { words } => {
                sh.set(State::Unavailable { words });
                let delay = w.backoff.next(Duration::ZERO);
                self.wait(sh, controls, w, Some(now + delay)).await
            }
            Stopped::UserAction { words } | Stopped::Bug { words } => {
                sh.set(State::Error { words });
                self.wait(sh, controls, w, Some(now + sched.retry_error))
                    .await
            }
            Stopped::Retry {
                after,
                crowded,
                words,
            } => {
                if crowded {
                    w.crowded_until = Some(now + sched.crowded_for);
                    sh.watching.send_replace(false);
                }
                sh.set(State::Retrying { words });
                let delay = w.backoff.next(after);
                self.wait(sh, controls, w, Some(now + delay)).await
            }
            Stopped::Limited { until, words } => {
                w.limit.hit(until);
                sh.watching.send_replace(false);
                let until = w.limit.until.unwrap_or(until);
                sh.set(State::Limited {
                    resumes_at: self.utc_of(until),
                    words: Some(words),
                });
                self.wait(sh, controls, w, Some(until)).await
            }
            Stopped::Offline { words } => {
                sh.set(State::Offline { words });
                let delay = w.backoff.next(Duration::ZERO);
                self.wait(sh, controls, w, Some(now + delay)).await
            }
        }
    }

    /// One *work* session, until it ends.
    async fn session(
        &self,
        sh: &Shared<'_>,
        controls: &mut mpsc::UnboundedReceiver<Control>,
        w: &mut Work,
        opened: Opened,
    ) -> End {
        let Opened {
            mut session,
            renew_at,
            expires_at,
        } = opened;
        let sched = *self.schedule();
        let gmail = session.is_gmail();
        let idle = session.has("IDLE");
        let catch = CatchUp::new(&self.storage, &self.clock, self.copy_settings());
        let mut suspends = sh.suspends.subscribe();
        // The resumes counted when the session began: one more, and its
        // sockets may be dead.
        let resumed = *suspends.borrow_and_update();
        let mut stop = sh.stop.subscribe();
        // *Watch* finding the link dead ends a command that hears nothing.
        let mut lost = sh.link_lost.subscribe();
        let heard = session.heard();
        let silence = session.timeouts().done;
        let mut last_used = Instant::now();
        let mut woken_at: Option<Instant> = None;
        // The UIDNEXT a paused rest last woke for: once, so mail All Mail
        // never gives cannot keep it from idling.
        let mut woke_for: Option<u32> = None;
        loop {
            let now = Instant::now();
            let state = match self.storage.run(|s| s.sync_state()).await {
                Ok(Ok(state)) => state,
                Ok(Err(e)) => {
                    tracing::error!(error = %e, "reading the copy's state");
                    let _ = session.logout().await;
                    w.reconnect_at = Some(now + sched.retry_error);
                    return End::Again;
                }
                Err(Gone) => return End::Gone,
            };
            if state.phase == CopyPhase::NotStarted {
                let _ = session.logout().await;
                return End::Again;
            }
            if sh.crowded.swap(false, Ordering::SeqCst) {
                w.crowded_until = Some(now + sched.crowded_for);
            }
            let crowded = w.crowded_until.is_some_and(|t| t > now);
            // A paused or on-demand account holds one connection at most.
            let watching = !self.on_demand() && !state.paused && !crowded && idle;
            sh.watching
                .send_if_modified(|on| std::mem::replace(on, watching) != watching);

            if sh.stopping() {
                let _ = session.logout().await;
                return End::Stop;
            }
            if *sh.suspends.borrow() != resumed {
                // The sockets may be dead: closed, never a LOGOUT.
                drop(session);
                w.full = true;
                return End::Again;
            }
            if sh.link_lost_since(last_used) {
                // Both connections share the network: this one, silent
                // since, is closed too, never a LOGOUT, and the account
                // says whether the server can still be reached.
                tracing::info!("the watch connection found the link dead: reconnecting");
                drop(session);
                w.full = true;
                return End::Again;
            }
            if renew_at.is_some_and(|r| now >= r) {
                tracing::info!("renewing the work connection before its token ends");
                let _ = session.logout().await;
                w.planned = true;
                return End::Again;
            }
            if sh.woken.swap(false, Ordering::SeqCst) {
                woken_at.get_or_insert(now);
            }
            if self.wanted.is_waiting() {
                let copy = Copy::new(&self.storage, &self.clock, self.copy_settings());
                let served = tokio::select! {
                    served = self.wanted.serve(&copy, &mut session, gmail) => Some(served),
                    () = interrupted(&mut suspends, &mut stop) => None,
                    () = link_lost(&mut lost, last_used, &heard, silence) => None,
                };
                match served {
                    None => {
                        drop(session);
                        w.full = true;
                        return End::Again;
                    }
                    Some(Err(e)) => return self.failed(sh, w, e, expires_at, session),
                    Some(Ok(())) => last_used = Instant::now(),
                }
                continue;
            }

            let which = w.due.pick(
                now,
                woken_at,
                &sched,
                gmail,
                self.on_demand(),
                crowded,
                w.full,
            );
            if let Some(which) = which {
                let full = w.full;
                let ran = tokio::select! {
                    ran = catch.run(&mut session, which, full) => Some(ran),
                    () = interrupted(&mut suspends, &mut stop) => None,
                    () = link_lost(&mut lost, last_used, &heard, silence) => None,
                };
                let Some(ran) = ran else {
                    drop(session);
                    w.full = true;
                    return End::Again;
                };
                match ran {
                    Ok(caught) => {
                        tracing::debug!(?which, ?caught, "catch-up done");
                        if which == Which::All {
                            w.full = false;
                        }
                        if caught.left_headers || caught.unwalked {
                            w.copy_more = true;
                        }
                        if which != Which::Others {
                            woken_at = None;
                        }
                        w.due
                            .done(which, Instant::now(), &sched, gmail, self.on_demand());
                        w.limit.passed();
                        w.backoff.reset();
                        last_used = Instant::now();
                        if caught.new > 0 || caught.changed > 0 || caught.gone > 0 {
                            tracing::info!(
                                new = caught.new,
                                changed = caught.changed,
                                gone = caught.gone,
                                "caught up"
                            );
                        }
                    }
                    Err(e) => return self.failed(sh, w, e, expires_at, session),
                }
                continue;
            }

            let copy_ready = match w.copy_wait {
                CopyWait::None => true,
                CopyWait::Budget(at) | CopyWait::Disk(at) => self.clock.now() >= at,
            };
            if w.copy_more && !state.paused && copy_ready {
                w.copy_wait = CopyWait::None;
                sh.set(State::Copying);
                let next_due = w
                    .due
                    .next(woken_at, &sched, gmail, self.on_demand(), crowded);

                let yield_when = || {
                    sh.woken.load(Ordering::SeqCst)
                        || self.wanted.is_waiting()
                        || Instant::now() >= next_due
                        || renew_at.is_some_and(|r| Instant::now() >= r)
                        || *sh.stop.borrow()
                        || *sh.suspends.borrow() != resumed
                };
                let copy = Copy::new(&self.storage, &self.clock, self.copy_settings())
                    .yielding(&yield_when);
                let ran = tokio::select! {
                    ran = copy.run(&mut session) => Some(ran),
                    () = interrupted(&mut suspends, &mut stop) => None,
                    () = link_lost(&mut lost, last_used, &heard, silence) => None,
                };
                let Some(ran) = ran else {
                    drop(session);
                    w.full = true;
                    return End::Again;
                };
                last_used = Instant::now();
                if ran.is_ok() {
                    w.backoff.reset();
                }
                match ran {
                    Ok(Outcome::Yielded) => {}
                    Ok(Outcome::Done | Outcome::Incomplete(_)) => {
                        tracing::info!("the copy has nothing more to fetch");
                        w.copy_more = false;
                    }
                    Ok(Outcome::Paused | Outcome::WaitingToStart) => w.copy_more = false,
                    Ok(Outcome::Limited { resumes_at }) => {
                        w.copy_wait = CopyWait::Budget(resumes_at);
                    }
                    Ok(Outcome::DiskFull) => {
                        w.copy_wait =
                            CopyWait::Disk(self.clock.now() + sched.disk_retry.as_secs() as i64);
                    }
                    Err(e) => return self.failed(sh, w, e, expires_at, session),
                }
                continue;
            }

            if self.on_demand() {
                // Nothing more to do: the connection is closed until the
                // next catch-up.
                let _ = session.logout().await;
                w.planned = true;
                sh.set(self.resting(w, state.paused));
                return End::Again;
            }

            // At rest, until something is due.
            sh.set(self.resting(w, state.paused));
            let mut deadline = w.due.next(woken_at, &sched, gmail, false, crowded);
            deadline = deadline.min(last_used + sched.heartbeat);
            if let Some(r) = renew_at {
                deadline = deadline.min(r);
            }
            let copy_at = match w.copy_wait {
                CopyWait::Budget(at) | CopyWait::Disk(at) if w.copy_more && !state.paused => {
                    Some(at)
                }
                _ => None,
            };
            let mut control = None;
            if state.paused && idle && !crowded {
                // Paused, the account holds this one connection (copy.md
                // section 7), which idles on INBOX itself: new mail and
                // changes still come within seconds.
                let examined = match session.examine("INBOX").await {
                    Ok(examined) => examined,
                    Err(e) => return self.failed(sh, w, CopyError::Imap(e), expires_at, session),
                };
                if examined.uid_next != woke_for && self.inbox_moved(&examined).await {
                    // Mail that came since the last catch-up is in this
                    // EXAMINE's counts, and IDLE tells only of what comes
                    // after it: caught up first (#61).
                    woke_for = examined.uid_next;
                    woken_at.get_or_insert(now);
                    continue;
                }
                let leave = async {
                    tokio::select! {
                        c = controls.recv() => control = Some(c.unwrap_or(Control::Stop)),
                        () = sh.wake.notified() => {}
                        () = self.wanted.asked() => {}
                        () = sleep_until(deadline.into()) => {}
                        () = interrupted(&mut suspends, &mut stop) => {}
                    }
                };
                tokio::pin!(leave);
                // IDLE taken again after each check of the link, without
                // examining INBOX again, until something is due.
                let idled = loop {
                    match session.idle(sched.idle_renew, leave.as_mut()).await {
                        Ok(idled) => {
                            // A `DONE` answered: the link is alive. Timed
                            // out, `leave` has not ended: it can wait on.
                            last_used = Instant::now();
                            if idled != Idled::TimedOut || last_used >= deadline {
                                break Ok(idled);
                            }
                        }
                        Err(e) => break Err(e),
                    }
                };
                match idled {
                    Ok(Idled::Changed(_)) => sh.woken.store(true, Ordering::SeqCst),
                    Ok(_) => {}
                    Err(e) => return self.failed(sh, w, CopyError::Imap(e), expires_at, session),
                }
            } else {
                tokio::select! {
                    c = controls.recv() => control = Some(c.unwrap_or(Control::Stop)),
                    () = sh.wake.notified() => {}
                    () = self.wanted.asked() => {}
                    () = sleep_until(deadline.into()) => {}
                    () = sleep_until_utc(&self.clock, copy_at) => {}
                    () = interrupted(&mut suspends, &mut stop) => {}
                }
            }
            if let Some(control) = control
                && self.control(control, w)
            {
                let _ = session.logout().await;
                return End::Stop;
            }
            if Instant::now() >= last_used + sched.heartbeat {
                // An idle work connection: a dead link is found within
                // the answer's timeout.
                let beat = tokio::select! {
                    beat = session.noop() => Some(beat),
                    () = interrupted(&mut suspends, &mut stop) => None,
                    () = link_lost(&mut lost, last_used, &heard, silence) => None,
                };
                match beat {
                    Some(Ok(_)) => last_used = Instant::now(),
                    Some(Err(e)) => {
                        return self.failed(sh, w, CopyError::Imap(e), expires_at, session);
                    }
                    None => {}
                }
            }
        }
    }

    /// What the account shows when nothing runs.
    fn resting(&self, w: &Work, paused: bool) -> State {
        match w.copy_wait {
            CopyWait::Budget(at) if w.copy_more && !paused => State::Limited {
                resumes_at: at,
                words: None,
            },
            CopyWait::Disk(_) if w.copy_more => State::DiskFull,
            _ if paused => State::Paused,
            _ => State::UpToDate,
        }
    }

    /// A session's error: what the account does about it (SYNC-52).
    fn failed(
        &self,
        sh: &Shared<'_>,
        w: &mut Work,
        error: CopyError,
        expires_at: Option<Instant>,
        session: ReadSession,
    ) -> End {
        let sched = *self.schedule();
        let now = Instant::now();
        // The connection is not trusted any more: closed, no LOGOUT.
        drop(session);
        let e = match error {
            CopyError::Gone => return End::Gone,
            CopyError::Store(e) => {
                tracing::error!(error = %e, "the store refused the sync");
                sh.set(State::Error {
                    words: Words::new(format!("The store refused a write: {e}")),
                });
                w.reconnect_at = Some(now + sched.retry_error);
                return End::Again;
            }
            CopyError::Unusable(what) => {
                tracing::error!(what, "the server's answer is not usable");
                sh.set(State::Error {
                    words: Words::new(format!("The server's answer is not usable: {what}.")),
                });
                w.reconnect_at = Some(now + sched.retry_error);
                return End::Again;
            }
            CopyError::Imap(e) => e,
        };
        if planned_close(&e, expires_at) {
            tracing::info!("the server closed the session at its token's end, as planned");
            w.planned = true;
            return End::Again;
        }
        tracing::warn!(error = %e, "the work connection ended");
        sh.watching.send_replace(false);
        match e.class() {
            Class::Retry { after } => {
                if *e.kind() == Kind::TooManyConnections {
                    w.crowded_until = Some(now + sched.crowded_for);
                }
                w.full = true;
                w.reconnect_at = Some(now + w.backoff.next(after));
            }
            Class::Reauth | Class::Moot => {
                w.full = true;
                w.reconnect_at = Some(now + w.backoff.next(Duration::ZERO));
            }
            Class::Limited { at_least } => {
                w.limit.hit(now + at_least);
                w.full = true;
            }
            Class::UserAction(_) | Class::Bug => {
                let words = match e.class() {
                    Class::UserAction(_) => words::imap_off(&self.address),
                    _ => words::bug(&self.name, &e.to_string()),
                };
                sh.set(State::Error { words });
                w.full = true;
                w.reconnect_at = Some(now + sched.retry_error);
            }
        }
        End::Again
    }

    /// Takes in a control; whether it says to stop.
    fn control(&self, control: Control, w: &mut Work) -> bool {
        tracing::debug!(?control, "control");
        match control {
            Control::Stop => return true,
            Control::CatchUp => w.due.all = Instant::now(),
            Control::CopyChanged => {
                w.copy_more = true;
                w.copy_wait = CopyWait::None;
            }
            Control::SignedInAgain => {
                self.signed_in_again.store(true, Ordering::SeqCst);
                w.reconnect_at = None;
            }
        }
        false
    }

    /// Waits until `until` (for ever without), a control, or the stop.
    /// Boxed, so its future is known `Send` here, where the compiler can
    /// see it (rust-lang/rust#102211).
    fn wait<'a>(
        &'a self,
        sh: &'a Shared<'_>,
        controls: &'a mut mpsc::UnboundedReceiver<Control>,
        w: &'a mut Work,
        until: Option<Instant>,
    ) -> Pin<Box<dyn Future<Output = Waited> + Send + 'a>> {
        let mut stop = sh.stop.subscribe();
        Box::pin(async move {
            let control = tokio::select! {
                c = controls.recv() => Some(c.unwrap_or(Control::Stop)),
                () = sleep_until_instant(until) => None,
                () = until_true(&mut stop) => Some(Control::Stop),
                // A message wanted whole: a session for it, if one may be.
                () = self.wanted.asked() => return Waited::Control,
            };
            let Some(control) = control else {
                return Waited::Time;
            };
            if self.control(control, w) {
                Waited::Stop
            } else {
                Waited::Control
            }
        })
    }

    /// A monotonic instant to come, in UTC seconds for people.
    fn utc_of(&self, at: Instant) -> i64 {
        self.clock.now() + at.saturating_duration_since(Instant::now()).as_secs() as i64
    }

    /// Whether INBOX holds mail its last catch-up did not see, by the
    /// UIDNEXT an EXAMINE just gave. A mailbox not located yet is the
    /// copy's.
    async fn inbox_moved(&self, examined: &Examined) -> bool {
        let Some(next) = examined.uid_next else {
            return false;
        };
        let checkpoint = self.storage.run(|s| s.checkpoint("INBOX")).await;
        match checkpoint {
            Ok(Ok(Some(cp))) => {
                let validity = cp.validity.map(|v| v.0.get());
                validity.is_some()
                    && (validity != examined.uid_validity || cp.uid_next.is_none_or(|n| n < next))
            }
            Ok(Ok(None)) | Err(Gone) => false,
            Ok(Err(e)) => {
                tracing::error!(error = %e, "reading INBOX's checkpoints");
                false
            }
        }
    }

    // --- watch ---

    /// The *watch* connection: IDLE on INBOX, left and taken again every
    /// `idle_renew` to prove the link, and renewed before its token ends;
    /// each change wakes *work*, and a dead link closes *work*'s too.
    async fn watch(&self, sh: &Shared<'_>) {
        let sched = *self.schedule();
        let mut backoff = Backoff::new(&sched);
        let mut watching = sh.watching.subscribe();
        let mut stop = sh.stop.subscribe();
        let mut suspends = sh.suspends.subscribe();
        let mut first = true;
        loop {
            tokio::select! {
                () = until_true(&mut watching) => {}
                () = until_true(&mut stop) => return,
            }
            if sh.stopping() {
                return;
            }
            let opened = tokio::select! {
                opened = async { self.open().await } => Some(opened),
                () = until_true(&mut stop) => None,
            };
            let Some(opened) = opened else { return };
            let Opened {
                mut session,
                renew_at,
                expires_at,
            } = match opened {
                Ok(opened) => opened,
                Err(stopped) => {
                    if matches!(stopped, Stopped::Retry { crowded: true, .. }) {
                        sh.crowded.store(true, Ordering::SeqCst);
                        sh.wake.notify_one();
                    }
                    let delay = match stopped {
                        Stopped::Retry { after, .. } => backoff.next(after),
                        Stopped::Limited { until, .. } => {
                            until.saturating_duration_since(Instant::now())
                        }
                        Stopped::Offline { .. } => backoff.next(Duration::ZERO),
                        _ => sched.backoff_max,
                    };
                    tokio::select! {
                        () = tokio::time::sleep(delay) => {}
                        () = until_true(&mut stop) => return,
                    }
                    continue;
                }
            };
            suspends.mark_unchanged();
            let examined = match session.examine("INBOX").await {
                Ok(examined) => examined,
                Err(e) => {
                    tracing::warn!(error = %e, "the watch connection cannot examine INBOX");
                    drop(session);
                    if link_broke(&e) {
                        sh.lose_link();
                    }
                    tokio::select! {
                        () = tokio::time::sleep(backoff.next(Duration::ZERO)) => {}
                        () = until_true(&mut stop) => return,
                    }
                    continue;
                }
            };
            backoff.reset();
            // What came while it was away, or since *work*'s last catch-up:
            // IDLE tells only of what comes after this EXAMINE (#61).
            if !first || self.inbox_moved(&examined).await {
                sh.wake();
            }
            first = false;
            loop {
                let left = renew_at.map_or(sched.idle_renew, |r| {
                    r.saturating_duration_since(Instant::now())
                });
                let max = sched.idle_renew.min(left);
                let mut watching_now = sh.watching.subscribe();
                let mut stop_now = sh.stop.subscribe();
                let leave = async {
                    tokio::select! {
                        () = until_false(&mut watching_now) => {}
                        () = until_true(&mut stop_now) => {}
                    }
                };
                let idled = tokio::select! {
                    idled = session.idle(max, leave) => Some(idled),
                    // The socket may be dead: closed, never a LOGOUT.
                    _ = suspends.changed() => None,
                };
                match idled {
                    None => {
                        drop(session);
                        break;
                    }
                    Some(Ok(Idled::Changed(_))) => {
                        tracing::debug!("IDLE: INBOX changed");
                        sh.wake();
                    }
                    Some(Ok(Idled::TimedOut)) => {
                        if renew_at.is_some_and(|r| Instant::now() >= r) {
                            tracing::info!("renewing the watch connection before its token ends");
                            let _ = session.logout().await;
                            break;
                        }
                    }
                    Some(Ok(Idled::Stopped)) => {
                        let _ = session.logout().await;
                        break;
                    }
                    Some(Err(e)) => {
                        drop(session);
                        if planned_close(&e, expires_at) {
                            tracing::info!(
                                "the server closed the watch at its token's end, as planned"
                            );
                            break;
                        }
                        tracing::warn!(error = %e, "the watch connection ended");
                        if link_broke(&e) {
                            sh.lose_link();
                        }
                        if *e.kind() == Kind::TooManyConnections {
                            sh.crowded.store(true, Ordering::SeqCst);
                            sh.wake.notify_one();
                        }
                        let delay = match e.class() {
                            Class::Retry { after } => backoff.next(after),
                            Class::Limited { at_least } => at_least,
                            _ => backoff.next(Duration::ZERO),
                        };
                        tokio::select! {
                            () = tokio::time::sleep(delay) => {}
                            () = until_true(&mut stop) => return,
                        }
                        break;
                    }
                }
            }
        }
    }

    // --- suspend ---

    /// Looks for resumes from suspend: the boot-time clock ahead of the
    /// monotonic one.
    async fn monitor(&self, sh: &Shared<'_>) {
        let every = self.schedule().suspend_check;
        let mut stop = sh.stop.subscribe();
        let mut last = self.clock.suspended();
        loop {
            tokio::select! {
                () = tokio::time::sleep(every) => {}
                () = until_true(&mut stop) => return,
            }
            let now = self.clock.suspended();
            if now > last + SUSPEND_SLACK {
                tracing::info!(
                    slept_secs = (now - last).as_secs(),
                    "resumed from suspend: closing every connection"
                );
                sh.suspends.send_modify(|n| *n += 1);
                sh.wake.notify_one();
            }
            last = now;
        }
    }
}
