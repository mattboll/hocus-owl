//! Messages the user wants whole now (window-reading.md, section 14:
//! `fetch_now`): a header-only message opened in the window, fetched over
//! the session the account already holds, never a connection of its own
//! (SYNC-51), within the budget and counted in the ledger as the copy's
//! bodies are. The account's runners serve the queue between two steps;
//! the copy yields to it.

use std::collections::VecDeque;
use std::num::NonZeroU32;
use std::sync::{Arc, Mutex};

use owl_imap::ReadSession;
use owl_store::{TransferKind, WantedAt};
use owl_types::LocalId;
use tokio::sync::{Notify, oneshot};

use crate::clock::Clock;
use crate::copy::{Copy, CopyError, Outcome, batch_bytes};
use crate::storage::Storage;

/// How a wanted message came out.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum FetchedNow {
    /// Whole now.
    Whole,
    /// It was whole already.
    WasWhole,
    /// It is at no place on the server the copy knows: gone, or not yet
    /// located.
    Nowhere,
    /// No such message in the store.
    Missing,
    /// The budget would be passed: nothing before `resumes_at` (UTC
    /// seconds).
    Limited { resumes_at: i64 },
    /// The disk refused the write.
    DiskFull,
    /// The session failed on the way: the account's runner says why.
    Failed,
}

type Asked = (LocalId, oneshot::Sender<FetchedNow>);

/// The queue of wanted messages: shared by the background process, which
/// asks, and the account's runners, which serve it. Cloned, it is the
/// same queue.
#[derive(Debug, Clone, Default)]
pub struct Wanted(Arc<Inner>);

#[derive(Debug, Default)]
struct Inner {
    queue: Mutex<VecDeque<Asked>>,
    /// Told when a message is asked: a runner at rest wakes.
    asked: Notify,
}

impl Wanted {
    /// Asks for `id` whole; the answer comes once a session served it.
    pub fn ask(&self, id: LocalId) -> oneshot::Receiver<FetchedNow> {
        let (tx, rx) = oneshot::channel();
        self.lock().push_back((id, tx));
        self.0.asked.notify_one();
        rx
    }

    /// Whether a message waits.
    pub fn is_waiting(&self) -> bool {
        // Answers no one waits for any more are not worth a session.
        let mut queue = self.lock();
        queue.retain(|(_, tx)| !tx.is_closed());
        !queue.is_empty()
    }

    /// A message was asked since the last call.
    pub async fn asked(&self) {
        self.0.asked.notified().await;
    }

    fn next(&self) -> Option<Asked> {
        self.lock().pop_front()
    }

    fn lock(&self) -> std::sync::MutexGuard<'_, VecDeque<Asked>> {
        self.0.queue.lock().unwrap_or_else(|e| e.into_inner())
    }

    /// Fetches every waiting message whole over `session`, each answered.
    /// A session's error ends it: the messages after stay queued, the one
    /// on the way is told [`FetchedNow::Failed`].
    pub async fn serve<S: Storage, C: Clock>(
        &self,
        copy: &Copy<'_, S, C>,
        session: &mut ReadSession,
        gmail: bool,
    ) -> Result<(), CopyError> {
        while let Some((id, tx)) = self.next() {
            if tx.is_closed() {
                continue;
            }
            match fetch(copy, session, id, gmail).await {
                Ok(fetched) => {
                    tracing::info!(message = id.0, outcome = ?fetched, "fetched now");
                    let _ = tx.send(fetched);
                }
                Err(e) => {
                    let _ = tx.send(FetchedNow::Failed);
                    return Err(e);
                }
            }
        }
        Ok(())
    }
}

/// One wanted message: found in the store, its mailbox examined, its
/// bytes within the budget, then fetched as the copy fetches a body.
async fn fetch<S: Storage, C: Clock>(
    copy: &Copy<'_, S, C>,
    session: &mut ReadSession,
    id: LocalId,
    gmail: bool,
) -> Result<FetchedNow, CopyError> {
    let at = copy.storage.run(move |s| s.wanted_at(id)).await??;
    let queued = match at {
        WantedAt::Whole => return Ok(FetchedNow::WasWhole),
        WantedAt::Missing => return Ok(FetchedNow::Missing),
        WantedAt::Nowhere => return Ok(FetchedNow::Nowhere),
        WantedAt::At(queued) => queued,
    };
    let group = vec![queued];
    let need = batch_bytes(&group);
    let free = copy.free_under(copy.settings().budget).await?;
    if need > free {
        let (now, budget) = (copy.clock.now(), copy.settings().budget);
        let resumes_at = copy
            .storage
            .run(move |s| s.budget_frees_at(now, need, budget))
            .await??;
        return Ok(FetchedNow::Limited {
            resumes_at: resumes_at.max(now + 1),
        });
    }
    let examined = session.examine(&group[0].at.mailbox).await?;
    let validity = examined.uid_validity.and_then(NonZeroU32::new);
    if validity != Some(group[0].at.validity.0) {
        // The mailbox moved under the copy: its next catch-up re-maps it.
        return Ok(FetchedNow::Nowhere);
    }
    let stopped = copy
        .fetch_group(session, group, gmail, TransferKind::Bodies)
        .await?;
    if stopped == Some(Outcome::DiskFull) {
        return Ok(FetchedNow::DiskFull);
    }
    let after = copy.storage.run(move |s| s.wanted_at(id)).await??;
    Ok(match after {
        WantedAt::Whole => FetchedNow::Whole,
        WantedAt::Missing => FetchedNow::Missing,
        WantedAt::At(_) | WantedAt::Nowhere => FetchedNow::Nowhere,
    })
}
