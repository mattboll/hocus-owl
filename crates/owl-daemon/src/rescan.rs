//! The rescan (search-mcp.md, section 7): every message stored before the
//! set-apart rules, or checked under older ones, is checked again from its
//! blob, newest first, one small step at a time on its account's writer,
//! between the sync's jobs. Until a message is, its conversation is set
//! apart for agents. Nothing is kept across a restart but the verdicts
//! themselves: the walk starts again from the newest, skipping what is
//! checked.

use std::collections::BTreeMap;
use std::sync::Arc;
use std::time::Duration;

use owl_store::{RescanAt, StoreError};
use owl_sync::Storage;
use owl_sync::rescan::{Rescanned, rescan_step};
use owl_types::AccountId;

use crate::daemon::Daemon;

/// How often accounts opened since are looked at, once every store is
/// checked; and how long a store that refused a step is left alone.
const IDLE: Duration = Duration::from_secs(60);

/// Where an account's rescan is.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum Walk {
    /// Not started in this process.
    Start,
    At(RescanAt),
    Done,
}

/// An account's rescan in this process: where it is, and how many it
/// checked, for the log.
#[derive(Debug, Clone, Copy)]
struct Progress {
    walk: Walk,
    checked: u64,
}

/// Runs until the task is dropped.
pub async fn run(daemon: Arc<Daemon>) {
    let mut walks: BTreeMap<AccountId, Progress> = BTreeMap::new();
    loop {
        let mut stepped = false;
        let mut refused = false;
        for writer in daemon.writers() {
            let account = writer.account().clone();
            let progress = walks.entry(account.clone()).or_insert(Progress {
                walk: Walk::Start,
                checked: 0,
            });
            let after = match progress.walk {
                Walk::Done => continue,
                Walk::Start => None,
                Walk::At(at) => Some(at),
            };
            let step = writer
                .run(move |store| -> Result<Option<Rescanned>, StoreError> {
                    if after.is_none() && !store.unchecked_left()? {
                        return Ok(None);
                    }
                    rescan_step(store, after).map(Some)
                })
                .await;
            match step {
                // The writer stopped: its account was closed.
                Err(_) => {
                    walks.remove(&account);
                }
                Ok(Err(e)) => {
                    tracing::error!(account = %account, error = %e, "checking messages again");
                    refused = true;
                }
                Ok(Ok(None)) => progress.walk = Walk::Done,
                Ok(Ok(Some(done))) => {
                    stepped = true;
                    if progress.walk == Walk::Start {
                        tracing::info!(account = %account, "checking stored messages again");
                    }
                    progress.checked += done.checked;
                    progress.walk = match done.next {
                        Some(at) => Walk::At(at),
                        None => {
                            tracing::info!(
                                account = %account,
                                messages = progress.checked,
                                "every message checked again"
                            );
                            Walk::Done
                        }
                    };
                }
            }
        }
        if refused || !stepped {
            tokio::time::sleep(IDLE).await;
        } else {
            // The sync's jobs and the requests go between two steps.
            tokio::task::yield_now().await;
        }
    }
}
