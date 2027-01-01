//! The schema's versions (`PRAGMA user_version`) and the migrations between
//! them: numbered SQL files in `migrations/`, each run in its own
//! transaction with its `user_version`. A migration only adds (tables,
//! columns, indexes) and never drops data it does not know (SYNC-08); a
//! table it must rebuild keeps every row and id (0002's `messages`).

use rusqlite::{Connection, OptionalExtension, TransactionBehavior};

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
pub const MIGRATIONS: &[Migration] = &[
    Migration {
        version: 1,
        sql: include_str!("../migrations/0001_schema_v1.sql"),
    },
    Migration {
        version: 2,
        sql: include_str!("../migrations/0002_copy.sql"),
    },
    Migration {
        version: 3,
        sql: include_str!("../migrations/0003_threads.sql"),
    },
    Migration {
        version: 4,
        sql: include_str!("../migrations/0004_search.sql"),
    },
    Migration {
        version: 5,
        sql: include_str!("../migrations/0005_apart_conversations.sql"),
    },
    Migration {
        version: 6,
        sql: include_str!("../migrations/0006_facts.sql"),
    },
    Migration {
        version: 7,
        sql: include_str!("../migrations/0007_gestures.sql"),
    },
    Migration {
        version: 8,
        sql: include_str!("../migrations/0008_place_modseq.sql"),
    },
    Migration {
        version: 9,
        sql: include_str!("../migrations/0009_drafts_outbox.sql"),
    },
    Migration {
        version: 10,
        sql: include_str!("../migrations/0010_notified.sql"),
    },
    Migration {
        version: 11,
        sql: include_str!("../migrations/0011_outbox_told.sql"),
    },
    Migration {
        version: 12,
        sql: include_str!("../migrations/0012_new_since.sql"),
    },
    Migration {
        version: 13,
        sql: include_str!("../migrations/0013_pruning.sql"),
    },
    Migration {
        version: 14,
        sql: include_str!("../migrations/0014_sent_copy_appending.sql"),
    },
    Migration {
        version: 15,
        sql: include_str!("../migrations/0015_drafts_on_server.sql"),
    },
    Migration {
        version: 16,
        sql: include_str!("../migrations/0016_draft_signed.sql"),
    },
    Migration {
        version: 17,
        sql: include_str!("../migrations/0017_outbox_copy_from.sql"),
    },
    Migration {
        version: 18,
        sql: include_str!("../migrations/0018_draft_formats.sql"),
    },
    Migration {
        version: 19,
        sql: include_str!("../migrations/0019_draft_untouched.sql"),
    },
    Migration {
        version: 20,
        sql: include_str!("../migrations/0020_draft_beside.sql"),
    },
    Migration {
        version: 21,
        sql: include_str!("../migrations/0021_version_appended.sql"),
    },
    Migration {
        version: 22,
        sql: include_str!("../migrations/0022_draft_opening.sql"),
    },
    Migration {
        version: 23,
        sql: include_str!("../migrations/0023_unsubscribe.sql"),
    },
    Migration {
        version: 24,
        sql: include_str!("../migrations/0024_invitations.sql"),
    },
];

/// The version this program reads and writes.
pub const LATEST: i64 = match MIGRATIONS.last() {
    Some(last) => last.version,
    None => 0,
};

pub fn version(db: &Connection) -> Result<i64, StoreError> {
    db.query_row("PRAGMA user_version", [], |r| r.get(0))
        .map_err(StoreError::sqlite("reading the schema's version"))
}

/// Runs the migrations of `list` the store has not had yet, each in its
/// own transaction: a kill between two leaves the store at one of them.
/// The caller has refused a store newer than `list`.
///
/// Foreign keys are off while they run, as SQLite's procedure for
/// rebuilding a table asks (a pragma a transaction cannot change), and
/// each migration's are checked before its commit.
pub fn migrate(db: &mut Connection, list: &[Migration]) -> Result<i64, StoreError> {
    let from = version(db)?;
    if list.iter().all(|m| m.version <= from) {
        return Ok(from);
    }
    let keys: bool = db
        .query_row("PRAGMA foreign_keys", [], |r| r.get(0))
        .map_err(StoreError::sqlite("reading the foreign keys' pragma"))?;
    db.pragma_update(None, "foreign_keys", false)
        .map_err(StoreError::sqlite("turning foreign keys off to migrate"))?;
    let migrated = run(db, list, from);
    db.pragma_update(None, "foreign_keys", keys)
        .map_err(StoreError::sqlite("turning foreign keys back on"))?;
    migrated
}

fn run(db: &mut Connection, list: &[Migration], from: i64) -> Result<i64, StoreError> {
    let mut at = from;
    for m in list.iter().filter(|m| m.version > from) {
        let tx = db
            .transaction_with_behavior(TransactionBehavior::Immediate)
            .map_err(StoreError::sqlite("starting a migration"))?;
        tx.execute_batch(m.sql)
            .map_err(StoreError::sqlite("running a migration"))?;
        let broken: Option<String> = tx
            .query_row("PRAGMA foreign_key_check", [], |r| r.get(0))
            .optional()
            .map_err(StoreError::sqlite("checking a migration's foreign keys"))?;
        if let Some(table) = broken {
            return Err(StoreError::Corrupt {
                doing: "checking a migration's foreign keys",
                what: table,
            });
        }
        tx.pragma_update(None, "user_version", m.version)
            .map_err(StoreError::sqlite("recording a migration"))?;
        tx.commit()
            .map_err(StoreError::sqlite("committing a migration"))?;
        tracing::info!(version = m.version, "store migrated");
        at = m.version;
    }
    Ok(at)
}
