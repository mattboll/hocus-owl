//! Pruning (daily-use.md, section 11; #144): what the store keeps of what
//! was asked need not grow forever. Records long ended, the change feed,
//! drafts sent or deleted, the bytes of sends long gone, the fetch log's
//! old rows; then each file no row names any more. Never a message: the
//! store keeps what the server said, forever.
//!
//! A step is one transaction of [`STEP_ROWS`] rows at most, so the
//! writer's other jobs (a gesture first) never wait long behind it; the
//! background process asks for steps until none is left. Each step's files
//! go after its commit: a kill between the two leaves files no row names,
//! which the next start's sweep removes. No VACUUM: the file keeps its
//! size and reuses its free pages.
//!
//! The newest row of the journal, the drafts and the change feed is never
//! pruned, nor a record naming a message id above every message's: an id
//! is never given twice.

use std::collections::{BTreeSet, HashSet};

use rusqlite::{OptionalExtension, Transaction, params};

use crate::BLOBS;
use crate::blob::path_of;
use crate::copy::CopyPhase;
use crate::error::StoreError;
use crate::faults::{Step, hook, next_prune};
use crate::store::Store;

const DAY: i64 = 24 * 3600;
/// Ended records, the change feed, drafts sent or deleted: what `z` reaches
/// back to (triage.md, section 5).
pub const KEEP_ASKED: i64 = 30 * DAY;
/// A sent or cancelled entry's bytes, from when it left.
pub const KEEP_SENT_BYTES: i64 = 7 * DAY;
/// The fetch log's rows whose bytes a message holds: the day's budget
/// counts 24 hours.
pub const KEEP_FETCHES: i64 = 2 * DAY;
/// The most rows one step removes or changes.
pub const STEP_ROWS: usize = 500;

/// When a pass prunes, as its caller says.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct PruneAt {
    /// Now, seconds since the epoch, UTC.
    pub now: i64,
    /// The lowest change-feed seq the caller still follows: entries after
    /// it stay, whatever their age.
    pub follows: i64,
}

/// What was pruned: by a step, or added up over a pass.
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq)]
pub struct Pruned {
    /// Journal records, with their targets' rows.
    pub records: u64,
    /// Change-feed entries.
    pub changes: u64,
    /// Drafts sent or deleted: their rows, or for one an outbox entry
    /// names, its versions' and files' rows.
    pub drafts: u64,
    /// Versions of a draft still alive, replaced or trashed.
    pub versions: u64,
    /// Outbox entries whose bytes went.
    pub sends: u64,
    /// Fetch-log rows.
    pub fetches: u64,
    /// Files no row names any more, removed.
    pub blobs: u64,
    /// What those files held on disk, in bytes.
    pub bytes: u64,
}

impl Pruned {
    pub fn add(&mut self, other: &Pruned) {
        self.records += other.records;
        self.changes += other.changes;
        self.drafts += other.drafts;
        self.versions += other.versions;
        self.sends += other.sends;
        self.fetches += other.fetches;
        self.blobs += other.blobs;
        self.bytes += other.bytes;
    }

    /// The rows a step removed or changed.
    pub fn rows(&self) -> u64 {
        self.records + self.changes + self.drafts + self.versions + self.sends + self.fetches
    }
}

/// Where a pass is: the kinds of rows a step found nothing more of are not
/// looked at again in the pass. A pass starts from the default.
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq)]
pub struct PruneCursor(usize);

/// What one step did.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum PruneStep {
    /// The account's first copy runs: nothing pruned until it is done.
    Copying,
    /// One step's work; the next step's cursor while there may be more.
    Did {
        pruned: Pruned,
        next: Option<PruneCursor>,
    },
}

/// What each step looks at, in order: the records first (an ended record
/// frees nothing else), the files last.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum Phase {
    Records,
    Feed,
    Drafts,
    Versions,
    Sends,
    Fetches,
}

impl Phase {
    const ALL: [Phase; 6] = [
        Phase::Records,
        Phase::Feed,
        Phase::Drafts,
        Phase::Versions,
        Phase::Sends,
        Phase::Fetches,
    ];
}

