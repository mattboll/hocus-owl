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
use std::time::{Duration, Instant, SystemTime};

use owl_config::{Account, Presence};
use owl_imap::{Class, Examined, Idled, Kind, ReadSession};
use owl_secrets::SignIn;
use owl_store::CopyPhase;
use owl_types::Words;
use tokio::sync::{Mutex, Notify, mpsc, watch};
use tokio::time::sleep_until;

use crate::catch_up::{CatchUp, Which};
use crate::clock::Clock;
use crate::copy::{Copy, CopyError, Outcome, Settings};
use crate::open::{Opened, Opener, Stopped};
use crate::storage::{Gone, Storage};

/// When things happen (copy.md section 7). Tests shrink it.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct Schedule {
    /// IDLE renewed this often (SYNC-60).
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
            idle_renew: Duration::from_secs(25 * MIN),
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
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct RunSettings {
    /// Bytes per rolling 24 hours (`daily-budget-mb`).
    pub budget: u64,
    pub schedule: Schedule,
}

/// One account's sync.
pub struct Runner<S, C, I> {
    opener: Mutex<Opener<I>>,
    storage: S,
    clock: C,
    settings: RunSettings,
    presence: Presence,
    /// The user signed in again: the opener is told at its next try.
    signed_in_again: AtomicBool,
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
        Runner {
            opener: Mutex::new(opener),
            storage,
            clock,
            settings,
            presence,
            signed_in_again: AtomicBool::new(false),
        }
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

    /// The account as last signed in: GNOME's id may have been found
    /// (copy.md section 5), for the configuration.
    pub async fn account(&self) -> Account {
        self.opener.lock().await.account().clone()
    }

