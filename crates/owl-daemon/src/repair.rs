//! An account GNOME's accounts mend comes back by itself (daily-use.md,
//! section 4.4): while an account signed in through them needs signing in
//! again for one of their reasons (attention needed, mail off, gone),
//! their signals are followed; when a change touches its account and
//! GNOME's accounts would give a token again, it signs in once, as
//! `reconnect` does. Refused again, it waits for the next change: one try
//! per change GNOME's accounts announce, never a loop (SYNC-70).
//!
//! An app password comes back only through the window's sheet: nothing to
//! follow.

use std::collections::HashSet;
use std::sync::Arc;
use std::time::Duration;

use owl_config::SignInMethod;
use owl_secrets::{GoaSignIn, GoaStanding, Touched, Who};
use owl_types::{AccountId, Reason};

use crate::daemon::{Daemon, read};
use crate::syncing::Run;

/// Signals close together make one change: GNOME's accounts send several
/// for one (a property each).
const GATHER: Duration = Duration::from_millis(200);
/// Their bus refused to be followed: asked again this late.
const RETRY: Duration = Duration::from_secs(30);

/// Follows GNOME's accounts while an account waits on them, until the
/// process stops.
pub async fn run(daemon: Arc<Daemon>) {
    let Some(address) = daemon.network.session_bus.clone() else {
        return;
    };
    let goa = GoaSignIn::session(Some(address));
    let mut runs = daemon.runs.subscribe();
    loop {
        while waiting(&daemon).is_empty() {
            if runs.changed().await.is_err() {
                return;
            }
        }
        let Some(mut changes) = goa.changes().await else {
            tokio::select! {
                () = tokio::time::sleep(RETRY) => {}
                changed = runs.changed() => if changed.is_err() { return },
            }
            continue;
        };
        tracing::info!("following GNOME's accounts: an account waits on them");
        loop {
            tokio::select! {
                touched = changes.next_touched() => {
                    let Some(first) = touched else {
                        tracing::info!("GNOME's accounts' bus went away");
                        break;
                    };
                    let mut touched = vec![first];
                    tokio::time::sleep(GATHER).await;
                    // What came meanwhile is the same change.
                    while let Ok(Some(more)) =
                        tokio::time::timeout(Duration::ZERO, changes.next_touched()).await
                    {
                        touched.push(more);
                    }
                    look(&daemon, &goa, &touched).await;
                }
                changed = runs.changed() => {
                    if changed.is_err() {
                        return;
                    }
                    if waiting(&daemon).is_empty() {
                        tracing::info!("no account waits on GNOME's accounts any more");
                        break;
                    }
                }
            }
        }
    }
}

/// The accounts that need signing in again for a reason GNOME's accounts
/// mend.
fn waiting(daemon: &Daemon) -> Vec<AccountId> {
    let accounts = read(&daemon.config).accounts.clone();
    accounts
        .into_iter()
        .filter(|a| a.sign_in == SignInMethod::Goa && !a.kept)
        .filter(|a| {
            matches!(
                daemon.running(&a.id).map(|r| r.run),
                Some(Run::NeedsSignIn(words)) if matches!(
                    words.reason(),
                    Some(Reason::GoaAttention | Reason::GoaMissing | Reason::GoaMailOff)
                )
            )
        })
        .map(|a| a.id)
        .collect()
}

/// After a change: each account waiting whose object it touched, and that
/// GNOME's accounts would sign in now, signs in once.
async fn look(daemon: &Arc<Daemon>, goa: &GoaSignIn, touched: &[Touched]) {
    let restarted = touched.contains(&Touched::Owner);
    let paths: HashSet<&str> = touched
        .iter()
        .filter_map(|t| match t {
            Touched::Account(path) => Some(path.as_str()),
            Touched::Owner | Touched::Other => None,
        })
        .collect();
    for id in waiting(daemon) {
        let Some(settings) = read(&daemon.config)
            .accounts
            .iter()
            .find(|a| a.id == id)
            .cloned()
        else {
            continue;
        };
        let who = Who {
            account: &settings.id,
            name: &settings.name,
            address: &settings.address,
            goa_account: settings.goa_account.as_deref(),
        };
        match goa.standing(&who).await {
            GoaStanding::Fine { path } if restarted || paths.contains(path.as_str()) => {
                tracing::info!(account = %id, "GNOME's account mended: signing in again, once");
                daemon.nudge(&id);
            }
            GoaStanding::Fine { .. }
            | GoaStanding::Refusing { .. }
            | GoaStanding::Missing
            | GoaStanding::Unanswered => {}
        }
    }
}
