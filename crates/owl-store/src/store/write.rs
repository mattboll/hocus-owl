//! Writing a message: its blob in spike 10's order (spike 8's fetch log
//! when asked), then its rows and its index entry in one transaction.

use owl_types::{GmMsgId, LocalId, Uid};
use rusqlite::{OptionalExtension, Transaction, params};

use super::{AddressRole, Content, Fetch, NewMessage, Pause, Put, Store, StoreState, free_space};
use crate::blob;
use crate::error::{PutError, StoreError};
use crate::facts::Columns;
use crate::faults::{self, Step, hook};
use crate::fold::fold;
use crate::{BLOBS, TMP};

impl Store {
    /// Stores a message: its blob in spike 10's order (a whole one), the
    /// fetch log's row when asked, then its rows and its index entry in one
    /// transaction. The first refusal of the disk pauses the store.
    pub fn put(&mut self, message: &NewMessage<'_>) -> Result<Put, PutError> {
        faults::next_put();
        if let StoreState::Paused(pause) = self.state {
            return Err(PutError::Paused(pause));
        }
        if let Some(id) = self.known(message)? {
            if let Err(e) = self.add_known_locations(id, &message.locations) {
                return Err(self.failed(e));
            }
            return Ok(Put::Known(id));
        }
        let hash = match message.content {
            Content::Full(raw) => Some(self.write_blob(raw, message.fetch.as_ref())?),
            Content::Headers { .. } => None,
        };
        match self.insert(message, hash.as_deref()) {
            Ok(id) => Ok(Put::Stored(id)),
            Err(e) => Err(self.failed(e)),
        }
    }

    /// The blob, durable, then the fetch log's row if it is not there yet
    /// (an adopted blob has it): the blob's hash.
    pub(crate) fn write_blob(
        &mut self,
        raw: &[u8],
        fetch: Option<&Fetch>,
    ) -> Result<String, PutError> {
        let hash = blob::hash_of(raw).to_string();
        let blobs = self.dir.join(BLOBS);
        let path = blob::path_of(&blobs, &hash);
        if !path.exists() {
            match free_space(&self.dir) {
                Ok(free) if free >= self.reserve.saturating_add(raw.len() as u64) => {}
                Ok(_) => {
                    self.pause(Pause::DiskFull);
                    return Err(PutError::Paused(Pause::DiskFull));
                }
                Err(e) => {
                    return Err(self.failed(StoreError::io(
                        "reading the free space",
                        &self.dir,
                        e,
                    )));
                }
            }
            if let Err(e) = blob::write(&blobs, &self.dir.join(TMP), &hash, raw) {
                return Err(self.failed(StoreError::io("writing a blob", path, e)));
            }
        }
        if let Some(fetch) = fetch {
            let logged = self
                .db
                .query_row(
                    "SELECT EXISTS (SELECT 1 FROM fetches
                     WHERE blob = ?1 AND mailbox = ?2 AND uidvalidity = ?3 AND uid = ?4)",
                    params![hash, fetch.mailbox, fetch.uidvalidity, fetch.uid],
                    |r| r.get::<_, bool>(0),
                )
                .map_err(StoreError::sqlite("reading the fetch log"))
                .and_then(|known| {
                    if known {
                        return Ok(());
                    }
                    self.db
                        .execute(
                            "INSERT INTO fetches (mailbox, uidvalidity, uid, size, blob, day)
                             VALUES (?1, ?2, ?3, ?4, ?5, ?6)",
                            params![
                                fetch.mailbox,
                                fetch.uidvalidity,
                                fetch.uid,
                                raw.len() as i64,
                                hash,
                                fetch.day
                            ],
                        )
                        .map_err(StoreError::sqlite("logging a fetch"))?;
                    hook(Step::FetchLogged)
                        .map_err(|e| StoreError::io("logging a fetch", &self.dir, e))
                });
            if let Err(e) = logged {
                return Err(self.failed(e));
            }
        }
        Ok(hash)
    }

    fn insert(
        &mut self,
        message: &NewMessage<'_>,
        hash: Option<&str>,
    ) -> Result<LocalId, StoreError> {
        let dir = self.dir.clone();
        let tx = self
            .db
            .transaction()
            .map_err(StoreError::sqlite("starting a message's transaction"))?;
        let id = insert_rows(&tx, message, hash, Arrival::Copied)?;
        hook(Step::InTransaction).map_err(|e| StoreError::io("storing a message", &dir, e))?;
        tx.commit()
            .map_err(StoreError::sqlite("committing a message"))?;
        hook(Step::Committed).map_err(|e| StoreError::io("storing a message", &dir, e))?;
        Ok(id)
    }

    /// The message already stored under the same identity.
    pub(crate) fn known(&self, message: &NewMessage<'_>) -> Result<Option<LocalId>, StoreError> {
        if let Some(gm) = message.gm_msgid {
            return self
                .db
                .query_row(
                    "SELECT id FROM messages WHERE gm_msgid = ?1",
                    params![gm_id(gm)],
                    |r| r.get(0),
                )
                .optional()
                .map(|id| id.map(LocalId))
                .map_err(StoreError::sqlite("looking for a known message"));
        }
        for at in &message.locations {
            let id: Option<i64> = self
                .db
                .query_row(
                    "SELECT l.message FROM locations l JOIN mailboxes b ON b.id = l.mailbox
                     WHERE b.name = ?1 AND b.uidvalidity = ?2 AND l.uid = ?3",
                    params![at.mailbox, at.validity.0.get(), at.uid.get()],
                    |r| r.get(0),
                )
                .optional()
                .map_err(StoreError::sqlite("looking for a known message"))?;
            if let Some(id) = id {
                return Ok(Some(LocalId(id)));
            }
        }
        Ok(None)
    }

    /// A known message's places it was not known at: on Gmail, the same
    /// message in another mailbox (SYNC-10).
    fn add_known_locations(&mut self, id: LocalId, locations: &[Uid]) -> Result<(), StoreError> {
        if locations.is_empty() {
            return Ok(());
        }
        let tx = self
            .db
            .transaction()
            .map_err(StoreError::sqlite("starting a message's transaction"))?;
        add_locations(&tx, id.0, locations)?;
        tx.commit()
            .map_err(StoreError::sqlite("committing a message's places"))
    }
}