    /// The store this runner syncs.
    pub fn storage(&self) -> &S {
        &self.storage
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
            if self.on_demand() && !w.full && w.due.all > Instant::now() && !w.copy_more {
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
            if renew_at.is_some_and(|r| now >= r) {
                tracing::info!("renewing the work connection before its token ends");
                let _ = session.logout().await;
                w.planned = true;
                return End::Again;
            }
            if sh.woken.swap(false, Ordering::SeqCst) {
                woken_at.get_or_insert(now);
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
                        () = sleep_until(deadline.into()) => {}
                        () = interrupted(&mut suspends, &mut stop) => {}
                    }
                };
                match session.idle(sched.idle_renew, leave).await {
                    Ok(idled) => {
                        // A `DONE` answered: the link is alive.
                        last_used = Instant::now();
                        if let Idled::Changed(_) = idled {
                            sh.woken.store(true, Ordering::SeqCst);
                        }
                    }
                    Err(e) => return self.failed(sh, w, CopyError::Imap(e), expires_at, session),
                }
            } else {
                tokio::select! {
                    c = controls.recv() => control = Some(c.unwrap_or(Control::Stop)),
                    () = sh.wake.notified() => {}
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
                sh.set(State::Error {
                    words: Words::new(format!("The connection to the server failed: {e}")),
                });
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

    /// The *watch* connection: IDLE on INBOX, renewed every 25 minutes and
    /// before its token ends; each change wakes *work*.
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

/// The boot-time clock may lead the monotonic one by this much without a
/// suspend.
const SUSPEND_SLACK: Duration = Duration::from_millis(500);

/// How close to its token's end a session closed by the server counts as
/// Gmail closing it then (copy.md section 7: planned).
const EXPIRY_SLACK: Duration = Duration::from_secs(30);

fn planned_close(e: &owl_imap::Error, expires_at: Option<Instant>) -> bool {
    matches!(e.kind(), Kind::Closed | Kind::Offline(_))
        && expires_at.is_some_and(|x| Instant::now() + EXPIRY_SLACK >= x)
}

/// When the catch-ups are due.
#[derive(Debug, Clone, Copy)]
struct Due {
    regular: Instant,
    others: Instant,
    /// Every mailbox: an account on demand only.
    all: Instant,
    /// "Too many connections": INBOX polled.
    inbox: Instant,
}

/// Far enough to never come.
const FAR: Duration = Duration::from_secs(100 * 365 * 24 * 3600);

impl Due {
    fn start(now: Instant, sched: &Schedule, on_demand: bool) -> Due {
        Due {
            regular: now + sched.regular.min(sched.sweep),
            others: now + sched.others,
            all: if on_demand { now } else { now + FAR },
            inbox: now + sched.crowded_poll,
        }
    }

    #[allow(clippy::too_many_arguments)]
    fn pick(
        &self,
        now: Instant,
        woken_at: Option<Instant>,
        sched: &Schedule,
        gmail: bool,
        on_demand: bool,
        crowded: bool,
        full: bool,
    ) -> Option<Which> {
        if full || self.all <= now {
            return Some(Which::All);
        }
        if on_demand {
            return None;
        }
        if woken_at.is_some_and(|t| now >= t + sched.gather) {
            return Some(Which::Inbox);
        }
        if self.regular <= now {
            return Some(Which::Regular);
        }
        if gmail && self.others <= now {
            return Some(Which::Others);
        }
        if crowded && self.inbox <= now {
            return Some(Which::Inbox);
        }
        None
    }

    fn next(
        &self,
        woken_at: Option<Instant>,
        sched: &Schedule,
        gmail: bool,
        on_demand: bool,
        crowded: bool,
    ) -> Instant {
        let mut next = self.all;
        if on_demand {
            return next;
        }
        next = next.min(self.regular);
        if gmail {
            next = next.min(self.others);
        }
        if crowded {
            next = next.min(self.inbox);
        }
        if let Some(t) = woken_at {
            next = next.min(t + sched.gather);
        }
        next
    }

    fn done(&mut self, which: Which, now: Instant, sched: &Schedule, gmail: bool, on_demand: bool) {
        let regular = if gmail { sched.regular } else { sched.sweep };
        match which {
            Which::All => {
                self.regular = now + regular;
                self.others = now + sched.others;
                self.inbox = now + sched.crowded_poll;
                self.all = if on_demand {
                    now + sched.on_demand
                } else {
                    now + FAR
                };
            }
            Which::Regular => {
                self.regular = now + regular;
                self.inbox = now + sched.crowded_poll;
            }
            Which::Inbox => self.inbox = now + sched.crowded_poll,
            Which::Others => self.others = now + sched.others,
        }
    }
}

/// Reconnection's delays: doubling from the first to the ceiling, ±20%
/// jitter, on the monotonic clock.
#[derive(Debug)]
struct Backoff {
    next: Duration,
    first: Duration,
    max: Duration,
    seed: u64,
}

impl Backoff {
    fn new(sched: &Schedule) -> Backoff {
        let seed = SystemTime::now()
            .duration_since(SystemTime::UNIX_EPOCH)
            .map_or(0x9e37_79b9, |d| d.as_nanos() as u64)
            | 1;
        Backoff {
            next: sched.backoff_first,
            first: sched.backoff_first,
            max: sched.backoff_max,
            seed,
        }
    }

    /// The next delay, at least `at_least`.
    fn next(&mut self, at_least: Duration) -> Duration {
        // xorshift64: jitter needs no more.
        self.seed ^= self.seed << 13;
        self.seed ^= self.seed >> 7;
        self.seed ^= self.seed << 17;
        let factor = 0.8 + (self.seed % 1_000) as f64 / 1_000.0 * 0.4;
        let delay = self.next.mul_f64(factor);
        self.next = (self.next * 2).min(self.max);
        delay.max(at_least)
    }

    fn reset(&mut self) {
        self.next = self.first;
    }
}

/// Resolves once a stop or a resume from suspend is heard.
async fn interrupted(suspends: &mut watch::Receiver<u64>, stop: &mut watch::Receiver<bool>) {
    tokio::select! {
        _ = suspends.changed() => {}
        () = until_true(stop) => {}
    }
}

/// Resolves once the value is true; never when its sender is gone.
async fn until_true(rx: &mut watch::Receiver<bool>) {
    while !*rx.borrow_and_update() {
        if rx.changed().await.is_err() {
            std::future::pending::<()>().await;
        }
    }
}

async fn until_false(rx: &mut watch::Receiver<bool>) {
    while *rx.borrow_and_update() {
        if rx.changed().await.is_err() {
            std::future::pending::<()>().await;
        }
    }
}

async fn sleep_until_instant(until: Option<Instant>) {
    match until {
        Some(at) => sleep_until(at.into()).await,
        None => std::future::pending().await,
    }
}

async fn sleep_until_utc<C: Clock>(clock: &C, at: Option<i64>) {
    match at {
        Some(at) => clock.sleep_until(at).await,
        None => std::future::pending().await,
    }
}
