//! Which connection's composer is on which draft (writing.md, section 4).
//! A draft is `open` for a composer's life, and a window that dies says
//! nothing: when its connection ends, the drafts it held are closed as
//! `draft_close` closes them, so that one never changed ends and the
//! others go to the server as any closed draft. Kept in memory: a
//! connection is this run's, and a store that opens has no composer on any
//! draft (its writer closes those a run before left open).

use std::sync::{Arc, Mutex, Weak};

use owl_link::Peer;
use owl_types::{AccountId, DraftId};

use crate::daemon::{Daemon, lock};

/// The drafts open in a composer, each with the connection that opened it.
#[derive(Debug, Default)]
pub(crate) struct Held(Mutex<Vec<(Peer, AccountId, DraftId)>>);

impl Held {
    /// `peer`'s composer is on `draft` from now on.
    pub(super) fn hold(&self, peer: &Peer, account: &AccountId, draft: DraftId) {
        let mut held = lock(&self.0);
        if !held
            .iter()
            .any(|(p, a, d)| p.same(peer) && a == account && *d == draft)
        {
            held.push((peer.clone(), account.clone(), draft));
        }
    }

    /// `peer`'s composer is on `draft` no more: closed, sent or discarded.
    pub(super) fn release(&self, peer: &Peer, account: &AccountId, draft: DraftId) {
        lock(&self.0).retain(|(p, a, d)| !(p.same(peer) && a == account && *d == draft));
    }

    /// What `peer` held, and holds no more.
    fn take(&self, peer: &Peer) -> Vec<(AccountId, DraftId)> {
        let mut held = lock(&self.0);
        let (gone, kept) = std::mem::take(&mut *held)
            .into_iter()
            .partition(|(p, ..)| p.same(peer));
        *held = kept;
        gone.into_iter().map(|(_, a, d)| (a, d)).collect()
    }

    /// Whether a composer still there is on `draft`.
    fn holds(&self, account: &AccountId, draft: DraftId) -> bool {
        lock(&self.0)
            .iter()
            .any(|(p, a, d)| a == account && *d == draft && !p.is_gone())
    }
}

/// A client welcomed: when its connection ends, however it does (the
/// window closed, killed, its link cut), the drafts it held are closed.
pub(crate) fn watch(daemon: &Arc<Daemon>, peer: &Peer) {
    // Not kept alive by a connection's wait.
    let (daemon, peer) = (Arc::downgrade(daemon), peer.clone());
    tokio::spawn(async move {
        peer.left().await;
        let Some(daemon) = Weak::upgrade(&daemon) else {
            return;
        };
        for (account, draft) in daemon.held.take(&peer) {
            match close_left(&daemon, &account, draft).await {
                Ok(true) => tracing::info!(
                    account = %account,
                    draft = draft.0,
                    "a draft left open by a connection that ended: closed"
                ),
                Ok(false) => {}
                // The account went, or this process stops: a store that
                // opens closes it.
                Err(problem) => tracing::warn!(
                    account = %account,
                    draft = draft.0,
                    code = %problem.code,
                    "a draft left open by a connection that ended is not closed"
                ),
            }
        }
    });
}

/// Closes a draft its connection left open, unless another composer is on
/// it; whether it did.
async fn close_left(
    daemon: &Arc<Daemon>,
    id: &AccountId,
    draft: DraftId,
) -> Result<bool, owl_link::Problem> {
    let account = super::account(daemon, id)?;
    let (held, of, name) = (Arc::clone(&daemon.held), id.clone(), account.name.clone());
    super::on_store(&account, move |store| {
        // On the writer, as an opening's hold is taken: a composer that
        // opened the draft meanwhile keeps it open.
        if held.holds(&of, draft) {
            return Ok(false);
        }
        super::close(store, &name, draft).map(|_| true)
    })
    .await
}
