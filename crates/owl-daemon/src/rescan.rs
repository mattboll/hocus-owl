//! The rescans, one small step at a time on each account's writer, between
//! the sync's jobs, newest first. Set apart's (search-mcp.md, section 7):
//! every message stored before the set-apart rules, or checked under older
//! ones, is checked again from its blob; until it is, its conversation is
//! set apart for agents. The facts' (window-reading.md, section 14): every
//! message stored before the facts, or given them under older rules, gets
//! them from its blob. Nothing is kept across a restart but what each
//! message holds: the walk starts again from the newest, skipping what is
//! done.

use std::collections::BTreeMap;
use std::sync::Arc;
use std::time::Duration;

use owl_store::{RescanAt, Store, StoreError};
use owl_sync::Storage;
use owl_sync::rescan::{Rescanned, facts_step, rescan_step};
use owl_types::AccountId;

use crate::daemon::Daemon;

/// How often accounts opened since are looked at, once every store is
/// done; and how long a store that refused a step is left alone.
const IDLE: Duration = Duration::from_secs(60);

/// The two passes.
#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord)]
enum Pass {
    /// The facts first: the window's rows wait for them.
    Facts,
    Apart,
}

impl Pass {
    const ALL: [Pass; 2] = [Pass::Facts, Pass::Apart];

    fn name(self) -> &'static str {
        match self {
            Pass::Facts => "facts",
            Pass::Apart => "not for agents",
        }
    }

    /// The log's words when the pass starts, and when it ends (the tests
    /// wait for them).
    fn words(self) -> (&'static str, &'static str) {
        match self {
            Pass::Facts => (
                "giving stored messages their facts",
                "every message has its facts",
            ),
            Pass::Apart => (
                "checking stored messages again",
                "every message checked again",
            ),
        }
    }
}

/// Where an account's pass is.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum Walk {
    /// Not started in this process.
    Start,
    At(RescanAt),
    Done,
}

/// An account's pass in this process: where it is, and how many messages
/// it did, for the log.
#[derive(Debug, Clone, Copy)]
struct Progress {
    walk: Walk,
    done: u64,
}

/// Runs until the task is dropped.
pub async fn run(daemon: Arc<Daemon>) {
    let mut walks: BTreeMap<(AccountId, Pass), Progress> = BTreeMap::new();
    loop {
        let mut stepped = false;
        let mut refused = false;
        for writer in daemon.writers() {
            for pass in Pass::ALL {
                let account = writer.account().clone();
                let progress = walks.entry((account.clone(), pass)).or_insert(Progress {
                    walk: Walk::Start,
                    done: 0,
                });
                let after = match progress.walk {
                    Walk::Done => continue,
                    Walk::Start => None,
                    Walk::At(at) => Some(at),
                };
                let step = match pass {
                    Pass::Apart => writer.run(move |store| apart(store, after)).await,
                    Pass::Facts => {
                        // Gone from the configuration: its writer stops.
                        let Some(mail_for) = daemon.facts_account(&account) else {
                            continue;
                        };
                        writer
                            .run(move |store| facts(store, after, &mail_for))
                            .await
                    }
                };
                match step {
                    // The writer stopped: its account was closed.
                    Err(_) => {
                        walks.retain(|(a, _), _| a != &account);
                        break;
                    }
                    Ok(Err(e)) => {
                        tracing::error!(
                            account = %account, pass = pass.name(), error = %e,
                            "a rescan's step"
                        );
                        refused = true;
                    }
                    Ok(Ok(None)) => progress.walk = Walk::Done,
                    Ok(Ok(Some(step))) => {
                        stepped = true;
                        let (starting, ended) = pass.words();
                        if progress.walk == Walk::Start {
                            tracing::info!(account = %account, "{starting}");
                        }
                        progress.done += step.checked;
                        progress.walk = match step.next {
                            Some(at) => Walk::At(at),
                            None => {
                                tracing::info!(
                                    account = %account,
                                    messages = progress.done,
                                    "{ended}"
                                );
                                Walk::Done
                            }
                        };
                    }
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

/// Set apart's step; `None` when the store has nothing left to check.
fn apart(store: &mut Store, after: Option<RescanAt>) -> Result<Option<Rescanned>, StoreError> {
    if after.is_none() && !store.unchecked_left()? {
        return Ok(None);
    }
    rescan_step(store, after).map(Some)
}

/// The facts' step; `None` when every message has them.
fn facts(
    store: &mut Store,
    after: Option<RescanAt>,
    mail_for: &owl_facts::Account,
) -> Result<Option<Rescanned>, StoreError> {
    if after.is_none() && !store.facts_left()? {
        return Ok(None);
    }
    facts_step(store, after, mail_for).map(Some)
}
