//! When the runner acts: the catch-ups that are due, the backoff between
//! tries, and the waits a suspend or a stop interrupts, on the monotonic
//! clock (copy.md section 7).

use std::time::{Duration, Instant, SystemTime};

use owl_imap::{Heard, Kind};
use tokio::sync::watch;
use tokio::time::sleep_until;

use super::Schedule;
use crate::catch_up::Which;
use crate::clock::Clock;

/// The boot-time clock may lead the monotonic one by this much without a
/// suspend.
pub(super) const SUSPEND_SLACK: Duration = Duration::from_millis(500);

/// How close to its token's end a session closed by the server counts as
/// Gmail closing it then (copy.md section 7: planned).
const EXPIRY_SLACK: Duration = Duration::from_secs(30);

pub(super) fn planned_close(e: &owl_imap::Error, expires_at: Option<Instant>) -> bool {
    matches!(e.kind(), Kind::Closed | Kind::Offline(_))
        && expires_at.is_some_and(|x| Instant::now() + EXPIRY_SLACK >= x)
}

/// Whether `e` says the link to the server failed (nothing came in time,
/// the socket broke, the connection closed without a reason we know), not
/// the server refusing something: the account's other connection shares
/// that link.
pub(super) fn link_broke(e: &owl_imap::Error) -> bool {
    matches!(e.kind(), Kind::DeadLink | Kind::Closed | Kind::Offline(_))
}

/// When the catch-ups are due.
#[derive(Debug, Clone, Copy)]
pub(super) struct Due {
    pub(super) regular: Instant,
    pub(super) others: Instant,
    /// Every mailbox: an account on demand only.
    pub(super) all: Instant,
    /// "Too many connections": INBOX polled.
    pub(super) inbox: Instant,
}

/// What the catch-ups' timing reads of the account at a turn.
#[derive(Debug, Clone, Copy)]
pub(super) struct Pace<'a> {
    pub(super) sched: &'a Schedule,
    pub(super) gmail: bool,
    pub(super) on_demand: bool,
    /// "Too many connections": INBOX polled.
    pub(super) crowded: bool,
    /// When the account was woken: INBOX is caught up `sched.gather` after.
    pub(super) woken_at: Option<Instant>,
}

/// Far enough to never come.
const FAR: Duration = Duration::from_secs(100 * 365 * 24 * 3600);

impl Due {
    pub(super) fn start(now: Instant, sched: &Schedule, on_demand: bool) -> Due {
        Due {
            regular: now + sched.regular.min(sched.sweep),
            others: now + sched.others,
            all: if on_demand { now } else { now + FAR },
            inbox: now + sched.crowded_poll,
        }
    }

    pub(super) fn pick(&self, now: Instant, pace: &Pace<'_>, full: bool) -> Option<Which> {
        let Pace {
            sched,
            gmail,
            on_demand,
            crowded,
            woken_at,
        } = *pace;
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

    pub(super) fn next(&self, pace: &Pace<'_>) -> Instant {
        let Pace {
            sched,
            gmail,
            on_demand,
            crowded,
            woken_at,
        } = *pace;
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

    pub(super) fn done(
        &mut self,
        which: Which,
        now: Instant,
        sched: &Schedule,
        gmail: bool,
        on_demand: bool,
    ) {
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
/// jitter, on the monotonic clock. The account's: its sync, started again
/// after a panic, waits as long (the background process).
#[derive(Debug)]
pub struct Backoff {
    pub(super) next: Duration,
    pub(super) first: Duration,
    pub(super) max: Duration,
    pub(super) seed: u64,
}

impl Backoff {
    pub fn new(sched: &Schedule) -> Backoff {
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
    pub fn next(&mut self, at_least: Duration) -> Duration {
        // xorshift64: jitter needs no more.
        self.seed ^= self.seed << 13;
        self.seed ^= self.seed >> 7;
        self.seed ^= self.seed << 17;
        let factor = 0.8 + (self.seed % 1_000) as f64 / 1_000.0 * 0.4;
        let delay = self.next.mul_f64(factor);
        self.next = (self.next * 2).min(self.max);
        delay.max(at_least)
    }

    pub fn reset(&mut self) {
        self.next = self.first;
    }
}

/// Resolves once a stop or a resume from suspend is heard.
pub(super) async fn interrupted(
    suspends: &mut watch::Receiver<u64>,
    stop: &mut watch::Receiver<bool>,
) {
    tokio::select! {
        _ = suspends.changed() => {}
        () = until_true(stop) => {}
    }
}

/// Resolves once *watch* has found the link dead after `since` and this
/// connection, by `heard`, has been silent for `silence` (the time a live
/// server answers `DONE` in): its link is taken as dead too, whatever its
/// command's own timeout (#84). A connection still hearing is let be.
pub(super) async fn link_lost(
    lost: &mut watch::Receiver<Option<Instant>>,
    since: Instant,
    heard: &Heard,
    silence: Duration,
) {
    loop {
        let found = (*lost.borrow_and_update()).is_some_and(|at| at >= since);
        if found {
            let quiet_until = heard.last() + silence;
            if Instant::now() >= quiet_until {
                tracing::info!(
                    "the watch connection found the link dead, and this one hears nothing: \
                     reconnecting"
                );
                return;
            }
            tokio::select! {
                () = sleep_until(quiet_until.into()) => {}
                changed = lost.changed() => if changed.is_err() {
                    std::future::pending::<()>().await;
                },
            }
        } else if lost.changed().await.is_err() {
            std::future::pending::<()>().await;
        }
    }
}

/// Resolves once the value is true; never when its sender is gone.
pub(super) async fn until_true(rx: &mut watch::Receiver<bool>) {
    while !*rx.borrow_and_update() {
        if rx.changed().await.is_err() {
            std::future::pending::<()>().await;
        }
    }
}

pub(super) async fn until_false(rx: &mut watch::Receiver<bool>) {
    while *rx.borrow_and_update() {
        if rx.changed().await.is_err() {
            std::future::pending::<()>().await;
        }
    }
}

pub(super) async fn sleep_until_instant(until: Option<Instant>) {
    match until {
        Some(at) => sleep_until(at.into()).await,
        None => std::future::pending().await,
    }
}

pub(super) async fn sleep_until_utc<C: Clock>(clock: &C, at: Option<i64>) {
    match at {
        Some(at) => clock.sleep_until(at).await,
        None => std::future::pending().await,
    }
}
