//! Pruning (daily-use.md, section 11.2; #144): each open account's store,
//! 10 minutes after the background process starts, then every 24 hours on
//! the monotonic clock. A pass is steps of 500 rows at most, each its own
//! job on the account's writer, so the sync's jobs and the user's gestures
//! go between two steps; the store's own rules say what may go. Never
//! while that account's first copy runs.
//!
//! The change feed's entries the background process still follows stay:
//! the writer's events from the seq it last published, the Plus tard clock
//! and a catch-up from a seq a few minutes old at most, far above the 30
//! days pruning keeps. The log counts what each pass removed by table, and
//! the bytes freed; ids only. `status` says the last pass, from memory.

use std::collections::BTreeMap;
use std::sync::{Arc, Mutex};
use std::time::Duration;

use owl_link::PrunedStatus;
use owl_store::{PruneAt, PruneCursor, PruneStep, Pruned};
use owl_sync::Storage;
use owl_types::AccountId;
use tokio::time::Instant;

use crate::daemon::Daemon;
use crate::writer::Writer;

/// The first pass, after the start: the start's own work goes first.
const FIRST: Duration = Duration::from_secs(10 * 60);
/// Then a pass every day.
const EVERY: Duration = Duration::from_secs(24 * 3600);

/// Each account's last pass, for `status`.
#[derive(Debug, Default)]
pub struct Prunes(Mutex<BTreeMap<AccountId, Last>>);

#[derive(Debug, Clone, Copy)]
struct Last {
    /// When it ended, seconds since the epoch, UTC: for people to read.
    at: i64,
    pruned: Pruned,
}

impl Prunes {
    /// The account's last pass in this run, as `status` says it.
    pub fn of(&self, account: &AccountId) -> Option<PrunedStatus> {
        let last = *lock(&self.0).get(account)?;
        let now = wall_now();
        Some(PrunedStatus {
            at: crate::reading::utc(last.at),
            seconds_ago: now.saturating_sub(last.at).max(0) as u64,
            records: last.pruned.records,
            changes: last.pruned.changes,
            drafts: last.pruned.drafts,
            bytes: last.pruned.bytes,
        })
    }

    fn passed(&self, account: &AccountId, pruned: Pruned) {
        lock(&self.0).insert(
            account.clone(),
            Last {
                at: wall_now(),
                pruned,
            },
        );
    }
}

/// When the passes run: the spec's, or a test's (`OWL_TEST_PRUNE=FIRST`
/// or `FIRST,EVERY`, in milliseconds).
fn schedule() -> (Duration, Duration) {
    let Ok(test) = std::env::var("OWL_TEST_PRUNE") else {
        return (FIRST, EVERY);
    };
    let mut ms = test
        .split(',')
        .filter_map(|v| v.trim().parse().ok())
        .map(Duration::from_millis);
    match (ms.next(), ms.next()) {
        (Some(first), every) => (first, every.unwrap_or(EVERY)),
        (None, _) => {
            tracing::warn!("OWL_TEST_PRUNE does not read: the spec's schedule");
            (FIRST, EVERY)
        }
    }
}

/// Runs until the task is dropped.
pub async fn run(daemon: Arc<Daemon>) {
    let (first, every) = schedule();
    let mut next = Instant::now() + first;
    loop {
        tokio::time::sleep_until(next).await;
        for writer in daemon.writers() {
            pass(&daemon, &writer).await;
        }
        next = Instant::now() + every;
    }
}

/// One account's pass, step after step until none is left.
async fn pass(daemon: &Daemon, writer: &Writer) {
    let account = writer.account().clone();
    // What the writer's events follow: entries after it stay.
    let follows = *writer.seq().borrow();
    let mut total = Pruned::default();
    let mut cursor = PruneCursor::default();
    let started = Instant::now();
    loop {
        let at = PruneAt {
            now: wall_now(),
            follows,
        };
        match writer.run(move |store| store.prune_step(at, cursor)).await {
            Err(owl_sync::Gone) => return,
            Ok(Ok(PruneStep::Copying)) => {
                tracing::info!(account = %account, "not pruned: the first copy runs");
                return;
            }
            Ok(Ok(PruneStep::Did { pruned, next })) => {
                total.add(&pruned);
                match next {
                    Some(next) => cursor = next,
                    None => break,
                }
            }
            Ok(Err(e)) => {
                // What was pruned stays pruned; the next pass goes on.
                tracing::error!(account = %account, error = %e, "a pruning step");
                break;
            }
        }
        // The sync's jobs and the requests go between two steps.
        tokio::task::yield_now().await;
    }
    tracing::info!(
        account = %account,
        records = total.records,
        changes = total.changes,
        drafts = total.drafts,
        versions = total.versions,
        sends = total.sends,
        fetches = total.fetches,
        files = total.blobs,
        bytes = total.bytes,
        ms = started.elapsed().as_millis() as u64,
        "pruned"
    );
    daemon.prunes.passed(&account, total);
}

fn wall_now() -> i64 {
    std::time::SystemTime::now()
        .duration_since(std::time::UNIX_EPOCH)
        .map(|d| d.as_secs() as i64)
        .unwrap_or(0)
}

fn lock<T>(mutex: &Mutex<T>) -> std::sync::MutexGuard<'_, T> {
    mutex.lock().unwrap_or_else(|e| e.into_inner())
}
