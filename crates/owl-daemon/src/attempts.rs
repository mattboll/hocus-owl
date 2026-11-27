//! Sign-ins tried for accounts not added yet (window-reading.md, section
//! 8, step 1): `try_sign_in` signs in and surveys, writing nothing; the
//! attempt, its password included, is held in memory only, for the
//! `add_account` of the same connection. It is forgotten, its password
//! wiped, after 30 minutes or when that connection ends, whichever comes
//! first.

use std::collections::HashMap;
use std::sync::atomic::{AtomicU64, Ordering};
use std::sync::{Arc, Mutex};
use std::time::Duration;

use owl_config::{Account, Colour, Presence, SignInMethod, SmtpTls};
use owl_imap::Wire;
use owl_link::{
    AddAccountAnswer, AppPassword, CopyFacts, DoneAnswer, Event, Peer, Problem, SurveyEvent,
    TrySignInAnswer,
};
use owl_secrets::Secret;
use owl_types::AccountId;
use tokio::sync::watch;
use tokio::task::JoinHandle;

use crate::adding::{Chosen, Signing, open_once, survey_facts};
use crate::code;
use crate::daemon::{Daemon, only_the_user};

/// How long an attempt is held.
const HELD_FOR: Duration = Duration::from_secs(30 * 60);

/// An attempt's survey: running, done, or failed.
type Surveyed = Option<Result<CopyFacts, Problem>>;

/// The attempts held, by number.
#[derive(Debug, Default)]
pub(crate) struct Attempts {
    next: AtomicU64,
    held: Arc<Mutex<HashMap<u64, Held>>>,
}

/// One attempt: whose it is, what signing in found, its survey.
#[derive(Debug)]
struct Held {
    peer: Peer,
    tried: Tried,
    /// Surveys, then forgets the attempt at its end.
    task: JoinHandle<()>,
}

/// What `add_account` takes from an attempt. Dropping it wipes the
/// password.
#[derive(Debug)]
struct Tried {
    account: Account,
    password: Option<Secret>,
    survey: watch::Receiver<Surveyed>,
}

/// What `try_sign_in` asks.
pub(crate) struct Trying {
    pub address: String,
    pub sign_in: SignInMethod,
    pub goa_account: Option<String>,
    pub server: Option<String>,
    pub app_password: Option<AppPassword>,
    pub smtp: Option<String>,
    pub smtp_tls: Option<SmtpTls>,
    pub user: Option<String>,
}

impl Attempts {
    fn lock(&self) -> std::sync::MutexGuard<'_, HashMap<u64, Held>> {
        self.held.lock().unwrap_or_else(|e| e.into_inner())
    }

    /// The attempts held now, for the tests' logs and the report.
    pub(crate) fn count(&self) -> usize {
        self.lock().len()
    }

    /// The attempt `n`, taken out, when it is `peer`'s.
    fn take(&self, n: u64, peer: &Peer) -> Option<Held> {
        let mut held = self.lock();
        if held.get(&n).is_some_and(|h| h.peer.same(peer)) {
            held.remove(&n)
        } else {
            None
        }
    }
}