/// How a message came to the store, for its notification (daily-use.md,
/// section 1.1, rule 2) and the tray's dot (section 7.1): only mail keeping
/// up stores is new to the user.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Arrival {
    /// The copy's, a test's seed: done with at once, never notifies.
    Copied,
    /// New mail, stored by keeping up: it may notify.
    New,
}

pub(crate) fn insert_rows(
    tx: &Transaction<'_>,
    m: &NewMessage<'_>,
    hash: Option<&str>,
    arrival: Arrival,
) -> Result<LocalId, StoreError> {
    let err = StoreError::sqlite;
    let thread = match m.gm_thrid {
        Some(thrid) => Some(gm_thread(tx, thrid)?),
        None => None,
    };
    let facts = Columns::of(m.facts.as_ref());
    let [
        automated,
        direct,
        source,
        title,
        auth,
        deceptive,
        unsubscribe,
    ] = facts.values();
    // The id after every message's and every journal target's: an erased
    // message's id, which its records still name, is never given again
    // (SQLite would reuse the highest rowid once it is deleted).
    tx.execute(
        "INSERT INTO messages (id, gm_msgid, gm_thrid, blob, size, internal_date, date,
                               date_source, message_id, subject, sender, flags, content, thread,
                               in_reply_to, damage, charset_guess, hidden_chars, parsed, snippet,
                               apart, apart_version, automated, direct, fold_source, fold_title,
                               auth, deceptive_links, facts_version, notified_at, arrived_at,
                               unsubscribe)
         VALUES (max(coalesce((SELECT max(id) FROM messages), 0),
                     coalesce((SELECT max(message) FROM journal_targets), 0)) + 1,
                 ?1, ?2, ?3, ?4, ?5, ?6, ?7, ?8, ?9, ?10, ?11, ?12, ?13, ?14, ?15, ?16, ?17, ?18,
                 ?19, ?20, ?21, ?22, ?23, ?24, ?25, ?26, ?27, ?28, ?29, ?30, ?31)",
        params![
            m.gm_msgid.map(gm_id),
            m.gm_thrid.map(|t| t as i64),
            hash,
            m.content.size() as i64,
            m.internal_date,
            m.date,
            m.date_source.as_str(),
            m.message_id,
            m.subject,
            m.sender,
            m.flags.join(" "),
            m.content.as_str(),
            thread,
            m.in_reply_to,
            m.damage.join(" "),
            m.charset_guess,
            m.hidden_chars as i64,
            m.parsed.as_str(),
            snippet(m),
            m.apart.reasons,
            m.apart.version,
            automated,
            direct,
            source,
            title,
            auth,
            deceptive,
            facts.version,
            match arrival {
                Arrival::Copied => Some(crate::store::now()),
                Arrival::New => None,
            },
            match arrival {
                Arrival::Copied => None,
                // New to the user until he looks (daily-use.md, section 7).
                Arrival::New => Some(crate::store::now_ms()),
            },
            unsubscribe,
        ],
    )
    .map_err(err("storing a message"))?;
    let id = tx.last_insert_rowid();
    add_locations(tx, id, &m.locations)?;
    for label in &m.labels {
        tx.execute(
            "INSERT OR IGNORE INTO labels (message, label) VALUES (?1, ?2)",
            params![id, label],
        )
        .map_err(err("storing a label"))?;
    }
    add_parsed(tx, id, m)?;
    index(tx, id, m)?;
    tx.execute(
        "INSERT INTO changes (what, message) VALUES ('message', ?1)",
        params![id],
    )
    .map_err(err("recording a change"))?;
    Ok(LocalId(id))
}

