//! The budget's ledger (copy.md, section 6; SYNC-50, CONT-48): before
//! each command that downloads, a row reserving its expected bytes is
//! committed; after, it is settled to the bytes received. A crash leaves
//! the reservation counted: one batch overcounted at most, never
//! undercounted. Instants are UTC seconds, so the rolling window survives
//! restarts; the caller gives them (the sync's clock, a test's).

use rusqlite::params;

use crate::error::StoreError;
use crate::store::Store;

/// The budget's rolling window.
pub const WINDOW_SECS: i64 = 24 * 60 * 60;

/// What a download was for.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum TransferKind {
    /// The facts before copying.
    Survey,
    Headers,
    /// Whole messages for the copy.
    Bodies,
    /// New mail, fetched whole at once.
    NewMail,
    /// Catch-ups: flags, labels, UIDs.
    KeepingUp,
}

impl TransferKind {
    fn as_str(self) -> &'static str {
        match self {
            TransferKind::Survey => "survey",
            TransferKind::Headers => "headers",
            TransferKind::Bodies => "bodies",
            TransferKind::NewMail => "new_mail",
            TransferKind::KeepingUp => "keeping_up",
        }
    }
}

/// A ledger row.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub struct TransferId(pub i64);

impl Store {
    /// Reserves `bytes` at `at` (UTC seconds), committed before the
    /// download starts.
    pub fn reserve_bytes(
        &mut self,
        kind: TransferKind,
        bytes: u64,
        at: i64,
    ) -> Result<TransferId, StoreError> {
        self.db
            .query_row(
                "INSERT INTO transfers (at, kind, reserved) VALUES (?1, ?2, ?3) RETURNING id",
                params![at, kind.as_str(), bytes as i64],
                |r| r.get(0),
            )
            .map(TransferId)
            .map_err(StoreError::sqlite("reserving bytes in the ledger"))
    }

    /// The bytes a reserved download received.
    pub fn settle_bytes(&mut self, id: TransferId, received: u64) -> Result<(), StoreError> {
        self.db
            .execute(
                "UPDATE transfers SET received = ?2 WHERE id = ?1",
                params![id.0, received as i64],
            )
            .map(|_| ())
            .map_err(StoreError::sqlite("settling bytes in the ledger"))
    }

    /// The bytes counted in the rolling window that ends at `now`: what
    /// each settled row received, what each unsettled one reserved.
    pub fn spent_bytes(&self, now: i64) -> Result<u64, StoreError> {
        self.db
            .query_row(
                "SELECT coalesce(sum(coalesce(received, reserved)), 0) FROM transfers
                 WHERE at > ?1 AND at <= ?2",
                params![now - WINDOW_SECS, now],
                |r| r.get::<_, i64>(0),
            )
            .map(|n| n.max(0) as u64)
            .map_err(StoreError::sqlite("summing the ledger"))
    }

    /// When `need` more bytes fit under `budget` in the rolling window:
    /// `now` if they fit now, else the instant enough of the window's rows
    /// are 24 hours old. A need above the whole budget waits for an empty
    /// window.
    pub fn budget_frees_at(&self, now: i64, need: u64, budget: u64) -> Result<i64, StoreError> {
        let need = need.min(budget);
        let mut statement = self
            .db
            .prepare(
                "SELECT at, coalesce(received, reserved) FROM transfers
                 WHERE at > ?1 AND at <= ?2 ORDER BY at, id",
            )
            .map_err(StoreError::sqlite("reading the ledger"))?;
        let rows: Vec<(i64, i64)> = statement
            .query_map(params![now - WINDOW_SECS, now], |r| {
                Ok((r.get(0)?, r.get(1)?))
            })
            .and_then(|rows| rows.collect())
            .map_err(StoreError::sqlite("reading the ledger"))?;
        let mut spent: u64 = rows.iter().map(|(_, b)| (*b).max(0) as u64).sum();
        if spent.saturating_add(need) <= budget {
            return Ok(now);
        }
        for (at, bytes) in rows {
            spent = spent.saturating_sub(bytes.max(0) as u64);
            if spent.saturating_add(need) <= budget {
                return Ok(at + WINDOW_SECS);
            }
        }
        Ok(now)
    }
}
