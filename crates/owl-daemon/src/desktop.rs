//! GNOME's online accounts, as the add sheet lists them
//! (window-reading.md, section 8): their Google accounts with mail, Gmail
//! or Google Workspace, and which hocus-owl has added. Their signals are
//! followed while a program follows the list, so an account added in
//! GNOME's Settings shows at once.

use std::sync::{Arc, Mutex};
use std::time::Duration;

use owl_link::{DesktopAccount, DesktopAccountsAnswer, Event, GoogleKind, Peer, Problem};
use owl_secrets::GoaSignIn;
use owl_types::same_identity;
use serde_json::Value;
use tokio::sync::oneshot;
use tokio::task::JoinHandle;

use crate::daemon::{Daemon, answer, only_the_user, read};
use crate::finding;

/// Signals close together make one look: GOA sends several for a change.
const GATHER: Duration = Duration::from_millis(200);
/// Without a session bus to follow, looked at again this often.
const RETRY: Duration = Duration::from_secs(30);
/// The signals are listened to within this, or the list goes without.
const LISTENING_WITHIN: Duration = Duration::from_secs(5);

/// Who follows GNOME's accounts, the list they were last told, and the
/// task following the signals while anyone does.
#[derive(Debug, Default)]
pub(crate) struct Desktop {
    state: Mutex<Following>,
}

#[derive(Debug, Default)]
struct Following {
    peers: Vec<Peer>,
    told: Option<DesktopAccountsAnswer>,
    task: Option<JoinHandle<()>>,
}

impl Desktop {
    fn lock(&self) -> std::sync::MutexGuard<'_, Following> {
        self.state.lock().unwrap_or_else(|e| e.into_inner())
    }
}

/// `desktop_accounts`: the list now; `peer` told each change after.
pub(crate) async fn desktop_accounts(daemon: &Arc<Daemon>, peer: &Peer) -> Result<Value, Problem> {
    only_the_user(
        peer,
        "Agents do not see the desktop's accounts: the user adds accounts in Hocus Owl's window.",
    )?;
    let listening = {
        let mut following = daemon.desktop.lock();
        following.peers.retain(|p| !p.is_gone());
        if !following.peers.iter().any(|p| p.same(peer)) {
            following.peers.push(peer.clone());
        }
        if following.task.as_ref().is_none_or(JoinHandle::is_finished) {
            let (ready, listening) = oneshot::channel();
            following.task = Some(tokio::spawn(follow(Arc::clone(daemon), ready)));
            Some(listening)
        } else {
            None
        }
    };
    // Listened to before the list is read: no change falls between.
    if let Some(listening) = listening {
        let _ = tokio::time::timeout(LISTENING_WITHIN, listening).await;
    }
    let now = list(daemon).await;
    daemon.desktop.lock().told = Some(now.clone());
    answer(now)
}

/// The list as it is now.
async fn list(daemon: &Daemon) -> DesktopAccountsAnswer {
    let goa = GoaSignIn::session(daemon.network.session_bus.clone());
    let Some(found) = goa.google_accounts().await else {
        return DesktopAccountsAnswer {
            available: false,
            accounts: Vec::new(),
        };
    };
    let config = read(&daemon.config).clone();
    let accounts = found
        .into_iter()
        .filter(|a| !a.mail_disabled)
        .map(|a| {
            let domain = finding::domain_of(&a.identity).unwrap_or_default();
            DesktopAccount {
                kind: if finding::is_gmail_domain(&domain) {
                    GoogleKind::Gmail
                } else {
                    GoogleKind::Workspace
                },
                added: config
                    .accounts
                    .iter()
                    .find(|c| same_identity(&c.address, &a.identity))
                    .map(|c| c.id.clone()),
                goa_account: a.id,
                address: a.identity,
            }
        })
        .collect();
    DesktopAccountsAnswer {
        available: true,
        accounts,
    }
}

/// The accounts' settings changed: "added" follows them.
pub(crate) async fn accounts_changed(daemon: Arc<Daemon>) {
    if has_followers(&daemon) {
        tell(&daemon).await;
    }
}

/// Follows GOA's signals while anyone follows the list; each change, the
/// list looked at again and told when it differs. `ready` is told once
/// the signals are listened to.
async fn follow(daemon: Arc<Daemon>, ready: oneshot::Sender<()>) {
    let goa = GoaSignIn::session(daemon.network.session_bus.clone());
    let mut ready = Some(ready);
    loop {
        let mut changes = goa.changes().await;
        if let Some(ready) = ready.take() {
            let _ = ready.send(());
        }
        loop {
            if !has_followers(&daemon) {
                return;
            }
            let more = async {
                match changes.as_mut() {
                    Some(changes) => changes.next().await,
                    None => {
                        tokio::time::sleep(RETRY).await;
                        true
                    }
                }
            };
            if !more.await {
                break;
            }
            tokio::time::sleep(GATHER).await;
            tell(&daemon).await;
        }
        // The bus went away: connect again, later.
        tokio::time::sleep(RETRY).await;
    }
}

fn has_followers(daemon: &Daemon) -> bool {
    let mut following = daemon.desktop.lock();
    following.peers.retain(|p| !p.is_gone());
    !following.peers.is_empty()
}

/// The list to each follower, when it changed.
async fn tell(daemon: &Daemon) {
    let now = list(daemon).await;
    let peers = {
        let mut following = daemon.desktop.lock();
        if following.told.as_ref() == Some(&now) {
            return;
        }
        following.told = Some(now.clone());
        following.peers.clone()
    };
    tracing::info!(accounts = now.accounts.len(), "GNOME's accounts changed");
    for peer in peers {
        peer.push(Event::DesktopAccounts(now.clone()));
    }
}
