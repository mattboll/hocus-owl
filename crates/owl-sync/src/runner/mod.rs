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
//!
//! Gestures leave on *watch*, a gesture session (triage.md section 3):
//! `DONE`, the records sent, IDLE again, so a gesture never waits for a
//! copy batch. An account holding one connection (on demand, paused,
//! crowded, a server without IDLE) sends on *work*'s, then opened as a
//! gesture session; otherwise *work* keeps the read-only guard. One sends
//! at a time.
//!
//! The Plus tard clock (triage.md section 8) looks at the account's store
//! at start, before anything is sent, then every minute and on each resume
//! from suspend: what is due comes back, a record the sender sends like
//! any other. Due times are instants people chose, on the wall clock: each
//! look reads it afresh, so a suspend or a clock set otherwise is seen at
//! the next look; the looks themselves are paced on the monotonic clock.

use std::collections::HashMap;
use std::future::Future;
use std::pin::Pin;
use std::sync::atomic::{AtomicBool, Ordering};
use std::time::{Duration, Instant};

use owl_config::{Account, Presence};
use owl_imap::{Class, Examined, GestureSession, Idled, Kind, Owned, ReadSession};
use owl_secrets::{SignIn, words};
use owl_store::CopyPhase;
use owl_types::{OutboxId, SendTrouble, Words};
use tokio::sync::{Mutex, Notify, mpsc, watch};

use crate::clock::Clock;
use crate::copy::{CopyError, Settings};
use crate::open::{Opened, Opener, Stopped};
use crate::post::{Lookups, Post};
use crate::send::{Outbox, Sender};
use crate::storage::{Gone, Storage};
use crate::wanted::Wanted;

mod posting;
mod session;
mod timing;

pub use timing::Backoff;
use timing::{
    Due, SUSPEND_SLACK, link_broke, planned_close, sleep_until_instant, until_false, until_true,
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
    /// The Plus tard clock looks at what is due this often.
    pub later_check: Duration,
    /// Envoyer's undo delay: the entry is held this long (writing.md
    /// section 6), from the start again after a restart.
    pub hold: Duration,
    /// A deferred message is rejected after this long.
    pub deferred_for: Duration,
    /// A message sent, or perhaps sent, is looked for where the server
    /// files it (All Mail, a plain server's Sent) this often…
    pub check_every: Duration,
    /// …and, perhaps sent, is not found after this long.
    pub check_for: Duration,
    /// An open draft's base is read in Drafts this often, so that the
    /// phone's version is taken without waiting for an upload (writing.md
    /// section 4).
    pub drafts_every: Duration,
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
            later_check: Duration::from_secs(MIN),
            hold: owl_types::HOLD,
            deferred_for: Duration::from_secs(24 * 60 * MIN),
            check_every: Duration::from_secs(30),
            check_for: Duration::from_secs(5 * MIN),
            drafts_every: Duration::from_secs(MIN),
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
    /// Stop: the copy's batch in flight ends, connections are logged out,
    /// then [`Runner::run`] returns.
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
    /// The opener's account as its last sign-in left it, read without
    /// waiting for a sign-in in progress.
    signed_in_as: std::sync::Mutex<Account>,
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
    /// Rings when a record waits to be sent.
    outbox: Outbox,
    /// Where the account's mail is submitted: its outbox is sent only with
    /// one (Gmail's only, writing.md section 6).
    submit_to: Option<owl_smtp::Server>,
    /// Rings when an outbox entry was written or moved by the user.
    post: Post,
    /// Why the submission server takes nothing now though it answers (no
    /// TLS, no `PLAIN`, its certificate): the account's state says it.
    trouble: watch::Sender<Option<SendTrouble>>,
    /// Message-IDs looked for where the server files its copy (All Mail,
    /// a plain server's Sent), served by *work*.
    lookups: Lookups,
    /// The copies in Envoyés the server refused, by entry: when each may
    /// be appended again (SYNC-22).
    copy_waits: std::sync::Mutex<HashMap<OutboxId, posting::CopyWait>>,
    /// What hocus-owl owns on the account, as the settings say it now: the
    /// gesture sessions' rules. A session opened under other names is opened
    /// again before it sends.
    owned: watch::Receiver<Owned>,
    /// The Plus tard clock's memory between its looks.
    later: std::sync::Mutex<LaterClock>,
    /// True once the background process asks the runner to end without
    /// cutting what is in flight (daily-use.md, sections 3.3 and 3.5).
    drain: watch::Receiver<bool>,
}

