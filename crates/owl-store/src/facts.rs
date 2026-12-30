//! What the store keeps of a message's facts (window-reading.md, section
//! 14; migration 0006): owl-facts' rules give them, the caller works them
//! out, the store commits them with the index entry they describe, under
//! the rules' version. Messages stored before, or under older rules, get
//! theirs from the rescan, newest first; `meta.facts_version` says when
//! every message has.

use owl_facts::{Facts, VERSION, links};
use owl_types::LocalId;
use rusqlite::{ToSql, Transaction, params};

use crate::error::StoreError;
use crate::journal::{ChangeKind, add_change};
use crate::rescan::{Pass, RescanAt, RescanPage, walk};
use crate::store::Store;

/// A message's facts as their columns hold them, in migration 0006's
/// order: `automated`, `direct`, `fold_source`, `fold_title`, `auth`,
/// `deceptive_links`, then migration 0023's `unsubscribe`.
pub(crate) struct Columns {
    automated: bool,
    direct: bool,
    fold_source: Option<String>,
    fold_title: Option<String>,
    auth: Option<String>,
    deceptive_links: String,
    unsubscribe: Option<String>,
    /// `VERSION` when the facts are worked out, 0 when they are not.
    pub(crate) version: u32,
}

impl Columns {
    /// `None`: not worked out, left to the rescan.
    pub(crate) fn of(facts: Option<&Facts>) -> Columns {
        let none = Facts::default();
        let version = if facts.is_some() { VERSION } else { 0 };
        let facts = facts.unwrap_or(&none);
        Columns {
            automated: facts.automated,
            direct: facts.direct,
            fold_source: facts.fold.as_ref().map(|f| f.source.clone()),
            fold_title: facts.fold.as_ref().map(|f| f.title.clone()),
            auth: facts.auth.as_ref().map(owl_facts::Auth::to_column),
            deceptive_links: links::to_column(&facts.deceptive_links),
            unsubscribe: facts.unsubscribe.to_column(),
            version,
        }
    }

    /// The seven facts, as SQL parameters in the columns' order.
    pub(crate) fn values(&self) -> [&dyn ToSql; 7] {
        [
            &self.automated,
            &self.direct,
            &self.fold_source,
            &self.fold_title,
            &self.auth,
            &self.deceptive_links,
            &self.unsubscribe,
        ]
    }
}

impl Store {
    /// Whether a message may lack its facts under the rules' version: the
    /// rescan has work. One row's read.
    pub fn facts_left(&self) -> Result<bool, StoreError> {
        self.db
            .query_row("SELECT facts_version FROM meta WHERE id = 1", [], |r| {
                r.get::<_, u32>(0)
            })
            .map(|done| done != VERSION)
            .map_err(StoreError::sqlite("reading the facts' version"))
    }

    /// The facts' rescan's next step: of the `scan` messages after
    /// `after`, newest first, at most `limit` whose facts are not the
    /// rules' version's.
    pub fn facts_due(
        &self,
        after: Option<RescanAt>,
        scan: u32,
        limit: usize,
    ) -> Result<RescanPage, StoreError> {
        walk(&self.db, Pass::Facts, VERSION, after, scan, limit)
    }

    /// Facts the rescan worked out, a step's in one transaction. When one
    /// differs from what the message had, the change feed says so once,
    /// naming no message: readers reload what they show (agents are not
    /// told, the facts being the window's).
    pub fn set_facts(&mut self, worked_out: &[(LocalId, Facts)]) -> Result<(), StoreError> {
        let err = StoreError::sqlite;
        let tx = self
            .db
            .transaction()
            .map_err(err("starting to keep messages' facts"))?;
        let mut changed = 0;
        for (id, facts) in worked_out {
            changed += write(&tx, *id, &Columns::of(Some(facts)))?;
        }
        if changed > 0 {
            add_change(&tx, ChangeKind::Facts, None, None)?;
        }
        tx.commit().map_err(err("committing messages' facts"))
    }

    /// The rescan reached the oldest message: every message has its facts
    /// under the rules' version (those stored since were given theirs).
    pub fn facts_done(&mut self) -> Result<(), StoreError> {
        self.db
            .execute(
                "UPDATE meta SET facts_version = ?1 WHERE id = 1",
                params![VERSION],
            )
            .map(|_| ())
            .map_err(StoreError::sqlite("recording the facts' version"))
    }
}

/// Writes a message's facts; how many rows changed (1 or 0).
fn write(tx: &Transaction<'_>, id: LocalId, columns: &Columns) -> Result<usize, StoreError> {
    let err = StoreError::sqlite;
    let [
        automated,
        direct,
        source,
        title,
        auth,
        deceptive,
        unsubscribe,
    ] = columns.values();
    let changed = tx
        .execute(
            "UPDATE messages SET automated = ?2, direct = ?3, fold_source = ?4, fold_title = ?5,
                auth = ?6, deceptive_links = ?7, facts_version = ?8, unsubscribe = ?9
             WHERE id = ?1 AND (automated, direct, fold_source, fold_title, auth, deceptive_links,
                                unsubscribe)
                 IS NOT (?2, ?3, ?4, ?5, ?6, ?7, ?9)",
            params![
                id.0,
                automated,
                direct,
                source,
                title,
                auth,
                deceptive,
                columns.version,
                unsubscribe
            ],
        )
        .map_err(err("keeping a message's facts"))?;
    tx.execute(
        "UPDATE messages SET facts_version = ?2 WHERE id = ?1 AND facts_version <> ?2",
        params![id.0, columns.version],
    )
    .map_err(err("keeping a message's facts' version"))?;
    Ok(changed)
}