/// `try_sign_in`: signs in now and answers; the survey goes on, its facts
/// pushed to `peer` as a `survey` event.
pub(crate) async fn try_sign_in(
    daemon: &Arc<Daemon>,
    peer: &Peer,
    trying: Trying,
) -> Result<TrySignInAnswer, Problem> {
    only_the_user(
        peer,
        "Agents cannot add an account: the user does, in Hocus Owl's window.",
    )?;
    let attempts = &daemon.attempts;
    let n = attempts.next.fetch_add(1, Ordering::Relaxed) + 1;
    let id = AccountId::try_from(format!("attempt-{n}"))
        .map_err(|e| Problem::new(code::BAD_ACCOUNT, format!("An attempt's number: {e}.")))?;
    let signing = Signing {
        address: trying.address,
        sign_in: trying.sign_in,
        goa_account: trying.goa_account,
        server: trying.server,
        app_password: trying.app_password,
        smtp: trying.smtp,
        smtp_tls: trying.smtp_tls,
        user: trying.user,
    };
    let (account, password) = signing.account(&daemon.network, id).await?;
    // Its own counts: the attempt is no account yet.
    let signed = open_once(&daemon.network, account, password, Wire::default()).await?;
    let gmail = signed.session.is_gmail();
    let (told, survey) = watch::channel(None);
    // Where its copy would be, for the disk's free space: nothing made.
    let dir = daemon.paths.store_dir(&signed.account.id);
    let name = signed.account.address.clone();
    // Held before its task can end it: the task forgets it under this lock.
    let mut holding = attempts.lock();
    let task = {
        let held = Arc::clone(&attempts.held);
        let peer = peer.clone();
        let session = signed.session;
        let ends = tokio::time::Instant::now() + HELD_FOR;
        tokio::spawn(async move {
            let ended = async {
                tokio::select! {
                    () = tokio::time::sleep_until(ends) => "after 30 minutes",
                    () = peer.left() => "with its connection",
                }
            };
            tokio::pin!(ended);
            // The survey's session closes with it, when the attempt ends
            // first.
            let why = tokio::select! {
                facts = survey_facts(session, &name, &dir) => {
                    let event = SurveyEvent {
                        attempt: n,
                        facts: facts.as_ref().ok().cloned(),
                        problem: facts.as_ref().err().cloned(),
                    };
                    let failed = facts.is_err();
                    told.send_replace(Some(facts));
                    peer.push(Event::Survey(Box::new(event)));
                    if failed { "its survey failed" } else { ended.await }
                }
                why = &mut ended => why,
            };
            // Its password is wiped as it drops; a dropped handle does not
            // abort this task.
            let gone = held.lock().unwrap_or_else(|e| e.into_inner()).remove(&n);
            if gone.is_some() {
                tracing::info!(attempt = n, why, "attempt forgotten");
            }
        })
    };
    holding.insert(
        n,
        Held {
            peer: peer.clone(),
            tried: Tried {
                account: signed.account,
                password: signed.password,
                survey,
            },
            task,
        },
    );
    drop(holding);
    tracing::info!(attempt = n, gmail, "signed in, surveying");
    Ok(TrySignInAnswer { attempt: n, gmail })
}

/// `forget_attempt`: `peer`'s attempt `n` dropped at once, its survey
/// stopped and its password wiped. One not held (forgotten already,
/// another's) is answered the same: there is nothing of it to keep.
pub(crate) fn forget(daemon: &Daemon, peer: &Peer, n: u64) -> Result<DoneAnswer, Problem> {
    only_the_user(
        peer,
        "Agents cannot add an account: the user does, in Hocus Owl's window.",
    )?;
    if let Some(held) = daemon.attempts.take(n, peer) {
        held.task.abort();
        // Dropped here: the password is wiped.
        drop(held);
        tracing::info!(attempt = n, why = "the user closed it", "attempt forgotten");
    }
    Ok(DoneAnswer {
        words: "The sign-in is forgotten: nothing was added.".to_owned(),
    })
}

/// `add_account` from an attempt: its survey waited for, then the account
/// written. The attempt is forgotten whatever the outcome.
pub(crate) async fn add_from_attempt(
    daemon: &Arc<Daemon>,
    peer: &Peer,
    n: u64,
    name: String,
    colour: Option<Colour>,
    presence: Presence,
) -> Result<AddAccountAnswer, Problem> {
    only_the_user(
        peer,
        "Agents cannot add an account: the user does, in Hocus Owl's window.",
    )?;
    let Some(mut held) = daemon.attempts.take(n, peer) else {
        return Err(Problem::new(
            code::NO_SUCH_ATTEMPT,
            "This sign-in is no longer held (after 30 minutes, or another window's): sign in \
             again.",
        ));
    };
    let facts = loop {
        if let Some(facts) = held.tried.survey.borrow_and_update().clone() {
            break facts;
        }
        if held.tried.survey.changed().await.is_err() {
            break Err(Problem::new(
                code::SURVEY_FAILED,
                "Looking at the account before copying stopped: sign in again.",
            ));
        }
    };
    // Its task would only forget it now: it is ours.
    held.task.abort();
    let facts = facts?;
    let Held { tried, .. } = held;
    let Tried {
        account, password, ..
    } = tried;
    daemon
        .write_account(
            account,
            password,
            Chosen {
                name,
                colour,
                presence,
            },
            facts,
        )
        .await
}