/// What the Plus tard clock keeps between its looks.
#[derive(Debug, Default)]
struct LaterClock {
    /// The change feed's seq it read labels up to; `None`: all of them.
    cursor: Option<i64>,
    /// When it last looked, in this run: a time before it was missed.
    looked: Option<i64>,
    /// Today, here, at its last look.
    day: Option<String>,
    /// The day the past Plus tard labels were last tidied.
    tidied: Option<String>,
}

/// *Work*'s connection: read-only beside *watch*, or, when the account holds
/// one connection, a gesture session that also sends.
pub(super) enum Conn {
    Read(Box<ReadSession>),
    /// With what hocus-owl owned when it opened.
    Gestures(Box<GestureSession>, Owned),
}

impl Conn {
    pub(super) fn read(&mut self) -> &mut ReadSession {
        match self {
            Conn::Read(session) => session,
            Conn::Gestures(session, _) => session.read(),
        }
    }

    pub(super) async fn logout(self) -> owl_imap::Result<()> {
        match self {
            Conn::Read(session) => session.logout().await,
            Conn::Gestures(session, _) => session.logout().await,
        }
    }
}

impl<S, C, I> std::fmt::Debug for Runner<S, C, I> {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_struct("Runner")
            .field("settings", &self.settings)
            .finish_non_exhaustive()
    }
}

/// What the runner's four parts (*work*, *watch*, the monitor, the Plus tard
/// clock) share, in one task.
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
    /// Held while records are sent: one sender at a time.
    sending: Mutex<()>,
    /// What stopped *watch*'s sending that only *work* can say: a guard's
    /// refusal or the store's (the account in `error`).
    failed: std::sync::Mutex<Option<CopyError>>,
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
    /// The server had no IDLE at the last session: *work* alone.
    no_idle: bool,
    /// The outbox, as *work* hears it, and whether it is to send.
    outbox: watch::Receiver<u64>,
    send_due: bool,
}