/// A record ended long enough ago, which nothing still needs: its state
/// ended (`done`, `cancelled`, `undone`, or `refused` and left); not the
/// journal's newest; no Plus tard to come and no draft's version names it;
/// no target's message id above every message's; and none of its messages
/// still here was trashed by the user at or before it (the erase reads a
/// message's last gesture: it must stay the one it is).
const RECORD_ENDED: &str = "j.at < ?1
    AND (j.state IN ('done', 'cancelled', 'undone')
         OR (j.state = 'refused' AND json_extract(j.args, '$.dropped') = 1))
    AND j.id < (SELECT max(id) FROM journal)
    AND NOT EXISTS (SELECT 1 FROM later l WHERE l.record = j.id)
    AND NOT EXISTS (SELECT 1 FROM draft_versions v WHERE v.record = j.id)
    AND NOT EXISTS (SELECT 1 FROM journal_targets t
                    WHERE t.record = j.id
                      AND t.message > (SELECT coalesce(max(id), 0) FROM messages))
    AND NOT EXISTS (SELECT 1 FROM journal_targets t
                    JOIN messages m ON m.id = t.message
                    JOIN journal_targets u ON u.message = t.message
                    JOIN journal x ON x.id = u.record
                    WHERE t.record = j.id AND x.id <= j.id AND x.kind IN ('trash', 'spam')
                      AND x.actor = 'user' AND x.state <> 'cancelled')";

/// Whether a row names `?1` as its bytes.
const BLOB_NAMED: &str = "SELECT EXISTS (SELECT 1 FROM messages WHERE blob = ?1)
    OR EXISTS (SELECT 1 FROM fetches WHERE blob = ?1)
    OR EXISTS (SELECT 1 FROM draft_versions WHERE blob = ?1)
    OR EXISTS (SELECT 1 FROM draft_attachments WHERE blob = ?1)
    OR EXISTS (SELECT 1 FROM outbox WHERE blob = ?1)
    OR EXISTS (SELECT 1 FROM outbox WHERE blob_with_bcc = ?1)";

impl Store {
    /// One step of pruning at `at`, from `cursor`: the first kind of row
    /// with something to prune, [`STEP_ROWS`] at most, in one transaction;
    /// then the files no row names any more. Nothing while the first copy
    /// runs.
    pub fn prune_step(
        &mut self,
        at: PruneAt,
        cursor: PruneCursor,
    ) -> Result<PruneStep, StoreError> {
        let phase = self.sync_state()?.phase;
        if matches!(
            phase,
            CopyPhase::Headers | CopyPhase::Recent | CopyPhase::Rest
        ) {
            return Ok(PruneStep::Copying);
        }
        for (n, phase) in Phase::ALL.into_iter().enumerate().skip(cursor.0) {
            let next = Some(PruneCursor(n));
            let tx = self
                .db
                .transaction()
                .map_err(StoreError::sqlite("starting a pruning step"))?;
            let mut freed = BTreeSet::new();
            let mut pruned = match phase {
                Phase::Records => records(&tx, at)?,
                Phase::Feed => feed(&tx, at)?,
                Phase::Drafts => drafts(&tx, at, &mut freed)?,
                Phase::Versions => versions(&tx, at, &mut freed)?,
                Phase::Sends => sends(&tx, at, &mut freed)?,
                Phase::Fetches => fetches(&tx, at)?,
            };
            if pruned.rows() == 0 {
                continue;
            }
            let orphans = unnamed(&tx, freed)?;
            tx.commit()
                .map_err(StoreError::sqlite("committing a pruning step"))?;
            next_prune();
            if let Err(e) = hook(Step::Prune) {
                // Only the tests' faults: the files are left to the sweep.
                tracing::warn!(error = %e, "a pruning step's files left for the sweep");
                return Ok(PruneStep::Did { pruned, next });
            }
            let (blobs, bytes) = self.remove_blobs(&orphans);
            pruned.blobs = blobs;
            pruned.bytes = bytes;
            return Ok(PruneStep::Did { pruned, next });
        }
        Ok(PruneStep::Did {
            pruned: Pruned::default(),
            next: None,
        })
    }

