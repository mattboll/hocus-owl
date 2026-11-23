//! A record the server refused (triage.md, section 4): its row shows the
//! intent with "pas fait sur <Gmail>" until the user chooses. "Réessayer"
//! puts it back to waiting, its refused targets sent again; "Laisser"
//! leaves it refused, and readers show the server's state again.

use std::collections::BTreeSet;

use owl_types::Actor;
use rusqlite::{Transaction, params};

use super::rights::{CurrentRights, GestureError, Refusal};
use super::{
    Args, ChangeKind, RecordId, RecordState, add_change, bad_row, read_record, refuse_apart,
    targets,
};
use crate::error::StoreError;
use crate::store::Store;

impl Store {
    /// "Réessayer": a refused record, not left, waits again; its refused
    /// targets are sent again, those done stay done. An agent's record is
    /// held to the account's settings as they are now, as its gesture was:
    /// the kill switch, or a right taken back, wins.
    pub fn retry<R: CurrentRights>(
        &mut self,
        id: RecordId,
        rights: &R,
    ) -> Result<(), GestureError> {
        let tx = self
            .db
            .transaction()
            .map_err(StoreError::sqlite("starting a retry"))?;
        let record = refused(&tx, id, rights)?;
        if let Actor::Agent(_) = record.who.actor {
            rights.with(|rights| {
                rights.allow(record.kind)?;
                let members = targets::snapshot(&tx, &record.messages)?;
                let conversations: BTreeSet<i64> = members.iter().map(|m| m.conversation).collect();
                refuse_apart(&tx, rights, &conversations)
            })?;
        }
        let messages: Vec<i64> = {
            let mut statement = tx
                .prepare_cached(
                    "SELECT message FROM journal_targets
                     WHERE record = ?1 AND state = 'refused' ORDER BY message",
                )
                .map_err(StoreError::sqlite("reading a record's refused targets"))?;
            statement
                .query_map(params![id.0], |r| r.get(0))
                .and_then(|rows| rows.collect())
                .map_err(StoreError::sqlite("reading a record's refused targets"))?
        };
        tx.execute(
            "UPDATE journal_targets SET state = 'waiting', words = NULL
             WHERE record = ?1 AND state = 'refused'",
            params![id.0],
        )
        .map_err(StoreError::sqlite("putting a record's targets back"))?;
        tx.execute(
            "UPDATE journal SET state = 'waiting', words = NULL WHERE id = ?1",
            params![id.0],
        )
        .map_err(StoreError::sqlite("putting a record back to waiting"))?;
        for message in messages {
            add_change(
                &tx,
                ChangeKind::Settled,
                Some(owl_types::LocalId(message)),
                Some(id),
            )?;
        }
        tx.commit()
            .map_err(StoreError::sqlite("committing a retry"))?;
        tracing::info!(record = id.0, "refused record sent again");
        Ok(())
    }

    /// "Laisser": a refused record left as it is. It stays refused, and
    /// its messages show the server's state again. Left twice is left.
    pub fn drop_refused<R: CurrentRights>(
        &mut self,
        id: RecordId,
        rights: &R,
    ) -> Result<(), GestureError> {
        let tx = self
            .db
            .transaction()
            .map_err(StoreError::sqlite("starting to leave a record"))?;
        let record = match refused(&tx, id, rights) {
            Err(GestureError::Refused(Refusal::NotRefused { dropped: true, .. })) => return Ok(()),
            other => other?,
        };
        let raw: String = tx
            .query_row(
                "SELECT args FROM journal WHERE id = ?1",
                params![id.0],
                |r| r.get(0),
            )
            .map_err(StoreError::sqlite("reading a record"))?;
        let mut args: Args =
            serde_json::from_str(&raw).map_err(|e| bad_row("reading a record")(e.to_string()))?;
        args.dropped = true;
        let args = serde_json::to_string(&args).map_err(|e| StoreError::Sqlite {
            doing: "writing a record's JSON",
            error: rusqlite::Error::ToSqlConversionFailure(Box::new(e)),
        })?;
        tx.execute(
            "UPDATE journal SET args = ?2 WHERE id = ?1",
            params![id.0, args],
        )
        .map_err(StoreError::sqlite("leaving a refused record"))?;
        for target in record
            .targets
            .iter()
            .filter(|t| t.state == targets::TargetState::Refused)
        {
            add_change(&tx, ChangeKind::Settled, Some(target.message), Some(id))?;
        }
        tx.commit()
            .map_err(StoreError::sqlite("committing a record left"))?;
        tracing::info!(record = id.0, "refused record left");
        Ok(())
    }
}

/// The record `id`, refused and not left; else why not, in words naming
/// the account.
fn refused<R: CurrentRights>(
    tx: &Transaction<'_>,
    id: RecordId,
    rights: &R,
) -> Result<super::Record, GestureError> {
    let account = || rights.with(|r| r.account.to_owned());
    let exists: bool = tx
        .query_row(
            "SELECT EXISTS (SELECT 1 FROM journal WHERE id = ?1)",
            params![id.0],
            |r| r.get(0),
        )
        .map_err(StoreError::sqlite("finding a record"))?;
    if !exists {
        return Err(Refusal::NoSuchRecord {
            record: id.0,
            account: account(),
        }
        .into());
    }
    let record = read_record(tx, id)?;
    if record.state != RecordState::Refused || record.dropped {
        return Err(Refusal::NotRefused {
            record: id.0,
            dropped: record.dropped,
        }
        .into());
    }
    Ok(record)
}