impl Work {
    /// Whether records may wait for *work* to send.
    pub(super) fn outbox_due(&mut self) -> bool {
        if self.outbox.has_changed().unwrap_or(false) {
            self.outbox.mark_unchanged();
            self.send_due = true;
        }
        self.send_due
    }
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

/// How *watch*'s IDLE ended.
enum Watched {
    /// The outbox rang: send, then IDLE again.
    Send,
    /// Log out, and connect again (its token's renewal, or no longer
    /// watched).
    Renew,
    /// The machine slept: closed, never a LOGOUT.
    Suspended,
    /// The server closed it at its token's end, as planned.
    Closed,
    /// Broken: connect again after the backoff, not before this.
    Broke(Duration),
    /// The account is limited: not before this long.
    Limited(Duration),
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
            signed_in_as: std::sync::Mutex::new(opener.account().clone()),
            opener: Mutex::new(opener),
            storage,
            clock,
            settings,
            presence,
            name,
            address,
            signed_in_again: AtomicBool::new(false),
            wanted: Wanted::default(),
            outbox: Outbox::default(),
            submit_to: None,
            post: Post::default(),
            trouble: watch::Sender::new(None),
            lookups: Lookups::default(),
            copy_waits: std::sync::Mutex::default(),
            owned: watch::channel(Owned::default()).1,
            later: std::sync::Mutex::new(LaterClock::default()),
            drain: watch::channel(false).1,
        }
    }

    /// Ends when `drain` turns true, as on [`Control::Stop`], but never
    /// cutting what is in flight (daily-use.md, sections 3.3 and 3.5):
    /// nothing new starts (a copy batch yields, no record and no
    /// submission begins), the record being sent and a submission signed
    /// in finish, then [`Runner::run`] returns. The caller bounds the wait.
    pub fn draining(mut self, drain: watch::Receiver<bool>) -> Self {
        self.drain = drain;
        self
    }

    /// Whether the background process asked it to end.
    pub(super) fn drained(&self) -> bool {
        *self.drain.borrow()
    }

    /// Sends the records `outbox` rings for (the background process rings
    /// it when one is made), instead of an outbox of its own.
    pub fn sending(mut self, outbox: Outbox) -> Self {
        self.outbox = outbox;
        self
    }

    /// Sends the account's outbox to `server` (writing.md section 6),
    /// hearing of new entries by `post`.
    pub fn submitting(mut self, server: owl_smtp::Server, post: Post) -> Self {
        self.submit_to = Some(server);
        self.post = post;
        self
    }

    /// Why the submission server takes nothing now though it answers (no
    /// TLS, no `AUTH PLAIN`, its certificate refused), as the last session
    /// tried found it; `None` once one opens (opening.md section 3.2). The
    /// entries wait, `queued`, on the account's backoff.
    pub fn send_trouble(&self) -> watch::Receiver<Option<SendTrouble>> {
        self.trouble.subscribe()
    }

    /// What hocus-owl owns on the account (Plus tard's roots, the archive
    /// folder, the mark's label), followed as the settings change without
    /// a restart: the gesture sessions' rules.
    pub fn owning(mut self, owned: watch::Receiver<Owned>) -> Self {
        self.owned = owned;
        self
    }

    /// Whether a gesture session opened under `opened` must be opened again
    /// before it sends: the settings named what hocus-owl owns since.
    pub(super) fn owned_since(&self, opened: &Owned) -> bool {
        *self.owned.borrow() != *opened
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
            let opened = opener.open().await;
            self.note_account(&opener);
            opened
        })
    }

    /// What a sign-in found (GNOME's id) kept where [`Runner::account`]
    /// reads it.
    fn note_account(&self, opener: &Opener<I>) {
        *self.signed_in_as.lock().unwrap_or_else(|e| e.into_inner()) = opener.account().clone();
    }

    /// A new gesture session, as [`Runner::open`] opens a reading one, with
    /// what hocus-owl owns as the settings say it now.
    #[allow(clippy::type_complexity)]
    fn open_gestures(
        &self,
    ) -> Pin<Box<dyn Future<Output = Result<(Opened<GestureSession>, Owned), Stopped>> + Send + '_>>
    {
        Box::pin(async move {
            let mut opener = self.opener.lock().await;
            if self.signed_in_again.swap(false, Ordering::SeqCst) {
                opener.signed_in_again();
            }
            let owned = self.owned.borrow().clone();
            let opened = opener.open_gestures(&owned).await;
            self.note_account(&opener);
            Ok((opened?, owned))
        })
    }

    /// *Work*'s session: a gesture session when the account holds this one
    /// connection alone.
    async fn open_work(&self, alone: bool) -> Result<Opened<Conn>, Stopped> {
        if alone {
            let (opened, owned) = self.open_gestures().await?;
            Ok(Opened {
                session: Conn::Gestures(Box::new(opened.session), owned),
                renew_at: opened.renew_at,
                expires_at: opened.expires_at,
            })
        } else {
            let opened = self.open().await?;
            Ok(Opened {
                session: Conn::Read(Box::new(opened.session)),
                renew_at: opened.renew_at,
                expires_at: opened.expires_at,
            })
        }
    }

    /// Sends what waits over `session`, opened under `owned`, one sender
    /// at a time; it stops when the settings name what hocus-owl owns anew.
    async fn send_over(
        &self,
        sh: &Shared<'_>,
        session: &mut GestureSession,
        owned: &Owned,
    ) -> Result<crate::send::Sent, CopyError> {
        let _one = sh.sending.lock().await;
        // A drain lets the record being sent finish, and begins no other.
        let fresh = || !self.owned_since(owned) && !self.drained();
        // The past days' labels, once a day.
        let today = local_day(self.clock.now());
        let tidy = today
            .clone()
            .filter(|t| self.later_clock().tidied.as_ref() != Some(t));
        // The copies in Envoyés a plain server's account owes, each when
        // its time comes.
        let due = |id| self.copy_due(id);
        let sender = Sender::new(&self.storage)
            .while_fresh(&fresh)
            .tidying(tidy)
            .copying(&due);
        let sent = sender.send(session).await;
        let refused = sender.copies_refused();
        if !refused.is_empty() {
            for id in refused {
                self.copy_refused(id);
            }
            // *Settling* rings again when their time comes.
            self.post.ring();
        }
        if let Ok(crate::send::Sent::All) = sent {
            self.later_clock().tidied = today;
        }
        sent
    }

    fn later_clock(&self) -> std::sync::MutexGuard<'_, LaterClock> {
        self.later.lock().unwrap_or_else(|e| e.into_inner())
    }

    /// One look of the Plus tard clock: what is due recorded, and the
    /// outbox rung for it; on a new day, rung too, so the past days'
    /// labels are tidied.
    async fn later_tick(&self) {
        let now = self.clock.now();
        let (since, last) = {
            let clock = self.later_clock();
            (clock.cursor, clock.looked)
        };
        let looked = self
            .storage
            .run(move |s| s.later_tick(now, since, last, &nine_on))
            .await;
        let ring = match looked {
            Ok(Ok(tick)) => {
                let mut clock = self.later_clock();
                clock.cursor = Some(tick.cursor);
                clock.looked = Some(now);
                !tick.returned.is_empty()
            }
            Ok(Err(e)) => {
                tracing::error!(error = %e, "the Plus tard clock could not look");
                false
            }
            Err(Gone) => return,
        };
        let today = local_day(now);
        let new_day = {
            let mut clock = self.later_clock();
            let new = clock.day != today;
            clock.day = today;
            new
        };
        if ring || new_day {
            self.outbox.ring();
        }
    }

    /// The Plus tard clock: every `later_check`, and at once on a resume
    /// from suspend.
    async fn later(&self, sh: &Shared<'_>) {
        let every = self.schedule().later_check;
        let mut stop = sh.stop.subscribe();
        let mut suspends = sh.suspends.subscribe();
        loop {
            tokio::select! {
                () = tokio::time::sleep(every) => {}
                Ok(()) = suspends.changed() => {}
                () = until_true(&mut stop) => return,
            }
            self.later_tick().await;
        }
    }

    /// The account as last signed in, GNOME's id as found (copy.md
    /// section 5), for the configuration. A sign-in in progress (the watch
    /// connection's, often just as the copy turns up to date) is not waited
    /// for, nor does it hide what the last one found.
    pub fn account(&self) -> Account {
        self.signed_in_as
            .lock()
            .unwrap_or_else(|e| e.into_inner())
            .clone()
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
            sending: Mutex::new(()),
            failed: std::sync::Mutex::new(None),
        };
        // Overdue returns first, before anything is sent (section 8).
        self.later_tick().await;
        let work = async {
            self.work(&shared, &mut controls).await;
            shared.watching.send_replace(false);
            shared.stop.send_replace(true);
        };
        tokio::join!(
            work,
            self.watch(&shared),
            self.monitor(&shared),
            self.later(&shared),
            self.posting(&shared),
            self.watching_drafts(&shared)
        );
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
            no_idle: false,
            outbox: self.outbox.listen(),
            // Records left from before (offline, a stop) go first.
            send_due: true,
        };
        loop {
            if sh.stopping() || self.drained() {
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
                && !self.lookups.is_waiting()
                && !w.outbox_due()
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
            let crowded = w.crowded_until.is_some_and(|t| t > Instant::now());
            let alone = self.on_demand() || state.paused || crowded || w.no_idle;
            // Counted before the sign-in: a resume heard while it lasts
            // leaves a socket begun before the sleep, closed too (#169).
            let resumed = *sh.suspends.borrow();
            let opened = self.open_work(alone).await;
            match opened {
                Ok(opened) => {
                    w.planned = false;
                    match self.session(sh, controls, &mut w, opened, resumed).await {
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
        session: Conn,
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
            CopyError::Smtp(e) => {
                sh.watching.send_replace(false);
                w.full = true;
                if e.is_bug() {
                    sh.set(State::Error {
                        words: words::bug(&self.name, &e.to_string()),
                    });
                    w.reconnect_at = Some(now + sched.retry_error);
                } else {
                    // A sign-in refused: the opener says so from now on.
                    w.reconnect_at = None;
                }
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
        let mut drain = self.drain.clone();
        let on_demand = self.on_demand();
        Box::pin(async move {
            let control = tokio::select! {
                c = controls.recv() => Some(c.unwrap_or(Control::Stop)),
                () = sleep_until_instant(until) => None,
                () = until_true(&mut stop) => Some(Control::Stop),
                () = until_true(&mut drain) => Some(Control::Stop),
                // A message wanted whole, or a sent one looked for: a
                // session for it, if one may be.
                () = self.wanted.asked() => return Waited::Control,
                () = self.lookups.asked() => return Waited::Control,
                // A gesture, on an account resting without a connection.
                Ok(()) = w.outbox.changed(), if on_demand => {
                    w.send_due = true;
                    return Waited::Control;
                }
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
    /// each change wakes *work*, and a dead link closes *work*'s too. A
    /// gesture session: the records waiting go first, then each time the
    /// outbox rings (`DONE`, the records, IDLE again).
    async fn watch(&self, sh: &Shared<'_>) {
        let sched = *self.schedule();
        let mut backoff = Backoff::new(&sched);
        let mut watching = sh.watching.subscribe();
        let mut stop = sh.stop.subscribe();
        let mut suspends = sh.suspends.subscribe();
        let mut outbox = self.outbox.listen();
        let mut drain = self.drain.clone();
        let mut first = true;
        loop {
            tokio::select! {
                () = until_true(&mut watching) => {}
                () = until_true(&mut stop) => return,
                () = until_true(&mut drain) => return,
            }
            if sh.stopping() || self.drained() {
                return;
            }
            // Counted before the sign-in: a resume heard while it lasts
            // leaves a socket begun before the sleep (#169).
            suspends.mark_unchanged();
            let opened = tokio::select! {
                opened = async { self.open_gestures().await } => Some(opened),
                () = until_true(&mut stop) => None,
            };
            let Some(opened) = opened else { return };
            let (
                Opened {
                    mut session,
                    renew_at,
                    expires_at,
                },
                owned,
            ) = match opened {
                Ok(opened) => opened,
                Err(stopped) => {
                    if matches!(stopped, Stopped::Retry { crowded: true, .. }) {
                        sh.crowded.store(true, Ordering::SeqCst);
                        sh.wake.notify_one();
                    }
                    // The account needs the user (SYNC-70): *work* leaves
                    // its session too, and says so as it opens the next.
                    // Else a session of *work*'s cut unnoticed (no command
                    // until its heartbeat) leaves the account said up to
                    // date while nothing can sign in.
                    if matches!(stopped, Stopped::NeedsSignIn { .. }) {
                        sh.lose_link();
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
            if suspends.has_changed().unwrap_or(false) {
                // Closed, never a LOGOUT, and opened again.
                tracing::info!("resumed from suspend while signing in: connecting again");
                drop(session);
                continue;
            }
            // Records left waiting (offline, signed out, a stop) go first.
            let mut send = true;
            let mut fresh = true;
            let ended = loop {
                if send && self.owned_since(&owned) {
                    // Named otherwise since it opened: opened again, and
                    // what waits is sent there.
                    break Watched::Renew;
                }
                if std::mem::take(&mut send) {
                    outbox.mark_unchanged();
                    match self.send_over(sh, &mut session, &owned).await {
                        Err(e) => {
                            self.watch_failed(sh, e);
                            break Watched::Broke(Duration::ZERO);
                        }
                        Ok(crate::send::Sent::Stale) => break Watched::Renew,
                        Ok(_) => {}
                    }
                }
                // Listening is cut by a drain, which has nothing to wait
                // for here: closed, never a LOGOUT (the link may be
                // frozen).
                let listening = async {
                    let examined = match session.read().examine("INBOX").await {
                        Ok(examined) => examined,
                        Err(e) => {
                            tracing::warn!(error = %e, "the watch connection cannot examine INBOX");
                            if link_broke(&e) {
                                sh.lose_link();
                            }
                            return Watched::Broke(Duration::ZERO);
                        }
                    };
                    backoff.reset();
                    // What came while it was away, or since *work*'s last
                    // catch-up: IDLE tells only of what comes after this
                    // EXAMINE (#61).
                    if (fresh && !first) || self.inbox_moved(&examined).await {
                        sh.wake();
                    }
                    first = false;
                    fresh = false;
                    self.idle_watch(
                        sh,
                        &mut session,
                        &mut outbox,
                        &mut suspends,
                        renew_at,
                        expires_at,
                    )
                    .await
                };
                let listened = tokio::select! {
                    listened = listening => listened,
                    () = until_true(&mut drain) => Watched::Closed,
                };
                match listened {
                    Watched::Send => send = true,
                    other => break other,
                }
            };
            let delay = match ended {
                Watched::Send | Watched::Renew => {
                    if suspends.has_changed().unwrap_or(true) || self.drained() {
                        // The machine slept meanwhile, or the process
                        // ends: never a LOGOUT.
                        drop(session);
                    } else {
                        let _ = session.logout().await;
                    }
                    continue;
                }
                // The socket may be dead: closed, never a LOGOUT.
                Watched::Suspended | Watched::Closed => {
                    drop(session);
                    continue;
                }
                Watched::Broke(after) => backoff.next(after),
                Watched::Limited(at_least) => at_least,
            };
            drop(session);
            // *Work* says when to watch again, once it has a session of
            // its own: one backoff paces the account's tries (SYNC-52).
            sh.watching.send_replace(false);
            sh.wake.notify_one();
            tokio::select! {
                () = tokio::time::sleep(delay) => {}
                () = until_true(&mut stop) => return,
            }
        }
    }

    /// *Watch*'s sending failed: what only *work* can say is told to it (a
    /// guard's refusal, the store); the connection ends either way.
    fn watch_failed(&self, sh: &Shared<'_>, error: CopyError) {
        match &error {
            CopyError::Imap(e) if e.class() != Class::Bug => {
                tracing::warn!(error = %e, "the watch connection ended while sending");
                if link_broke(e) {
                    sh.lose_link();
                }
                if *e.kind() == Kind::TooManyConnections {
                    sh.crowded.store(true, Ordering::SeqCst);
                }
                // A limit or a sign-in is *work*'s to meet and say.
                sh.wake();
            }
            _ => {
                tracing::error!(error = %error, "sending stopped");
                *sh.failed.lock().unwrap_or_else(|e| e.into_inner()) = Some(error);
                sh.wake();
            }
        }
    }

    /// IDLE on the examined INBOX until something ends it: renewed every
    /// `idle_renew`, left when the outbox rings.
    async fn idle_watch(
        &self,
        sh: &Shared<'_>,
        session: &mut GestureSession,
        outbox: &mut watch::Receiver<u64>,
        suspends: &mut watch::Receiver<u64>,
        renew_at: Option<Instant>,
        expires_at: Option<Instant>,
    ) -> Watched {
        let sched = *self.schedule();
        loop {
            let left = renew_at.map_or(sched.idle_renew, |r| {
                r.saturating_duration_since(Instant::now())
            });
            let max = sched.idle_renew.min(left);
            let mut watching_now = sh.watching.subscribe();
            let mut stop_now = sh.stop.subscribe();
            let mut rung = false;
            let leave = async {
                tokio::select! {
                    () = until_false(&mut watching_now) => {}
                    () = until_true(&mut stop_now) => {}
                    Ok(()) = outbox.changed() => rung = true,
                }
            };
            let idled = tokio::select! {
                idled = session.read().idle(max, leave) => Some(idled),
                // The socket may be dead: closed, never a LOGOUT.
                _ = suspends.changed() => None,
            };
            match idled {
                None => return Watched::Suspended,
                Some(Ok(Idled::Changed(_))) => {
                    tracing::debug!("IDLE: INBOX changed");
                    sh.wake();
                    if rung {
                        return Watched::Send;
                    }
                }
                Some(Ok(Idled::TimedOut)) => {
                    if renew_at.is_some_and(|r| Instant::now() >= r) {
                        tracing::info!("renewing the watch connection before its token ends");
                        return Watched::Renew;
                    }
                }
                Some(Ok(Idled::Stopped)) if rung => return Watched::Send,
                Some(Ok(Idled::Stopped)) => return Watched::Renew,
                Some(Err(e)) => {
                    if planned_close(&e, expires_at) {
                        tracing::info!(
                            "the server closed the watch at its token's end, as planned"
                        );
                        return Watched::Closed;
                    }
                    tracing::warn!(error = %e, "the watch connection ended");
                    if link_broke(&e) {
                        sh.lose_link();
                    }
                    if *e.kind() == Kind::TooManyConnections {
                        sh.crowded.store(true, Ordering::SeqCst);
                        sh.wake.notify_one();
                    }
                    return match e.class() {
                        Class::Retry { after } => Watched::Broke(after),
                        Class::Limited { at_least } => Watched::Limited(at_least),
                        _ => Watched::Broke(Duration::ZERO),
                    };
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

/// The day `at` (seconds since the epoch, UTC) falls on here, as Plus
/// tard's labels name days (triage.md section 8: the date is the server's
/// label, the time of day this computer's).
pub fn local_day(at: i64) -> Option<String> {
    let at = chrono::DateTime::from_timestamp(at, 0)?;
    Some(
        at.with_timezone(&chrono::Local)
            .format("%Y-%m-%d")
            .to_string(),
    )
}

/// When a day (`YYYY-MM-DD`) is at 9:00 here: when a Plus tard label set
/// elsewhere comes back (triage.md section 8).
fn nine_on(day: &str) -> Option<i64> {
    let date = chrono::NaiveDate::parse_from_str(day, "%Y-%m-%d").ok()?;
    let at = date.and_hms_opt(9, 0, 0)?;
    Some(at.and_local_timezone(chrono::Local).earliest()?.timestamp())
}