    /// The highest change-feed seq pruned: a cursor below it is too old.
    pub fn feed_floor(&self) -> Result<i64, StoreError> {
        crate::journal::feed_floor(&self.db)
    }

    /// Removes the files of `hashes`, no row naming them since the step's
    /// commit; how many went, and their size. One that will not go is
    /// left to the next start's sweep.
    fn remove_blobs(&self, hashes: &[String]) -> (u64, u64) {
        let blobs = self.dir.join(BLOBS);
        let (mut removed, mut bytes) = (0, 0);
        for hash in hashes {
            let path = path_of(&blobs, hash);
            let size = std::fs::metadata(&path).map(|m| m.len()).unwrap_or(0);
            match std::fs::remove_file(&path) {
                Ok(()) => {
                    removed += 1;
                    bytes += size;
                }
                Err(e) if e.kind() == std::io::ErrorKind::NotFound => {}
                Err(e) => tracing::warn!(
                    error = %e,
                    path = %path.display(),
                    "a pruned file left for the sweep"
                ),
            }
        }
        (removed, bytes)
    }
}

/// Ended records, an undo with the record it undoes: both or neither. Read
/// in id order, never through the state's index (which would weigh every
/// ended record before keeping 500): the step reads about its own rows.
fn records(tx: &Transaction<'_>, at: PruneAt) -> Result<Pruned, StoreError> {
    let err = || StoreError::sqlite("pruning the journal");
    let cut = at.now - KEEP_ASKED;
    let candidates: Vec<i64> = tx
        .prepare(&format!(
            "SELECT j.id FROM journal j NOT INDEXED WHERE {RECORD_ENDED} ORDER BY j.id LIMIT ?2"
        ))
        .and_then(|mut s| {
            s.query_map(params![cut, STEP_ROWS as i64], |r| r.get(0))?
                .collect()
        })
        .map_err(err())?;
    let chosen: HashSet<i64> = candidates.iter().copied().collect();
    let mut going: BTreeSet<i64> = BTreeSet::new();
    for id in candidates {
        let mut partners: Vec<i64> = Vec::new();
        let undoes: Option<i64> = tx
            .query_row(
                "SELECT json_extract(args, '$.undoes') FROM journal WHERE id = ?1",
                params![id],
                |r| r.get(0),
            )
            .map_err(err())?;
        partners.extend(undoes);
        let undone_by: Option<i64> = tx
            .query_row(
                "SELECT id FROM journal WHERE json_extract(args, '$.undoes') = ?1",
                params![id],
                |r| r.get(0),
            )
            .optional()
            .map_err(err())?;
        partners.extend(undone_by);
        let mut together = true;
        for partner in &partners {
            if chosen.contains(partner) || going.contains(partner) {
                continue;
            }
            let ended: bool = tx
                .query_row(
                    &format!(
                        "SELECT EXISTS (SELECT 1 FROM journal j WHERE j.id = ?2 AND {RECORD_ENDED})"
                    ),
                    params![cut, partner],
                    |r| r.get(0),
                )
                .map_err(err())?;
            together &= ended;
        }
        if together {
            going.insert(id);
            going.extend(partners);
        }
    }
    for id in &going {
        tx.execute("DELETE FROM journal_targets WHERE record = ?1", params![id])
            .map_err(err())?;
        tx.execute("DELETE FROM journal WHERE id = ?1", params![id])
            .map_err(err())?;
    }
    Ok(Pruned {
        records: going.len() as u64,
        ..Pruned::default()
    })
}

