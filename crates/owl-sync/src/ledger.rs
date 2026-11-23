//! The budget's ledger, kept in the store (spike 8's rule): a command
//! that downloads reserves its bytes in a row committed before it is sent,
//! then settles the row to what came, whatever its end. A kill between the
//! two leaves the reservation counted: the ledger overcounts, never under.
//! The first copy, keeping up and the messages wanted now all charge it
//! through this one type.

use owl_imap::{Fetched, Item, ReadSession};
use owl_store::{TransferId, TransferKind};

use crate::clock::Clock;
use crate::copy::Result;
use crate::storage::Storage;

/// The ledger of the store behind `storage`, at `clock`'s time.
pub(crate) struct Ledger<'a, S, C> {
    storage: &'a S,
    clock: &'a C,
}

impl<'a, S: Storage, C: Clock> Ledger<'a, S, C> {
    pub(crate) fn new(storage: &'a S, clock: &'a C) -> Self {
        Ledger { storage, clock }
    }

    /// Reserves `need` bytes of `kind`, committed before the command that
    /// downloads them is sent.
    pub(crate) async fn reserve(&self, kind: TransferKind, need: u64) -> Result<TransferId> {
        let at = self.clock.now();
        Ok(self
            .storage
            .run(move |s| s.reserve_bytes(kind, need, at))
            .await??)
    }

    /// Settles a reservation to the bytes that came.
    pub(crate) async fn settle(&self, id: TransferId, received: u64) -> Result<()> {
        self.storage
            .run(move |s| s.settle_bytes(id, received))
            .await??;
        Ok(())
    }

    /// A `UID FETCH` charged to the ledger: `need` reserved and committed
    /// before it is sent, then settled to the bytes that came, whatever its
    /// end.
    pub(crate) async fn fetch(
        &self,
        session: &mut ReadSession,
        kind: TransferKind,
        need: u64,
        set: &str,
        items: &[Item],
    ) -> Result<Vec<Fetched>> {
        let id = self.reserve(kind, need).await?;
        let before = session.received();
        let result = session.uid_fetch(set, items, None).await;
        self.settle(id, session.received() - before).await?;
        Ok(result?)
    }

    /// Bytes the rolling window still allows under `budget`.
    pub(crate) async fn free(&self, budget: u64) -> Result<u64> {
        let now = self.clock.now();
        let spent = self.storage.run(move |s| s.spent_bytes(now)).await??;
        Ok(budget.saturating_sub(spent))
    }

    /// When `need` bytes fit under `budget` again: a second from now at
    /// the soonest, as a need above the whole budget goes alone in an
    /// empty window.
    pub(crate) async fn frees_at(&self, need: u64, budget: u64) -> Result<i64> {
        let now = self.clock.now();
        let resumes_at = self
            .storage
            .run(move |s| s.budget_frees_at(now, need, budget))
            .await??;
        Ok(resumes_at.max(now + 1))
    }
}
