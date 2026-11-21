//! The schema's versions (`PRAGMA user_version`) and the migrations between
//! them: numbered SQL files in `migrations/`, each run in its own
//! transaction with its `user_version`. A migration only adds (tables,
//! columns, indexes) and never drops data it does not know (SYNC-08).

use rusqlite::{Connection, TransactionBehavior};

use crate::error::StoreError;

/// One step of the schema.
#[derive(Debug, Clone, Copy)]
pub struct Migration {
    /// The `user_version` it leaves; the previous one plus one.
    pub version: i64,
    pub sql: &'static str,
}

/// Every migration, in order. Each has its test: a store at the previous
/// version, with rows, migrated, every row still there.
pub const MIGRATIONS: &[Migration] = &[Migration {
    version: 1,
    sql: include_str!("../migrations/0001_schema_v1.sql"),
}];

/// The version this program reads and writes.
pub const LATEST: i64 = MIGRATIONS[MIGRATIONS.len() - 1].version;

pub fn version(db: &Connection) -> Result<i64, StoreError> {
    db.query_row("PRAGMA user_version", [], |r| r.get(0))
        .map_err(StoreError::sqlite("reading the schema's version"))
}

/// Runs the migrations of `list` the store has not had yet, each in its
/// own transaction: a kill between two leaves the store at one of them.
/// The caller has refused a store newer than `list`.
pub fn migrate(db: &mut Connection, list: &[Migration]) -> Result<i64, StoreError> {
    let from = version(db)?;
    let mut at = from;
    for m in list.iter().filter(|m| m.version > from) {
        let tx = db
            .transaction_with_behavior(TransactionBehavior::Immediate)
            .map_err(StoreError::sqlite("starting a migration"))?;
        tx.execute_batch(m.sql)
            .map_err(StoreError::sqlite("running a migration"))?;
        tx.pragma_update(None, "user_version", m.version)
            .map_err(StoreError::sqlite("recording a migration"))?;
        tx.commit()
            .map_err(StoreError::sqlite("committing a migration"))?;
        tracing::info!(version = m.version, "store migrated");
        at = m.version;
    }
    Ok(at)
}