/// The change feed's oldest entries, 30 days old, never its newest nor one
/// the caller still follows; the floor raised to the highest seq gone. The
/// feed is in the order of time: the first entry younger than that ends
/// the step, so a step reads its own rows only.
fn feed(tx: &Transaction<'_>, at: PruneAt) -> Result<Pruned, StoreError> {
    let err = || StoreError::sqlite("pruning the change feed");
    let cut = at.now - KEEP_ASKED;
    let oldest: Vec<(i64, i64)> = tx
        .prepare(
            "SELECT seq, at FROM changes
             WHERE seq <= ?1 AND seq < (SELECT max(seq) FROM changes)
             ORDER BY seq LIMIT ?2",
        )
        .and_then(|mut s| {
            s.query_map(params![at.follows, STEP_ROWS as i64], |r| {
                Ok((r.get(0)?, r.get(1)?))
            })?
            .collect()
        })
        .map_err(err())?;
    let seqs: Vec<i64> = oldest
        .into_iter()
        .take_while(|(_, written)| *written < cut)
        .map(|(seq, _)| seq)
        .collect();
    let Some(highest) = seqs.last().copied() else {
        return Ok(Pruned::default());
    };
    for seq in &seqs {
        tx.execute("DELETE FROM changes WHERE seq = ?1", params![seq])
            .map_err(err())?;
    }
    tx.execute(
        "UPDATE meta SET feed_floor = max(feed_floor, ?1) WHERE id = 1",
        params![highest],
    )
    .map_err(err())?;
    Ok(Pruned {
        changes: seqs.len() as u64,
        ..Pruned::default()
    })
}

/// Drafts sent or deleted 30 days ago, with their versions' and files'
/// rows. One an outbox entry names keeps its own row (the entry's
/// conversation reads it); one a message names (its copy on the server
/// brought back) stays whole; the newest draft's row stays.
fn drafts(
    tx: &Transaction<'_>,
    at: PruneAt,
    freed: &mut BTreeSet<String>,
) -> Result<Pruned, StoreError> {
    let err = || StoreError::sqlite("pruning the drafts");
    let ids: Vec<(i64, bool)> = tx
        .prepare(
            "SELECT d.id, EXISTS (SELECT 1 FROM outbox o WHERE o.draft = d.id)
                          OR d.id = (SELECT max(id) FROM drafts)
             FROM drafts d
             WHERE d.state IN ('sent', 'discarded') AND d.saved_at < ?1
               AND NOT EXISTS (SELECT 1 FROM messages m WHERE m.draft = 1 AND m.draft_id = d.id)
               AND ((NOT EXISTS (SELECT 1 FROM outbox o WHERE o.draft = d.id)
                     AND d.id < (SELECT max(id) FROM drafts))
                    OR EXISTS (SELECT 1 FROM draft_versions v WHERE v.draft = d.id)
                    OR EXISTS (SELECT 1 FROM draft_attachments a WHERE a.draft = d.id))
             ORDER BY d.id LIMIT ?2",
        )
        .and_then(|mut s| {
            s.query_map(params![at.now - KEEP_ASKED, STEP_ROWS as i64], |r| {
                Ok((r.get(0)?, r.get(1)?))
            })?
            .collect()
        })
        .map_err(err())?;
    for (id, keeps_row) in &ids {
        for table in ["draft_versions", "draft_attachments"] {
            let hashes: Vec<String> = tx
                .prepare(&format!("SELECT blob FROM {table} WHERE draft = ?1"))
                .and_then(|mut s| s.query_map(params![id], |r| r.get(0))?.collect())
                .map_err(err())?;
            freed.extend(hashes);
            tx.execute(
                &format!("DELETE FROM {table} WHERE draft = ?1"),
                params![id],
            )
            .map_err(err())?;
        }
        if !keeps_row {
            tx.execute("DELETE FROM drafts WHERE id = ?1", params![id])
                .map_err(err())?;
        }
    }
    Ok(Pruned {
        drafts: ids.len() as u64,
        ..Pruned::default()
    })
}