/// The conversation of a Gmail thread id, made if new.
fn gm_thread(tx: &Transaction<'_>, thrid: u64) -> Result<i64, StoreError> {
    tx.query_row(
        "INSERT INTO threads (gm_thrid) VALUES (?1)
         ON CONFLICT (gm_thrid) DO UPDATE SET gm_thrid = excluded.gm_thrid RETURNING id",
        params![thrid as i64],
        |r| r.get(0),
    )
    .map_err(StoreError::sqlite("storing a conversation"))
}

/// Places on the server; one already known stays as it is.
pub(crate) fn add_locations(
    tx: &Transaction<'_>,
    id: i64,
    locations: &[Uid],
) -> Result<(), StoreError> {
    let err = StoreError::sqlite;
    for at in locations {
        tx.execute(
            "INSERT INTO mailboxes (name, uidvalidity) VALUES (?1, ?2) ON CONFLICT (name) DO NOTHING",
            params![at.mailbox, at.validity.0.get()],
        )
        .map_err(err("storing a mailbox"))?;
        tx.execute(
            "INSERT OR IGNORE INTO locations (message, mailbox, uid)
             SELECT ?1, id, ?3 FROM mailboxes WHERE name = ?2",
            params![id, at.mailbox, at.uid.get()],
        )
        .map_err(err("storing a message's place"))?;
    }
    Ok(())
}

/// What parsing found: addresses, references, attachments.
pub(crate) fn add_parsed(
    tx: &Transaction<'_>,
    id: i64,
    m: &NewMessage<'_>,
) -> Result<(), StoreError> {
    let err = StoreError::sqlite;
    for a in &m.addresses {
        tx.execute(
            "INSERT INTO addresses (message, role, name, address, normalised)
             VALUES (?1, ?2, ?3, ?4, ?5)",
            params![
                id,
                a.role.as_str(),
                a.name,
                a.address,
                a.address.trim().to_lowercase()
            ],
        )
        .map_err(err("storing an address"))?;
    }
    for (position, referenced) in m.references.iter().enumerate() {
        tx.execute(
            "INSERT INTO refs (message, position, referenced) VALUES (?1, ?2, ?3)",
            params![id, position as i64, referenced],
        )
        .map_err(err("storing a reference"))?;
    }
    for a in &m.attachments {
        tx.execute(
            "INSERT INTO attachments (message, part, name, type, size) VALUES (?1, ?2, ?3, ?4, ?5)",
            params![id, a.part, a.name, a.mime_type, a.size as i64],
        )
        .map_err(err("storing an attachment"))?;
    }
    Ok(())
}

/// The longest snippet, in characters (search-mcp.md, section 3).
pub const SNIPPET_CHARS: usize = 160;

/// What a list of results shows of a message's text: the first
/// [`SNIPPET_CHARS`] characters of its visible text, each run of white
/// space as one space. None while only its headers are here.
pub fn snippet(m: &NewMessage<'_>) -> Option<String> {
    match m.content {
        Content::Headers { .. } => None,
        Content::Full(_) => Some(
            m.visible_text
                .split_whitespace()
                .flat_map(|word| [" ", word])
                .skip(1)
                .flat_map(str::chars)
                .take(SNIPPET_CHARS)
                .collect(),
        ),
    }
}

/// The message's index entry; the caller has removed any earlier one.
pub(crate) fn index(tx: &Transaction<'_>, id: i64, m: &NewMessage<'_>) -> Result<(), StoreError> {
    let people = |roles: &[AddressRole]| {
        m.addresses
            .iter()
            .filter(|a| roles.contains(&a.role))
            .flat_map(|a| [a.name.as_deref().unwrap_or(""), a.address.as_str()])
            .collect::<Vec<_>>()
            .join(" ")
    };
    let sender = format!(
        "{} {}",
        m.sender,
        people(&[AddressRole::From, AddressRole::Sender])
    );
    let recipients = people(&[AddressRole::To, AddressRole::Cc, AddressRole::Bcc]);
    let names = m
        .attachments
        .iter()
        .filter_map(|a| a.name.as_deref())
        .collect::<Vec<_>>()
        .join(" ");
    let body = match &m.visible_folded {
        Some(folded) => crate::index_form(folded),
        None => fold(&m.visible_text),
    };
    tx.execute(
        "INSERT INTO fts_messages (rowid, subject, sender, recipients, body, attachments)
         VALUES (?1, ?2, ?3, ?4, ?5, ?6)",
        params![
            id,
            fold(&m.subject),
            fold(&sender),
            fold(&recipients),
            body,
            fold(&names)
        ],
    )
    .map_err(StoreError::sqlite("indexing a message"))?;
    Ok(())
}

/// Gmail's ids are 64-bit unsigned; SQLite's integers signed: the bits are
/// kept as they are.
fn gm_id(id: GmMsgId) -> i64 {
    id.0 as i64
}
