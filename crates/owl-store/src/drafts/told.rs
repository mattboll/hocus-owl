//! What the background process tells of the outbox while the window may be
//! closed (daily-use.md, sections 4.1 and 5): a send stuck or refused, or
//! uncertain where nothing can be checked (a plain server that does not
//! file its own copy: opening.md section 3.2), once per state it reaches
//! (`told_at`, cleared by a trigger when the entry moves); and what of the
//! user's waits on an account that needs signing in. Owned values only: the
//! notification is the background process's.

use owl_types::{OutboxId, OutboxState};
use rusqlite::{Connection, params};

use crate::error::StoreError;
use crate::journal::not_done;
use crate::reading::Person;
use crate::store::Store;

/// The entries that need the user, told by a notification: refused, not
/// found where the server files them, or uncertain where the account
/// appends its own copy, so nothing can be looked for.
const STUCK: &str = "(o.state IN ('rejected', 'not_found')
     OR (o.state = 'unknown' AND o.sent_copy IN ('pending', 'appending')))";

/// An entry that needs the user, as its notification says it: never an
/// address, nor the server's words.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct StuckSend {
    pub entry: OutboxId,
    /// `rejected`, `not_found`, or `unknown` (nothing to look for).
    pub state: OutboxState,
    /// Its first recipient (To, else Cc, else Bcc): the name its draft
    /// gives, else the address's domain.
    pub to: String,
    /// How many more it went to.
    pub others: u64,
    pub subject: String,
}

/// What one look at the outbox hands out.
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct StuckSends {
    /// To tell, oldest first: told from now on.
    pub tell: Vec<StuckSend>,
    /// Of the entries asked about, those that moved on from the state they
    /// were told in (or are gone).
    pub done: Vec<OutboxId>,
}

/// What of the user's waits on an account: sends held or queued, gestures
/// not done.
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq)]
pub struct Unsent {
    pub sends: u64,
    pub gestures: u64,
}

impl Unsent {
    pub fn any(self) -> bool {
        self.sends > 0 || self.gestures > 0
    }
}

impl Store {
    /// The entries that reached a state needing the user and were not told
    /// in it, told from `now` (seconds since the epoch, UTC) in the same
    /// transaction; and, of `open` (those told and still shown, with the
    /// state they were told in), the ones that moved on.
    pub fn take_stuck_sends(
        &mut self,
        now: i64,
        open: &[(OutboxId, OutboxState)],
    ) -> Result<StuckSends, StoreError> {
        let err = StoreError::sqlite;
        let tx = self
            .db
            .transaction()
            .map_err(err("starting a look at the outbox"))?;
        let rows: Vec<(i64, String, String, String, String, String)> = tx
            .prepare(&format!(
                "SELECT o.id, o.state, d.to_list, d.cc_list, d.bcc_list, d.subject
                 FROM outbox o JOIN drafts d ON d.id = o.draft
                 WHERE {STUCK} AND o.told_at IS NULL ORDER BY o.id"
            ))
            .and_then(|mut s| {
                s.query_map([], |r| {
                    Ok((
                        r.get(0)?,
                        r.get(1)?,
                        r.get(2)?,
                        r.get(3)?,
                        r.get(4)?,
                        r.get(5)?,
                    ))
                })?
                .collect()
            })
            .map_err(err("reading the sends stuck"))?;
        let mut tell = Vec::with_capacity(rows.len());
        for (id, state, to, cc, bcc, subject) in rows {
            let state = OutboxState::parse(&state).ok_or_else(|| StoreError::Corrupt {
                doing: "reading the sends stuck",
                what: state,
            })?;
            let mut people = Vec::new();
            for list in [&to, &cc, &bcc] {
                people.extend(recipients(list)?);
            }
            tx.execute(
                "UPDATE outbox SET told_at = ?2 WHERE id = ?1",
                params![id, now],
            )
            .map_err(err("keeping when a send was told"))?;
            tell.push(StuckSend {
                entry: OutboxId(id),
                state,
                to: people.first().map(named).unwrap_or_default(),
                others: people.len().saturating_sub(1) as u64,
                subject,
            });
        }
        let mut done = Vec::new();
        for (entry, told) in open {
            if state_now(&tx, *entry)? != Some(*told) {
                done.push(*entry);
            }
        }
        tx.commit()
            .map_err(err("committing a look at the outbox"))?;
        Ok(StuckSends { tell, done })
    }

    /// What of the user's waits on the account to leave.
    pub fn unsent(&self) -> Result<Unsent, StoreError> {
        let sends: i64 = self
            .db
            .query_row(
                "SELECT count(*) FROM outbox WHERE state IN ('held', 'queued')",
                [],
                |r| r.get(0),
            )
            .map_err(StoreError::sqlite("counting the sends waiting"))?;
        Ok(Unsent {
            sends: sends.max(0) as u64,
            gestures: not_done(&self.db)?,
        })
    }
}

fn recipients(list: &str) -> Result<Vec<Person>, StoreError> {
    serde_json::from_str(list).map_err(|e| StoreError::Corrupt {
        doing: "reading a send's recipients",
        what: e.to_string(),
    })
}

/// A recipient as a notification names them: never the address.
fn named(person: &Person) -> String {
    match &person.name {
        Some(name) if !name.trim().is_empty() => name.trim().to_owned(),
        _ => person
            .address
            .rsplit_once('@')
            .map_or(String::new(), |(_, domain)| domain.to_owned()),
    }
}

fn state_now(db: &Connection, entry: OutboxId) -> Result<Option<OutboxState>, StoreError> {
    let state: Option<String> = db
        .query_row(
            "SELECT state FROM outbox WHERE id = ?1",
            params![entry.0],
            |r| r.get(0),
        )
        .map(Some)
        .or_else(|e| match e {
            rusqlite::Error::QueryReturnedNoRows => Ok(None),
            e => Err(e),
        })
        .map_err(StoreError::sqlite("reading a send's state"))?;
    Ok(state.as_deref().and_then(OutboxState::parse))
}