/// A draft still alive keeps its newest version and its base; the others,
/// replaced or trashed 30 days ago, go (drafts on a server, Sprint 10).
fn versions(
    tx: &Transaction<'_>,
    at: PruneAt,
    freed: &mut BTreeSet<String>,
) -> Result<Pruned, StoreError> {
    let err = || StoreError::sqlite("pruning a draft's versions");
    let rows: Vec<(i64, i64, String)> = tx
        .prepare(
            "SELECT v.draft, v.number, v.blob FROM draft_versions v JOIN drafts d ON d.id = v.draft
             WHERE v.state IN ('replaced', 'trashed') AND v.saved_at < ?1
               AND d.state NOT IN ('sent', 'discarded')
               AND v.number < (SELECT max(number) FROM draft_versions w WHERE w.draft = v.draft)
               AND NOT (d.base_gm_msgid IS NOT NULL AND d.base_gm_msgid IS v.gm_msgid)
               AND NOT (d.base_uid IS NOT NULL AND d.base_mailbox IS v.mailbox
                        AND d.base_uidvalidity IS v.uidvalidity AND d.base_uid IS v.uid)
             ORDER BY v.draft, v.number LIMIT ?2",
        )
        .and_then(|mut s| {
            s.query_map(params![at.now - KEEP_ASKED, STEP_ROWS as i64], |r| {
                Ok((r.get(0)?, r.get(1)?, r.get(2)?))
            })?
            .collect()
        })
        .map_err(err())?;
    for (draft, number, hash) in &rows {
        tx.execute(
            "DELETE FROM draft_versions WHERE draft = ?1 AND number = ?2",
            params![draft, number],
        )
        .map_err(err())?;
        freed.insert(hash.clone());
    }
    Ok(Pruned {
        versions: rows.len() as u64,
        ..Pruned::default()
    })
}

/// A sent or cancelled entry's bytes, 7 days after it left (its
/// `sent_at`, else when it was held); its row stays.
fn sends(
    tx: &Transaction<'_>,
    at: PruneAt,
    freed: &mut BTreeSet<String>,
) -> Result<Pruned, StoreError> {
    let err = || StoreError::sqlite("pruning the outbox's bytes");
    let rows: Vec<(i64, String, Option<String>)> = tx
        .prepare(
            "SELECT id, blob, blob_with_bcc FROM outbox
             WHERE state IN ('sent', 'cancelled') AND blob IS NOT NULL
               AND coalesce(sent_at, held_at) < ?1
             ORDER BY id LIMIT ?2",
        )
        .and_then(|mut s| {
            s.query_map(params![at.now - KEEP_SENT_BYTES, STEP_ROWS as i64], |r| {
                Ok((r.get(0)?, r.get(1)?, r.get(2)?))
            })?
            .collect()
        })
        .map_err(err())?;
    for (id, blob, with_bcc) in &rows {
        tx.execute(
            "UPDATE outbox SET blob = NULL, blob_with_bcc = NULL WHERE id = ?1",
            params![id],
        )
        .map_err(err())?;
        freed.insert(blob.clone());
        freed.extend(with_bcc.clone());
    }
    Ok(Pruned {
        sends: rows.len() as u64,
        ..Pruned::default()
    })
}

/// The fetch log's rows 48 hours old whose bytes a message holds; one no
/// message names yet stays, adopted at start (foundations, section 3).
/// Its days are local: a row of a day before the one 48 hours ago fell on
/// is at least that old.
fn fetches(tx: &Transaction<'_>, at: PruneAt) -> Result<Pruned, StoreError> {
    let err = || StoreError::sqlite("pruning the fetch log");
    let ids: Vec<i64> = tx
        .prepare(
            "SELECT f.id FROM fetches f NOT INDEXED
             WHERE f.day < date(?1, 'unixepoch', 'localtime')
               AND EXISTS (SELECT 1 FROM messages m WHERE m.blob = f.blob)
             ORDER BY f.id LIMIT ?2",
        )
        .and_then(|mut s| {
            s.query_map(params![at.now - KEEP_FETCHES, STEP_ROWS as i64], |r| {
                r.get(0)
            })?
            .collect()
        })
        .map_err(err())?;
    for id in &ids {
        tx.execute("DELETE FROM fetches WHERE id = ?1", params![id])
            .map_err(err())?;
    }
    Ok(Pruned {
        fetches: ids.len() as u64,
        ..Pruned::default()
    })
}

/// Of `hashes`, those no row names any more, as the step leaves them.
fn unnamed(tx: &Transaction<'_>, hashes: BTreeSet<String>) -> Result<Vec<String>, StoreError> {
    let mut statement = tx
        .prepare_cached(BLOB_NAMED)
        .map_err(StoreError::sqlite("finding the files no row names"))?;
    let mut out = Vec::new();
    for hash in hashes {
        let named: bool = statement
            .query_row(params![hash], |r| r.get(0))
            .map_err(StoreError::sqlite("finding the files no row names"))?;
        if !named {
            out.push(hash);
        }
    }
    Ok(out)
}
