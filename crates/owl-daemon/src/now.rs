//! What the window asks of an account's sync now (window-reading.md,
//! section 14): an account on demand caught up as it is opened, and a
//! header-only message fetched whole, within the budget, over the session
//! the account holds.

use std::sync::Arc;
use std::time::Duration;

use owl_link::{DoneAnswer, FetchNowAnswer, Peer, Problem};
use owl_sync::FetchedNow;
use owl_types::{AccountId, LocalId, Reason};
use serde_json::Value;

use crate::code;
use crate::daemon::{Daemon, answer, only_the_user};
use crate::syncing::Run;

/// How long `fetch_now` waits for its message before answering that it
/// is on its way: a copy's batch in flight ends first.
const WAIT_FOR_IT: Duration = Duration::from_secs(60);

/// `catch_up`.
pub(crate) async fn catch_up(
    daemon: &Arc<Daemon>,
    peer: &Peer,
    id: &AccountId,
) -> Result<Value, Problem> {
    only_the_user(peer, "Agents cannot make an account connect.")?;
    let (_, allowed) = daemon.writer(id)?;
    let name = allowed.name;
    if !daemon.catch_up(id) {
        return Err(Problem::new(
            code::STOPPING,
            format!("{name} has no sync running now."),
        ));
    }
    tracing::info!(account = %id, "catch-up asked");
    answer(DoneAnswer {
        words: format!("{name} is catching up with its server."),
    })
}

/// `fetch_now`.
pub(crate) async fn fetch_now(
    daemon: &Arc<Daemon>,
    peer: &Peer,
    id: &AccountId,
    message: LocalId,
) -> Result<Value, Problem> {
    only_the_user(peer, "Agents cannot make an account fetch mail.")?;
    let (_, allowed) = daemon.writer(id)?;
    let name = allowed.name;
    // An account that cannot reach its server now says why at once.
    if let Some(running) = daemon.running(id) {
        let why = match &running.run {
            Run::Offline(words)
            | Run::NeedsSignIn(words)
            | Run::Unavailable(words)
            | Run::Error(words) => Some(words.to_string()),
            Run::Limited {
                words: Some(words), ..
            } => Some(words.to_string()),
            Run::Limited {
                words: None,
                resumes_at,
            } => return Err(budget_spent(&name, *resumes_at)),
            Run::WaitingToStart => Some(format!(
                "{name}'s copy waits for your go: nothing is fetched before it."
            )),
            _ => None,
        };
        if let Some(words) = why {
            return Err(Problem::new(code::NOT_CONNECTED, words));
        }
    }
    let Some(asked) = daemon.want(id, message) else {
        return Err(Problem::new(
            code::STOPPING,
            format!("{name} has no sync running now."),
        ));
    };
    tracing::info!(account = %id, message = message.0, "message wanted whole now");
    let fetched = match tokio::time::timeout(WAIT_FOR_IT, asked).await {
        Ok(Ok(fetched)) => fetched,
        Ok(Err(_)) => {
            return Err(Problem::new(
                code::STOPPING,
                format!("{name}'s sync stopped before the message came."),
            ));
        }
        Err(_) => {
            return answer(FetchNowAnswer {
                whole: false,
                words: format!(
                    "The message is on its way: {name}'s connection is busy, it comes next."
                ),
            });
        }
    };
    match fetched {
        FetchedNow::Whole => answer(FetchNowAnswer {
            whole: true,
            words: "The message is here whole.".to_owned(),
        }),
        FetchedNow::WasWhole => answer(FetchNowAnswer {
            whole: true,
            words: "The message was here whole already.".to_owned(),
        }),
        FetchedNow::Missing => Err(Problem::new(
            code::NOT_FOUND,
            format!("There is no message {} in {name}.", message.0),
        )),
        FetchedNow::Nowhere => Err(Problem::new(
            code::NOT_ON_SERVER,
            "The message is no longer where the server had it: the next catch-up finds it, or \
             it was deleted there.",
        )),
        FetchedNow::Limited { resumes_at } => Err(budget_spent(&name, resumes_at)),
        FetchedNow::DiskFull => Err(Problem::new(
            code::DISK_FULL,
            "The disk is full: the message cannot be kept here.",
        )),
        FetchedNow::Failed => Err(Problem::new(
            code::NOT_CONNECTED,
            format!("The connection to {name}'s server failed on the way: try again."),
        )),
    }
}

/// The budget of the rolling 24 hours is spent until `resumes_at` (UTC
/// seconds): its reason as the code.
fn budget_spent(name: &str, resumes_at: i64) -> Problem {
    let at = chrono::DateTime::from_timestamp(resumes_at, 0)
        .map(|t| t.with_timezone(&chrono::Local).format("%H:%M").to_string())
        .unwrap_or_default();
    Problem::new(
        Reason::Budget.as_str(),
        format!(
            "{name} fetched its budget of the last 24 hours: this message comes after about {at}."
        ),
    )
}
