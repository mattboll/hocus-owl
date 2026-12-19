//! Phases 2 and 3: bodies fetched newest first in batches the budget
//! allows, each stored as it arrives.

use std::collections::{HashMap, HashSet, VecDeque};
use std::num::NonZeroU32;

use owl_imap::{Item, ReadSession};
use owl_store::{Fetch, PutError, Queued, Store, TransferKind};
use owl_types::{LocalId, Uid, UidValidity};

use crate::clock::Clock;
use crate::message;
use crate::storage::{Gone, Storage};

use super::{
    BATCH_BYTES, BATCH_MESSAGES, COMMAND_BYTES, Copy, CopyError, How, IN_FLIGHT, LINE_BYTES,
    NO_UIDVALIDITY, Outcome, Place, Step, paused_or, put_error,
};

impl<'a, S: Storage, C: Clock> Copy<'a, S, C> {
    /// Phases 2 and 3: messages not yet whole, newest first, those since
    /// `since` only when given, in batches the budget allows.
    pub(super) async fn bodies(
        &self,
        session: &mut ReadSession,
        since: Option<i64>,
        gmail: bool,
    ) -> Step {
        loop {
            if self.paused().await? {
                return Ok(Some(Outcome::Paused));
            }
            if self.yields() {
                return Ok(Some(Outcome::Yielded));
            }
            let free = self.free().await?;
            let room = free.saturating_sub(COMMAND_BYTES + LINE_BYTES);
            let max_bytes = BATCH_BYTES.min(room).max(1);
            let queue = self
                .storage
                .run(move |s| s.queue(since, BATCH_MESSAGES, max_bytes))
                .await??;
            if queue.is_empty() {
                return Ok(None);
            }
            let mut queue = queue;
            // The queue counts sizes only; each message's lines too must fit.
            while queue.len() > 1 && batch_bytes(&queue) > free {
                queue.pop();
            }
            let need = batch_bytes(&queue);
            if need > free {
                return Ok(Some(self.limited(need).await?));
            }
            // By mailbox, in the queue's order.
            let mut groups: Vec<Vec<Queued>> = Vec::new();
            for q in queue {
                match groups.last_mut() {
                    Some(group) if group.first().is_some_and(|g| g.at.mailbox == q.at.mailbox) => {
                        group.push(q)
                    }
                    _ => groups.push(vec![q]),
                }
            }
            for group in groups {
                let Some(first) = group.first() else {
                    continue;
                };
                let examined = session.examine(&first.at.mailbox).await?;
                // Without it, the queue would be read again as it is, for
                // ever (#77).
                let Some(validity) = examined.uid_validity.and_then(NonZeroU32::new) else {
                    return Err(CopyError::Unusable(NO_UIDVALIDITY));
                };
                if validity != first.at.validity.0 {
                    let place = Place {
                        wire: first.at.mailbox.clone(),
                        role: None,
                        how: How::Whole,
                    };
                    self.checked_validity(session, &place, UidValidity(validity), gmail)
                        .await?;
                    // The queue is read again under what the store now
                    // knows.
                    break;
                }
                if let Some(outcome) = self
                    .fetch_group(session, group, gmail, TransferKind::Bodies)
                    .await?
                {
                    return Ok(Some(outcome));
                }
            }
        }
    }

    /// One body fetch in the examined mailbox: each message stored as it
    /// arrives, a few at most waiting for the disk.
    pub(crate) async fn fetch_group(
        &self,
        session: &mut ReadSession,
        group: Vec<Queued>,
        gmail: bool,
        kind: TransferKind,
    ) -> Step {
        let need = batch_bytes(&group);
        let set = group
            .iter()
            .map(|q| q.at.uid.to_string())
            .collect::<Vec<_>>()
            .join(",");
        let day = chrono::DateTime::from_timestamp(self.clock.now(), 0)
            .map(|d| d.format("%Y-%m-%d").to_string())
            .unwrap_or_default();
        let mut by_uid: HashMap<u32, Queued> =
            group.into_iter().map(|q| (q.at.uid.get(), q)).collect();
        let ledger = self.ledger();
        let id = ledger.reserve(kind, need).await?;
        let before = session.received();
        let mut outcome = None;
        let mut seen = HashSet::new();
        let read = async {
            let mut fetching = session
                .uid_fetch_start(&set, &[Item::Message], None)
                .await?;
            let mut pending = VecDeque::new();
            while let Some(fetched) = fetching.next().await? {
                let (Some(q), Some(raw)) = (by_uid.get(&fetched.uid), fetched.message) else {
                    continue;
                };
                seen.insert(fetched.uid);
                let fetch = Fetch {
                    mailbox: q.at.mailbox.clone(),
                    uidvalidity: q.at.validity.0.get(),
                    uid: q.at.uid.get(),
                    day: day.clone(),
                };
                let (message, date) = (q.id, q.internal_date);
                let account = self.settings.account.clone();
                pending.push_back(
                    self.storage
                        .run(move |s| complete(s, message, &raw, date, fetch, gmail, &account)),
                );
                while pending.len() > IN_FLIGHT {
                    let Some(done) = pending.pop_front() else {
                        break;
                    };
                    if let Some(stop) = stored(done.await)? {
                        outcome = Some(stop);
                        return Ok::<_, CopyError>(false);
                    }
                }
            }
            drop(fetching);
            while let Some(done) = pending.pop_front() {
                if let Some(stop) = stored(done.await)? {
                    outcome = Some(stop);
                    return Ok(false);
                }
            }
            Ok(true)
        }
        .await;
        ledger.settle(id, session.received() - before).await?;
        let whole = read?;
        if !whole {
            return Ok(outcome);
        }
        // Asked and not given, by a fetch the server ended with OK: gone
        // from that place, kept here (SYNC-01).
        by_uid.retain(|uid, _| !seen.contains(uid));
        if !by_uid.is_empty() {
            let gone: Vec<Uid> = by_uid.into_values().map(|q| q.at).collect();
            tracing::info!(
                places = gone.len(),
                "messages gone from the server's mailbox"
            );
            self.storage
                .run(move |s| gone.iter().try_for_each(|at| s.mark_gone(at).map(|_| ())))
                .await??;
        }
        Ok(None)
    }
}

/// What a batch of bodies is reserved at.
pub(crate) fn batch_bytes(batch: &[Queued]) -> u64 {
    batch.iter().map(|q| q.size + LINE_BYTES).sum::<u64>() + COMMAND_BYTES
}

fn stored(done: std::result::Result<std::result::Result<(), PutError>, Gone>) -> Step {
    match done? {
        Ok(()) => Ok(None),
        Err(e) => put_error(e),
    }
}

/// One whole message, on the store's thread, fetched as `fetch` logs. Off
/// Gmail, bytes that are a stored message's left without a place by a
/// re-map go back to it.
fn complete(
    s: &mut Store,
    id: LocalId,
    raw: &[u8],
    internal_date: i64,
    fetch: Fetch,
    gmail: bool,
    account: &owl_facts::Account,
) -> std::result::Result<(), PutError> {
    if !gmail {
        let hash = owl_store::hash_of(raw).to_string();
        if let Some(stored) = s.placeless_with_blob(&hash)?
            && stored != id
        {
            s.merge_headers_into(id, stored)?;
            return Ok(());
        }
    }
    let done = s.complete(id, &message::whole(raw, internal_date, fetch, account));
    paused_or(s, done.map(|_| ()))
}
