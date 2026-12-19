//! Drafts on the server (writing.md section 4, #110): what the sender
//! needs to upload a version and to read the base first, and what it
//! writes back: a version on the server, the previous moved to the Trash,
//! a successor taken from elsewhere, a conflict raised, a draft gone
//! elsewhere. And the user's answers to the last two.
//!
//! A version is built by the daemon (`owl-compose`) and kept with its
//! upload record in one transaction: its Message-ID is the record's upload
//! marker (SYNC-14). An undone discard's upload has no version of its own:
//! it takes the newest one again, the same bytes as a new draft.

use owl_types::{
    DraftId, DraftState, GestureKind, GmMsgId, Origin, UidValidity, VersionState, Written,
};
use rusqlite::{Connection, OptionalExtension, Transaction, params};

use super::read::ELSEWHERE;
use super::{
    Base, DraftError, DraftFields, DraftRecorded, OnServer, VersionRow, insert_version, json, live,
    row, set_draft_state, supersede,
};
use crate::error::StoreError;
use crate::faults::{Step, hook, next_step};
use crate::journal::{
    ChangeKind, RecordId, RecordState, Undoable, Who, add_draft_change, insert_draft_record,
    last_seq, set_state,
};
use crate::reading::Person;
use crate::store::Store;

/// A version past this size goes only on close and at most every
/// [`BIG_EVERY`] seconds while the composer is open (SYNC-50).
pub const BIG: u64 = 1_000_000;
/// Seconds between two uploads of a big draft while it is open.
pub const BIG_EVERY: i64 = 600;
/// Seconds after the last change before an open draft goes (SYNC-12).
pub const IDLE: i64 = 30;
/// Bytes uploaded in 24 hours past which drafts wait here (SYNC-50).
pub const DAY_BYTES: u64 = 300 * 1024 * 1024;
/// The words of a send stopped at the check: its draft changed elsewhere.
pub const STOPPED: &str = "Changed elsewhere since: not sent.";

/// A version of ours to append, and what the sender reads first.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Upload {
    pub draft: DraftId,
    pub number: u32,
    /// Without angle brackets: the record's upload marker.
    pub message_id: String,
    pub bytes: Vec<u8>,
    /// The server version this one replaces, and what tells what the
    /// sender finds in its place or beside it.
    pub lineage: Lineage,
    /// Recorded while the draft was in step with its base: the record only
    /// reads Drafts, a draft written elsewhere come beside ours (#235). It
    /// appends nothing, whatever it finds: ours is there, unchanged (#283).
    pub in_step: bool,
}

/// What the base's reading needs of a draft: before an upload, and with
/// no version to upload, the check while it is open or idle and the one
/// before a send.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Lineage {
    /// The server version the draft was last in step with.
    pub base: Option<Base>,
    /// The base's Gmail conversation, else the draft's.
    pub thread: Option<u64>,
    pub changed_since_base: bool,
    /// A reply's `In-Reply-To`, fixed at creation.
    pub in_reply_to: Option<String>,
    /// Every version's Message-ID, ours or taken: a new message's
    /// conversation is what names one of them.
    pub known: Vec<String>,
    /// Nothing written in it since its opening ([`super::NOTHING_WRITTEN`],
    /// the rule of a draft that is never kept, #274): a reply's quote, a
    /// forward's own files are not written. Beside a draft written
    /// elsewhere in its conversation, such a draft yields; a written one
    /// raises the conflict (section 4's table, #235, #283).
    pub nothing_written: bool,
}

/// A version of a draft, as the sender looks for it in Drafts: where the
/// store knows it there, and what proves a message a copy of it where the
/// store does not (an `APPEND` whose answer was lost, #236).
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct ServerVersion {
    pub number: u32,
    pub message_id: String,
    /// Its bytes' count: with its Message-ID, what the copy links a version
    /// by (section 4, "Drafts and the copy").
    pub size: u64,
    /// Built here, its Message-ID is ours alone. One taken from elsewhere
    /// is known by its place only.
    pub written: Written,
    /// Where the server holds it, once it said.
    pub server: Option<Base>,
    pub state: VersionState,
}

/// A version written elsewhere, as read from the server.
#[derive(Debug, Clone, Copy)]
pub struct Elsewhere<'a> {
    pub message_id: &'a str,
    pub bytes: &'a [u8],
    pub server: &'a Base,
    pub thread: Option<u64>,
    pub fields: &'a DraftFields,
}

/// The user's answer to the conflict sheet (section 4).
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Keep {
    /// "Garder celle-ci": ours goes, the other to the Trash.
    Mine,
    /// "Garder l'autre version": it becomes the draft; ours stays among
    /// the versions.
    Theirs,
    /// "Garder les deux": ours goes as a second draft, the other kept.
    Both,
}

/// The user's answer to "supprimé ou envoyé ailleurs".
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Gone {
    /// "Le garder en brouillon": a new upload.
    Keep,
    /// "Le laisser": the draft ends here; its versions stay in the store.
    Leave,
}

/// Why a draft waits here (the foot's line).
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum KeptHere {
    /// The server is full, or the message over its `APPENDLIMIT`.
    Quota,
    /// 300 MB uploaded in 24 hours.
    Day,
}

impl KeptHere {
    fn as_str(self) -> &'static str {
        match self {
            KeptHere::Quota => "quota",
            KeptHere::Day => "day",
        }
    }
}

#[derive(serde::Serialize, serde::Deserialize)]
struct FieldsJson {
    to: Vec<Person>,
    cc: Vec<Person>,
    bcc: Vec<Person>,
    subject: String,
    text: String,
    #[serde(default)]
    signed: bool,
    #[serde(default)]
    formats: Option<String>,
}

fn fields_json(fields: &DraftFields) -> Result<String, StoreError> {
    json(&FieldsJson {
        to: fields.to.clone(),
        cc: fields.cc.clone(),
        bcc: fields.bcc.clone(),
        subject: fields.subject.clone(),
        text: fields.text.clone(),
        signed: fields.signed,
        formats: fields.formats.clone(),
    })
}

fn fields_of(text: &str) -> Option<DraftFields> {
    let f: FieldsJson = serde_json::from_str(text).ok()?;
    Some(DraftFields {
        to: f.to,
        cc: f.cc,
        bcc: f.bcc,
        subject: f.subject,
        text: f.text,
        signed: f.signed,
        formats: f.formats,
    })
}

fn server_of(
    gm: Option<i64>,
    mailbox: Option<String>,
    validity: Option<i64>,
    uid: Option<i64>,
) -> Option<Base> {
    if let Some(gm) = gm {
        return Some(Base::Gmail(GmMsgId(gm as u64)));
    }
    let validity = std::num::NonZeroU32::new(u32::try_from(validity?).ok()?)?;
    let uid = std::num::NonZeroU32::new(u32::try_from(uid?).ok()?)?;
    Some(Base::Place(owl_types::Uid {
        mailbox: mailbox?,
        validity: UidValidity(validity),
        uid,
    }))
}

/// A [`ServerVersion`]'s columns, as [`server_version`] reads them.
const VERSION: &str =
    "number, message_id, size, written, gm_msgid, mailbox, uidvalidity, uid, state";
/// How many they are: the index of what a query selects after them.
const VERSION_COLUMNS: usize = 9;

/// A row of [`VERSION`]; `None` when its state, or where it was written,
/// is not one we know.
fn server_version(r: &rusqlite::Row<'_>) -> rusqlite::Result<Option<ServerVersion>> {
    let size: i64 = r.get(2)?;
    let written: String = r.get(3)?;
    let state: String = r.get(8)?;
    let (Some(written), Some(state)) = (Written::parse(&written), VersionState::parse(&state))
    else {
        return Ok(None);
    };
    Ok(Some(ServerVersion {
        number: r.get(0)?,
        message_id: r.get(1)?,
        size: u64::try_from(size).unwrap_or_default(),
        written,
        server: server_of(r.get(4)?, r.get(5)?, r.get(6)?, r.get(7)?),
        state,
    }))
}

fn draft_of_record(db: &Connection, record: RecordId) -> Result<Option<DraftId>, StoreError> {
    db.query_row(
        "SELECT json_extract(args, '$.draft') FROM journal WHERE id = ?1",
        params![record.0],
        |r| r.get::<_, Option<i64>>(0),
    )
    .optional()
    .map(|d| d.flatten().map(DraftId))
    .map_err(StoreError::sqlite("reading a record's draft"))
}

/// The newest version taken from elsewhere: the other side of a conflict.
fn other_version(db: &Connection, draft: DraftId) -> Result<Option<(u32, String)>, StoreError> {
    db.query_row(
        "SELECT number, fields FROM draft_versions
         WHERE draft = ?1 AND written = 'elsewhere' ORDER BY number DESC LIMIT 1",
        params![draft.0],
        |r| {
            Ok((
                r.get(0)?,
                r.get::<_, Option<String>>(1)?.unwrap_or_default(),
            ))
        },
    )
    .optional()
    .map_err(StoreError::sqlite("reading a draft's other version"))
}

/// The Gmail conversation of the draft `d`'s base, else the one it
/// answers ([`Lineage::thread`]).
const THREAD: &str = "coalesce(
    (SELECT v.gm_thrid FROM draft_versions v
     WHERE v.draft = d.id AND v.gm_msgid = d.base_gm_msgid AND v.gm_thrid IS NOT NULL LIMIT 1),
    d.conversation_gm_thrid)";

/// In `db`: a draft's base, and what tells a successor from ours.
fn lineage(db: &Connection, draft: DraftId) -> Result<Lineage, StoreError> {
    let err = StoreError::sqlite;
    let (base, changed, in_reply_to, thread, nothing_written): (
        Option<Base>,
        bool,
        Option<String>,
        Option<i64>,
        bool,
    ) = db
        .query_row(
            &format!(
                "SELECT base_gm_msgid, base_mailbox, base_uidvalidity, base_uid,
                        changed_since_base, in_reply_to, {THREAD},
                        d.id IN (SELECT id FROM drafts WHERE {nothing_written})
                 FROM drafts d WHERE d.id = ?1",
                nothing_written = super::NOTHING_WRITTEN
            ),
            params![draft.0],
            |r| {
                Ok((
                    server_of(r.get(0)?, r.get(1)?, r.get(2)?, r.get(3)?),
                    r.get(4)?,
                    r.get(5)?,
                    r.get(6)?,
                    r.get(7)?,
                ))
            },
        )
        .map_err(err("reading a draft's base"))?;
    let known: Vec<String> = db
        .prepare("SELECT DISTINCT message_id FROM draft_versions WHERE draft = ?1")
        .and_then(|mut s| s.query_map(params![draft.0], |r| r.get(0))?.collect())
        .map_err(err("reading a draft's versions"))?;
    Ok(Lineage {
        base,
        thread: thread.map(|t| t as u64),
        changed_since_base: changed,
        in_reply_to,
        known,
        nothing_written,
    })
}

/// The newest draft written elsewhere the copy holds (`messages.id`) that
/// the sender would find beside the draft `d`, on the server, when it
/// reads Drafts: in [`Lineage::thread`] on Gmail, elsewhere answering the
/// same message; and by its Message-ID no version of a draft of ours,
/// whatever the copy made of it. NULL without one.
fn newest_beside() -> String {
    format!(
        "(SELECT max(m.id) FROM messages m
          WHERE {ELSEWHERE}
            AND NOT EXISTS (SELECT 1 FROM draft_versions v
                            WHERE v.message_id = trim(m.message_id, '<> '))
            AND CASE WHEN d.base_gm_msgid IS NOT NULL THEN m.gm_thrid = {THREAD}
                     ELSE trim(m.in_reply_to, '<> ') = d.in_reply_to END)"
    )
}

/// The draft's base: where its version `number` is on the server, or none
/// (its next upload is a new draft), and whether it changed since.
pub(super) fn base_to(
    tx: &Transaction<'_>,
    draft: DraftId,
    number: Option<u32>,
    changed: bool,
) -> Result<(), StoreError> {
    let sql = match number {
        Some(_) => {
            "UPDATE drafts SET (base_gm_msgid, base_mailbox, base_uidvalidity, base_uid) =
                 (SELECT gm_msgid, mailbox, uidvalidity, uid FROM draft_versions
                  WHERE draft = ?1 AND number = ?2),
                 changed_since_base = ?3
             WHERE id = ?1"
        }
        None => {
            "UPDATE drafts SET base_gm_msgid = NULL, base_mailbox = NULL,
                 base_uidvalidity = NULL, base_uid = NULL, changed_since_base = ?3
             WHERE id = ?1 AND ?2 IS NULL"
        }
    };
    tx.execute(sql, params![draft.0, number, changed])
        .map(|_| ())
        .map_err(StoreError::sqlite("setting a draft's base"))
}

fn insert_elsewhere(
    tx: &Transaction<'_>,
    draft: DraftId,
    version: &Elsewhere<'_>,
    hash: &str,
    record: Option<RecordId>,
) -> Result<u32, StoreError> {
    insert_version(
        tx,
        draft,
        &VersionRow {
            message_id: version.message_id,
            blob: hash,
            size: version.bytes.len() as i64,
            words: version.fields.text.split_whitespace().count() as i64,
            written: Written::Elsewhere,
            record,
            server: Some(OnServer {
                at: version.server,
                thread: version.thread,
                fields: fields_json(version.fields)?,
            }),
        },
        "keeping a version written elsewhere",
    )
}

/// In `tx`: `record`, the upload that read the base, ends with what it
/// found there (a successor taken, a conflict, the draft gone), in the same
/// write. Ended in a write of its own, a stop between the two left it to be
/// sent again over what it had just kept: its version appended in the
/// place of the one taken, or of the one the user then chose, and that one
/// moved to the Trash (#272). Nothing for the reading of an open draft,
/// which has no record.
fn ends_with(
    tx: &Transaction<'_>,
    draft: DraftId,
    record: Option<RecordId>,
) -> Result<(), StoreError> {
    let Some(record) = record else {
        return Ok(());
    };
    set_state(tx, record, RecordState::Done)?;
    add_draft_change(tx, ChangeKind::Settled, draft, Some(record))
}

impl Store {
    /// Whether the account's drafts go on the server, as its gesture
    /// session found it.
    pub fn set_server_drafts(&mut self, on_server: bool) -> Result<(), StoreError> {
        self.db
            .execute("UPDATE meta SET server_drafts = ?1", params![on_server])
            .map(|_| ())
            .map_err(StoreError::sqlite("keeping where drafts go"))
    }

    /// `Some(true)` where drafts go on the server, `Some(false)` where they
    /// stay here, `None` before a gesture session said.
    pub fn server_drafts(&self) -> Result<Option<bool>, StoreError> {
        self.db
            .query_row("SELECT server_drafts FROM meta", [], |r| r.get(0))
            .map_err(StoreError::sqlite("reading where drafts go"))
    }

    /// A version built for an upload, and its `save_draft` record, in one
    /// transaction: the version's Message-ID is the record's marker
    /// (SYNC-14); the upload still waiting is cancelled (SYNC-41). The
    /// record is `who`'s, or the agent's while the draft is still its own
    /// (an upload is not the user's edit). The version's number.
    pub fn record_version(
        &mut self,
        who: &Who,
        draft: DraftId,
        message_id: &str,
        bytes: &[u8],
        words: u32,
    ) -> Result<(DraftRecorded, u32), DraftError> {
        let who = &super::uploader(&row(&self.db, draft)?, who);
        let hash = self.write_draft_blob(bytes)?;
        let marker = message_id.trim_matches(['<', '>', ' ']);
        let err = StoreError::sqlite;
        let tx = self
            .db
            .transaction()
            .map_err(err("starting a draft's upload"))?;
        live(&tx, draft)?;
        supersede(&tx, draft)?;
        let record =
            insert_draft_record(&tx, who, GestureKind::SaveDraft, draft, None, Undoable::No)?;
        tx.execute(
            "UPDATE journal SET upload_marker = ?2 WHERE id = ?1",
            params![record.0, marker],
        )
        .map_err(err("keeping an upload's marker"))?;
        // In step with its base, the draft is due only to read Drafts, a
        // draft written elsewhere come beside it (#235): its version holds
        // nothing the server's does not, and is never appended (#283).
        tx.execute(
            "UPDATE journal SET args = json_set(args, '$.in_step', json('true'))
             WHERE id = ?1 AND EXISTS (
                 SELECT 1 FROM drafts d
                 WHERE d.id = ?2 AND d.changed_since_base = 0
                   AND (d.base_gm_msgid IS NOT NULL OR d.base_uid IS NOT NULL))",
            params![record.0, draft.0],
        )
        .map_err(err("keeping an upload's reading"))?;
        let number = insert_version(
            &tx,
            draft,
            &VersionRow {
                message_id: marker,
                blob: &hash,
                size: bytes.len() as i64,
                words: i64::from(words),
                written: Written::Here,
                record: Some(record),
                server: None,
            },
            "keeping a draft's version",
        )?;
        // The record's reading of Drafts sees every draft written elsewhere
        // the copy holds: none of them makes this one due again.
        tx.execute(
            &format!(
                "UPDATE drafts AS d
                 SET kept_here = NULL,
                     beside_read = max(d.beside_read, coalesce({}, 0))
                 WHERE d.id = ?1",
                newest_beside()
            ),
            params![draft.0],
        )
        .map_err(err("keeping a draft's version"))?;
        tx.commit().map_err(err("committing a draft's upload"))?;
        let seq = self.apply(record)?;
        Ok((DraftRecorded { record, seq }, number))
    }

    /// What an upload record appends, and what the sender reads first.
    /// `None` when its draft is gone from the live ones (sent, discarded,
    /// in conflict): nothing to send. An undone discard's upload takes
    /// the newest version again. An agent's `create_draft` and
    /// `update_draft` hold no version: they end with nothing sent, and
    /// the draft, changed since its base, is built and uploaded as any
    /// other (never an older version again in its place).
    pub fn draft_upload(&mut self, record: RecordId) -> Result<Option<Upload>, DraftError> {
        let err = StoreError::sqlite;
        let Some(draft) = draft_of_record(&self.db, record)? else {
            return Ok(None);
        };
        let tx = self
            .db
            .transaction()
            .map_err(err("starting to read an upload"))?;
        let state = row(&tx, draft)?.state;
        if !matches!(state, DraftState::Open | DraftState::Closed) {
            return Ok(None);
        }
        let mine: Option<(u32, String, String)> = tx
            .query_row(
                "SELECT number, message_id, blob FROM draft_versions
                 WHERE draft = ?1 AND record = ?2 AND written = 'here'",
                params![draft.0, record.0],
                |r| Ok((r.get(0)?, r.get(1)?, r.get(2)?)),
            )
            .optional()
            .map_err(err("reading an upload's version"))?;
        let (kind, in_step): (String, bool) = tx
            .query_row(
                "SELECT kind, coalesce(json_extract(args, '$.in_step'), 0)
                 FROM journal WHERE id = ?1",
                params![record.0],
                |r| Ok((r.get(0)?, r.get(1)?)),
            )
            .map_err(err("reading an upload's kind"))?;
        let (number, message_id, blob) = match mine {
            Some(found) => found,
            None if kind != GestureKind::SaveDraft.name() => return Ok(None),
            None => {
                let newest: Option<(String, String, i64, i64)> = tx
                    .query_row(
                        "SELECT message_id, blob, size, words FROM draft_versions
                         WHERE draft = ?1 AND written = 'here' ORDER BY number DESC LIMIT 1",
                        params![draft.0],
                        |r| Ok((r.get(0)?, r.get(1)?, r.get(2)?, r.get(3)?)),
                    )
                    .optional()
                    .map_err(err("reading a draft's newest version"))?;
                let Some((message_id, blob, size, words)) = newest else {
                    return Ok(None);
                };
                let number = insert_version(
                    &tx,
                    draft,
                    &VersionRow {
                        message_id: &message_id,
                        blob: &blob,
                        size,
                        words,
                        written: Written::Here,
                        record: Some(record),
                        server: None,
                    },
                    "keeping a version uploaded again",
                )?;
                tx.execute(
                    "UPDATE journal SET upload_marker = ?2 WHERE id = ?1",
                    params![record.0, message_id],
                )
                .map_err(err("keeping an upload's marker"))?;
                (number, message_id, blob)
            }
        };
        let lineage = lineage(&tx, draft)?;
        tx.commit().map_err(err("committing an upload's version"))?;
        let bytes = self.draft_blob(&blob)?.ok_or_else(|| StoreError::Corrupt {
            doing: "reading an upload's version",
            what: format!("draft {}'s version {number} has no bytes", draft.0),
        })?;
        Ok(Some(Upload {
            draft,
            number,
            message_id,
            bytes,
            lineage,
            in_step,
        }))
    }

    /// The draft's versions the sender looks for in Drafts: the ones the
    /// server holds (the base, the ones replaced, the ones taken from
    /// elsewhere), and every one built here, whatever became of it: a copy
    /// of it may be there unknown to the store, its `APPEND`'s answer lost.
    pub fn server_versions(&self, draft: DraftId) -> Result<Vec<ServerVersion>, StoreError> {
        let mut statement = self
            .db
            .prepare(&format!(
                "SELECT {VERSION} FROM draft_versions
                 WHERE draft = ?1 AND (state IN ('on_server', 'replaced') OR written = 'here')
                 ORDER BY number"
            ))
            .map_err(StoreError::sqlite(
                "reading a draft's versions on the server",
            ))?;
        let rows = statement
            .query_map(params![draft.0], server_version)
            .and_then(|rows| rows.collect::<Result<Vec<_>, _>>())
            .map_err(StoreError::sqlite(
                "reading a draft's versions on the server",
            ))?;
        Ok(rows.into_iter().flatten().collect())
    }

    /// The version of an upload "to verify" whose draft ended meanwhile
    /// (sent, discarded), and its draft: the record still looks for its
    /// copy, which nothing else knows of (#236). `None` for any other
    /// record: a live draft's goes as any upload, and one waiting for an
    /// answer (a conflict, gone elsewhere) moves nothing.
    pub fn ended_upload(
        &self,
        record: RecordId,
    ) -> Result<Option<(DraftId, ServerVersion)>, StoreError> {
        let found = self
            .db
            .query_row(
                &format!(
                    "SELECT {VERSION}, draft FROM draft_versions
                     WHERE record = ?1 AND written = 'here' AND state = 'local'
                       AND draft IN (SELECT id FROM drafts WHERE state IN ('sent', 'discarded'))"
                ),
                params![record.0],
                |r| Ok((r.get(VERSION_COLUMNS).map(DraftId)?, server_version(r)?)),
            )
            .optional()
            .map_err(StoreError::sqlite("reading an ended draft's upload"))?;
        Ok(found.and_then(|(draft, version)| Some((draft, version?))))
    }

    /// Those of `ids` (Message-IDs, without angle brackets) that are a
    /// version of a draft of ours, whichever: what the sender finds in
    /// Drafts under one of them was not written elsewhere, even beside
    /// another draft of the same conversation.
    pub fn versions_among(&self, ids: &[String]) -> Result<Vec<String>, StoreError> {
        let mut statement = self
            .db
            .prepare_cached("SELECT EXISTS (SELECT 1 FROM draft_versions WHERE message_id = ?1)")
            .map_err(StoreError::sqlite("finding our versions"))?;
        let mut ours = Vec::new();
        for id in ids {
            if statement
                .query_row(params![id], |r| r.get::<_, bool>(0))
                .map_err(StoreError::sqlite("finding our versions"))?
            {
                ours.push(id.clone());
            }
        }
        Ok(ours)
    }

    /// The draft a record names.
    pub fn record_draft(&self, record: RecordId) -> Result<Option<DraftId>, StoreError> {
        draft_of_record(&self.db, record)
    }

    /// The server took version `number`: its `APPEND` answered OK, or its
    /// copy found in Drafts. Its bytes count in the day's uploads from now
    /// on ([`Store::uploaded_since`]), though the server has not said where
    /// it is yet, and may never (#237).
    pub fn version_taken(&mut self, draft: DraftId, number: u32) -> Result<(), StoreError> {
        self.db
            .execute(
                "UPDATE draft_versions SET appended = 1 WHERE draft = ?1 AND number = ?2",
                params![draft.0, number],
            )
            .map(|_| ())
            .map_err(StoreError::sqlite("keeping a version taken"))
    }

    /// Version `number` appended: on the server, its conversation kept;
    /// the draft's base now ([`Store::version_on_server`]).
    pub fn version_appended(
        &mut self,
        draft: DraftId,
        number: u32,
        server: &Base,
        thread: Option<u64>,
    ) -> Result<i64, DraftError> {
        self.db
            .execute(
                "UPDATE draft_versions SET gm_thrid = ?3 WHERE draft = ?1 AND number = ?2",
                params![draft.0, number, thread.map(|t| t as i64)],
            )
            .map_err(StoreError::sqlite("keeping a version's conversation"))?;
        self.version_on_server(draft, number, server)
    }

    /// A version found gone from the server (the phone replaced it):
    /// `replaced`, kept in the store (absence is never deletion).
    pub fn version_gone(&mut self, draft: DraftId, number: u32) -> Result<(), StoreError> {
        self.db
            .execute(
                "UPDATE draft_versions SET state = 'replaced'
                 WHERE draft = ?1 AND number = ?2 AND state = 'on_server'",
                params![draft.0, number],
            )
            .map(|_| ())
            .map_err(StoreError::sqlite("keeping a version gone"))
    }

    /// A draft's record ended with nothing left to send. One that read the
    /// base and found it changed ends with what it found instead, in one
    /// write ([`ends_with`]).
    pub fn draft_record_done(&mut self, record: RecordId) -> Result<i64, StoreError> {
        let tx = self
            .db
            .transaction()
            .map_err(StoreError::sqlite("starting a draft's record's end"))?;
        set_state(&tx, record, RecordState::Done)?;
        if let Some(draft) = draft_of_record(&tx, record)? {
            add_draft_change(&tx, ChangeKind::Settled, draft, Some(record))?;
        }
        tx.commit()
            .map_err(StoreError::sqlite("committing a draft's record's end"))?;
        last_seq(&self.db)
    }

    /// A record of a draft in step with its base ([`Upload::in_step`]) that
    /// found nothing beside ours: it ends with nothing appended, and the
    /// version built for it, never sent, is no version of the draft's.
    pub fn draft_in_step_done(&mut self, record: RecordId) -> Result<i64, StoreError> {
        let tx = self
            .db
            .transaction()
            .map_err(StoreError::sqlite("starting a draft's record's end"))?;
        tx.execute(
            "DELETE FROM draft_versions
             WHERE record = ?1 AND written = 'here' AND state = 'local'",
            params![record.0],
        )
        .map_err(StoreError::sqlite("leaving a version never sent"))?;
        set_state(&tx, record, RecordState::Done)?;
        if let Some(draft) = draft_of_record(&tx, record)? {
            add_draft_change(&tx, ChangeKind::Settled, draft, Some(record))?;
        }
        tx.commit()
            .map_err(StoreError::sqlite("committing a draft's record's end"))?;
        last_seq(&self.db)
    }

    /// The draft waits here, and why (the foot says it); it goes once
    /// there is room.
    pub fn draft_kept_here(&mut self, draft: DraftId, why: KeptHere) -> Result<(), StoreError> {
        let tx = self
            .db
            .transaction()
            .map_err(StoreError::sqlite("starting a draft kept here"))?;
        tx.execute(
            "UPDATE drafts SET kept_here = ?2 WHERE id = ?1",
            params![draft.0, why.as_str()],
        )
        .map_err(StoreError::sqlite("keeping a draft here"))?;
        add_draft_change(&tx, ChangeKind::Draft, draft, None)?;
        tx.commit()
            .map_err(StoreError::sqlite("committing a draft kept here"))
    }

    /// Why the draft waits here, if it does.
    pub fn kept_here(&self, draft: DraftId) -> Result<Option<KeptHere>, StoreError> {
        let why: Option<String> = self
            .db
            .query_row(
                "SELECT kept_here FROM drafts WHERE id = ?1",
                params![draft.0],
                |r| r.get(0),
            )
            .optional()
            .map_err(StoreError::sqlite("reading why a draft waits"))?
            .flatten();
        Ok(match why.as_deref() {
            Some("quota") => Some(KeptHere::Quota),
            Some("day") => Some(KeptHere::Day),
            _ => None,
        })
    }

    /// What a record read of the base is committed, and the record's end
    /// with it: its one step ([`Step::GestureStep`]).
    fn base_read(&self, record: Option<RecordId>, doing: &'static str) -> Result<(), StoreError> {
        if record.is_none() {
            return Ok(());
        }
        next_step();
        hook(Step::GestureStep).map_err(|e| StoreError::io(doing, &self.dir, e))
    }

    /// The successor, unchanged here since the base: it becomes the draft,
    /// its fields ours, its version the base (section 4's table, row 2).
    /// `record`, the upload that read it, ends in the same write
    /// ([`ends_with`]).
    pub fn take_successor(
        &mut self,
        draft: DraftId,
        record: Option<RecordId>,
        version: &Elsewhere<'_>,
    ) -> Result<i64, DraftError> {
        let hash = self.write_draft_blob(version.bytes)?;
        let err = StoreError::sqlite;
        let tx = self.db.transaction().map_err(err("starting a successor"))?;
        live(&tx, draft)?;
        tx.execute(
            "UPDATE draft_versions SET state = 'replaced' WHERE draft = ?1 AND state = 'on_server'",
            params![draft.0],
        )
        .map_err(err("replacing a draft's versions"))?;
        let number = insert_elsewhere(&tx, draft, version, &hash, record)?;
        take_fields(&tx, draft, version.fields)?;
        base_to(&tx, draft, Some(number), false)?;
        add_draft_change(&tx, ChangeKind::Draft, draft, record)?;
        ends_with(&tx, draft, record)?;
        tx.commit().map_err(err("committing a successor"))?;
        self.base_read(record, "committing a successor")?;
        tracing::info!(
            draft = draft.0,
            number,
            "a draft taken as changed elsewhere"
        );
        Ok(last_seq(&self.db)?)
    }

    /// The successor, and ours changed here too: both kept, nothing sent
    /// or overwritten; the draft in `conflict` until the user chooses.
    /// `record` ends in the same write ([`ends_with`]).
    pub fn draft_conflict(
        &mut self,
        draft: DraftId,
        record: Option<RecordId>,
        version: &Elsewhere<'_>,
    ) -> Result<i64, DraftError> {
        let hash = self.write_draft_blob(version.bytes)?;
        let err = StoreError::sqlite;
        let tx = self.db.transaction().map_err(err("starting a conflict"))?;
        live(&tx, draft)?;
        tx.execute(
            "UPDATE draft_versions SET state = 'replaced' WHERE draft = ?1 AND state = 'on_server'",
            params![draft.0],
        )
        .map_err(err("replacing a draft's versions"))?;
        let number = insert_elsewhere(&tx, draft, version, &hash, record)?;
        set_draft_state(&tx, draft, DraftState::Conflict)?;
        add_draft_change(&tx, ChangeKind::Draft, draft, record)?;
        ends_with(&tx, draft, record)?;
        tx.commit().map_err(err("committing a conflict"))?;
        self.base_read(record, "committing a conflict")?;
        tracing::info!(
            draft = draft.0,
            number,
            "a draft changed here and elsewhere"
        );
        Ok(last_seq(&self.db)?)
    }

    /// The base gone and no successor: "supprimé ou envoyé ailleurs".
    /// `record` ends in the same write ([`ends_with`]).
    pub fn draft_gone(
        &mut self,
        draft: DraftId,
        record: Option<RecordId>,
    ) -> Result<i64, DraftError> {
        let err = StoreError::sqlite;
        let tx = self
            .db
            .transaction()
            .map_err(err("starting a draft gone"))?;
        live(&tx, draft)?;
        tx.execute(
            "UPDATE draft_versions SET state = 'replaced' WHERE draft = ?1 AND state = 'on_server'",
            params![draft.0],
        )
        .map_err(err("replacing a draft's versions"))?;
        set_draft_state(&tx, draft, DraftState::GoneElsewhere)?;
        add_draft_change(&tx, ChangeKind::Draft, draft, record)?;
        ends_with(&tx, draft, record)?;
        tx.commit().map_err(err("committing a draft gone"))?;
        self.base_read(record, "committing a draft gone")?;
        tracing::info!(draft = draft.0, "a draft gone from the server");
        Ok(last_seq(&self.db)?)
    }

    /// Where a draft stands with the server: its `draft` event.
    pub fn draft_server(&self, draft: DraftId) -> Result<Option<DraftServer>, StoreError> {
        draft_server(&self.db, draft)
    }

    /// The other side of a conflict: its fields, as read from its message.
    pub fn other_version(&self, draft: DraftId) -> Result<Option<(u32, DraftFields)>, StoreError> {
        Ok(other_version(&self.db, draft)?
            .and_then(|(number, fields)| Some((number, fields_of(&fields)?))))
    }

    /// The user's answer to the conflict sheet. "Garder celle-ci": the
    /// other version becomes the base, so ours replaces it (moved to the
    /// Trash after); "Garder l'autre version": it becomes the draft, ours
    /// among the versions; "Garder les deux": ours goes as a new draft, the
    /// other left there, no longer ours. Nothing is sent before this.
    pub fn resolve_conflict(&mut self, draft: DraftId, keep: Keep) -> Result<i64, DraftError> {
        let err = StoreError::sqlite;
        let tx = self.db.transaction().map_err(err("starting an answer"))?;
        let state = row(&tx, draft)?.state;
        if state != DraftState::Conflict {
            return Err(DraftError::NotNow { draft, state });
        }
        let (number, fields) =
            other_version(&tx, draft)?.ok_or(DraftError::NoSuchVersion { draft, number: 0 })?;
        match keep {
            Keep::Mine => base_to(&tx, draft, Some(number), true)?,
            Keep::Theirs => {
                let fields = fields_of(&fields).ok_or_else(|| StoreError::Corrupt {
                    doing: "reading a version written elsewhere",
                    what: format!("draft {}'s version {number}", draft.0),
                })?;
                take_fields(&tx, draft, &fields)?;
                base_to(&tx, draft, Some(number), false)?;
            }
            Keep::Both => {
                // The other is no longer ours: it stays there as it is.
                tx.execute(
                    "UPDATE draft_versions SET state = 'replaced', gm_msgid = NULL,
                         mailbox = NULL, uidvalidity = NULL, uid = NULL
                     WHERE draft = ?1 AND number = ?2",
                    params![draft.0, number],
                )
                .map_err(err("leaving the other version"))?;
                base_to(&tx, draft, None, true)?;
            }
        }
        set_draft_state(&tx, draft, DraftState::Closed)?;
        add_draft_change(&tx, ChangeKind::Draft, draft, None)?;
        tx.commit().map_err(err("committing an answer"))?;
        tracing::info!(draft = draft.0, ?keep, "a conflict answered");
        Ok(last_seq(&self.db)?)
    }

    /// The user's answer to "supprimé ou envoyé ailleurs": kept, it goes
    /// again as a new draft; left, it ends here, its versions kept.
    pub fn resolve_gone(&mut self, draft: DraftId, answer: Gone) -> Result<i64, DraftError> {
        let err = StoreError::sqlite;
        let tx = self.db.transaction().map_err(err("starting an answer"))?;
        let state = row(&tx, draft)?.state;
        if state != DraftState::GoneElsewhere {
            return Err(DraftError::NotNow { draft, state });
        }
        match answer {
            Gone::Keep => {
                base_to(&tx, draft, None, true)?;
                set_draft_state(&tx, draft, DraftState::Closed)?;
            }
            Gone::Leave => set_draft_state(&tx, draft, DraftState::Discarded)?,
        }
        add_draft_change(&tx, ChangeKind::Draft, draft, None)?;
        tx.commit().map_err(err("committing an answer"))?;
        Ok(last_seq(&self.db)?)
    }

    /// A draft's base, and what tells a successor from ours, for the
    /// base's reading without an upload.
    pub fn draft_lineage(&self, draft: DraftId) -> Result<Lineage, StoreError> {
        lineage(&self.db, draft)
    }

    /// The drafts whose base is read while their composer is open, typing
    /// or idle (section 4): on the server, not changed here since, nothing
    /// of theirs waiting to go. Empty where drafts stay here. A closed one
    /// is read at its next upload.
    pub fn drafts_to_watch(&self) -> Result<Vec<DraftId>, StoreError> {
        if self.server_drafts()? != Some(true) {
            return Ok(Vec::new());
        }
        let mut statement = self
            .db
            .prepare(
                "SELECT d.id FROM drafts d
                 WHERE d.changed_since_base = 0 AND d.state = 'open'
                   AND (d.base_gm_msgid IS NOT NULL OR d.base_uid IS NOT NULL)
                   AND NOT EXISTS (
                       SELECT 1 FROM journal j
                       WHERE j.kind IN ('save_draft', 'create_draft', 'update_draft',
                                        'discard_draft')
                         AND j.state IN ('recorded', 'waiting', 'sending', 'checking')
                         AND json_extract(j.args, '$.draft') = d.id)
                 ORDER BY d.id",
            )
            .map_err(StoreError::sqlite("finding the drafts to watch"))?;
        statement
            .query_map([], |r| r.get(0).map(DraftId))
            .and_then(|rows| rows.collect())
            .map_err(StoreError::sqlite("finding the drafts to watch"))
    }

    /// The base read while the draft is open or idle, and gone: `version`,
    /// the successor, taken; none, "supprimé ou envoyé ailleurs". Nothing
    /// when the draft moved on since it was read (a save, a send, a record
    /// of its own waiting): its next upload reads the base again, and
    /// raises the conflict if there is one. Whether it wrote.
    pub fn found_elsewhere(
        &mut self,
        draft: DraftId,
        base: &Base,
        version: Option<&Elsewhere<'_>>,
    ) -> Result<bool, DraftError> {
        let still = {
            let row = row(&self.db, draft)?;
            let lineage = lineage(&self.db, draft)?;
            row.state == DraftState::Open
                && lineage.base.as_ref() == Some(base)
                && self.drafts_to_watch()?.contains(&draft)
        };
        if !still {
            return Ok(false);
        }
        match version {
            Some(version) => self.take_successor(draft, None, version)?,
            None => self.draft_gone(draft, None)?,
        };
        Ok(true)
    }

    /// A send stopped at the check (SYNC-13): its draft's base changed
    /// elsewhere. The entry, still `queued`, is `cancelled` with why, its
    /// draft back in Brouillons as changed here (the user meant this text),
    /// so that its next upload reads the base and raises the conflict, or
    /// says it is gone. Nothing was given to SMTP.
    pub fn send_stopped(&mut self, entry: owl_types::OutboxId) -> Result<i64, DraftError> {
        let err = StoreError::sqlite;
        let tx = self
            .db
            .transaction()
            .map_err(err("starting a stopped send"))?;
        let draft: i64 = tx
            .query_row(
                "SELECT draft FROM outbox WHERE id = ?1",
                params![entry.0],
                |r| r.get(0),
            )
            .map_err(err("reading a stopped send"))?;
        super::outbox::move_in(
            &tx,
            entry,
            owl_types::OutboxState::Cancelled,
            Some(STOPPED),
            None,
        )?;
        tx.execute(
            "UPDATE drafts SET changed_since_base = 1 WHERE id = ?1",
            params![draft],
        )
        .map_err(err("keeping a stopped send's draft"))?;
        tx.commit().map_err(err("committing a stopped send"))?;
        tracing::info!(
            entry = entry.0,
            draft,
            "a send stopped: its draft changed elsewhere"
        );
        Ok(last_seq(&self.db)?)
    }

    /// Bytes of our versions uploaded since `since` (seconds, UTC): the
    /// day's count against [`DAY_BYTES`]. A version counts once the server
    /// took it ([`Store::version_taken`]), and wherever the store knows it
    /// there: a copy found later, its `APPEND`'s answer lost.
    pub fn uploaded_since(&self, since: i64) -> Result<u64, StoreError> {
        self.db
            .query_row(
                "SELECT coalesce(sum(size), 0) FROM draft_versions
                 WHERE written = 'here' AND saved_at >= ?1
                   AND (appended = 1 OR state IN ('on_server', 'replaced', 'trashed'))",
                params![since],
                |r| r.get::<_, i64>(0),
            )
            .map(|n| n.max(0) as u64)
            .map_err(StoreError::sqlite("counting the day's uploads"))
    }

    /// The drafts whose upload is due at `at` (seconds, UTC), by section
    /// 4's rule. Nothing of theirs is waiting to go, and either:
    ///
    /// - changed since their base and not empty ([`super::EMPTY`]: an
    ///   empty one is never uploaded), and closed, or open and still for
    ///   [`IDLE`] seconds (a big one, [`BIG_EVERY`] since its last upload);
    /// - or on the server, with a draft written elsewhere that the copy
    ///   brought into their conversation (#235): at once, and once
    ///   (`drafts.beside_read`). The record reads Drafts, where ours yields
    ///   or the conflict is raised, and appends nothing: should the sender
    ///   find none beside it, gone since, ours is there unchanged (#283).
    ///
    /// None where drafts stay here.
    pub fn drafts_due(&self, at: i64) -> Result<Vec<DraftId>, StoreError> {
        if self.server_drafts()? != Some(true) {
            return Ok(Vec::new());
        }
        let mut statement = self
            .db
            .prepare(&format!(
                "SELECT d.id FROM drafts d
                 WHERE d.state IN ('open', 'closed')
                   AND NOT EXISTS (
                       SELECT 1 FROM journal j
                       WHERE j.kind IN ('save_draft', 'create_draft', 'update_draft',
                                        'discard_draft')
                         AND j.state IN ('recorded', 'waiting', 'sending', 'checking')
                         AND json_extract(j.args, '$.draft') = d.id)
                   AND ((d.changed_since_base = 1
                         AND d.id NOT IN (SELECT id FROM drafts WHERE {empty})
                         AND (d.state = 'closed'
                              OR (d.saved_at <= ?1 - ?2
                                  AND (length(CAST(d.text AS BLOB)) + coalesce(
                                          (SELECT sum(size) FROM draft_attachments a
                                           WHERE a.draft = d.id), 0) <= ?3
                                       OR d.uploaded_at IS NULL OR d.uploaded_at <= ?1 - ?4))))
                        OR ((d.base_gm_msgid IS NOT NULL OR d.base_uid IS NOT NULL)
                            AND {beside} > d.beside_read))
                 ORDER BY d.id",
                empty = super::EMPTY,
                beside = newest_beside()
            ))
            .map_err(StoreError::sqlite("finding the drafts to upload"))?;
        statement
            .query_map(params![at, IDLE, BIG as i64, BIG_EVERY], |r| {
                r.get(0).map(DraftId)
            })
            .and_then(|rows| rows.collect())
            .map_err(StoreError::sqlite("finding the drafts to upload"))
    }

    /// A send's end, out of the outbox's own steps ([`end_of_send`]).
    pub fn record_sent_draft(&mut self, draft: DraftId) -> Result<Option<RecordId>, DraftError> {
        let err = StoreError::sqlite;
        let tx = self
            .db
            .transaction()
            .map_err(err("starting a send's end"))?;
        row(&tx, draft)?;
        let record = end_of_send(&tx, draft)?;
        tx.commit().map_err(err("committing a send's end"))?;
        Ok(record)
    }
}

/// A send's end (section 4, "Drafts and the copy"; SYNC-12): the draft's
/// versions on the server go to the Trash, a `discard_draft` of origin
/// `send`, not undoable, waiting at once. `None` when none is there, known
/// or not (`copy_unknown`, #236).
pub(super) fn end_of_send(
    tx: &Transaction<'_>,
    draft: DraftId,
) -> Result<Option<RecordId>, StoreError> {
    let there: bool = tx
        .query_row(
            "SELECT EXISTS (SELECT 1 FROM draft_versions
                            WHERE draft = ?1 AND state IN ('on_server', 'replaced')
                              AND (gm_msgid IS NOT NULL OR uid IS NOT NULL))",
            params![draft.0],
            |r| r.get(0),
        )
        .map_err(StoreError::sqlite("reading a draft's versions"))?;
    if !there && !super::copy_unknown(tx, draft)? {
        return Ok(None);
    }
    supersede(tx, draft)?;
    let who = Who {
        actor: owl_types::Actor::User,
        origin: Origin::Send,
    };
    let record = insert_draft_record(
        tx,
        &who,
        GestureKind::DiscardDraft,
        draft,
        None,
        Undoable::No,
    )?;
    set_state(tx, record, RecordState::Waiting)?;
    add_draft_change(tx, ChangeKind::Draft, draft, Some(record))?;
    Ok(Some(record))
}

/// The fields of a version written elsewhere made the draft's.
fn take_fields(
    tx: &Transaction<'_>,
    draft: DraftId,
    fields: &DraftFields,
) -> Result<(), StoreError> {
    tx.execute(
        "UPDATE drafts SET to_list = ?2, cc_list = ?3, bcc_list = ?4, subject = ?5, text = ?6
         WHERE id = ?1",
        params![
            draft.0,
            json(&fields.to)?,
            json(&fields.cc)?,
            json(&fields.bcc)?,
            fields.subject,
            fields.text,
        ],
    )
    .map(|_| ())
    .map_err(StoreError::sqlite("taking a draft's fields"))
}

/// Where a draft stands with the server, as the composer shows it
/// (writing.md section 4): why it waits here, and the version written
/// elsewhere it shows (the conflict's other side, or the one taken).
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct DraftServer {
    pub kept_here: Option<KeptHere>,
    pub elsewhere: Option<OtherVersion>,
}

/// A version written elsewhere, as the conflict sheet and "Repris tel que
/// modifié ailleurs" show it.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct OtherVersion {
    pub number: u32,
    pub fields: DraftFields,
    /// Seconds since the epoch, UTC.
    pub saved_at: i64,
    pub words: u32,
    /// It is the draft now, nothing changed here since: taken, not asked.
    pub taken: bool,
}

/// The newest version written elsewhere, while it is the conflict's other
/// side or the base nothing changed here since; `None` for no such draft.
pub(crate) fn draft_server(
    db: &Connection,
    draft: DraftId,
) -> Result<Option<DraftServer>, StoreError> {
    type Line = (
        String,
        Option<String>,
        bool,
        Option<u32>,
        Option<String>,
        Option<i64>,
        Option<u32>,
        Option<bool>,
    );
    let line: Option<Line> = db
        .query_row(
            "SELECT d.state, d.kept_here, d.changed_since_base,
                    v.number, v.fields, v.saved_at, v.words,
                    v.gm_msgid IS d.base_gm_msgid AND v.mailbox IS d.base_mailbox
                        AND v.uidvalidity IS d.base_uidvalidity AND v.uid IS d.base_uid
             FROM drafts d
             LEFT JOIN draft_versions v ON v.draft = d.id AND v.number =
                 (SELECT max(number) FROM draft_versions
                  WHERE draft = d.id AND written = 'elsewhere')
             WHERE d.id = ?1",
            params![draft.0],
            |r| {
                Ok((
                    r.get(0)?,
                    r.get(1)?,
                    r.get(2)?,
                    r.get(3)?,
                    r.get(4)?,
                    r.get(5)?,
                    r.get(6)?,
                    r.get(7)?,
                ))
            },
        )
        .optional()
        .map_err(StoreError::sqlite("reading a draft's server side"))?;
    let Some((state, kept, changed, number, fields, saved_at, words, is_base)) = line else {
        return Ok(None);
    };
    let kept_here = match kept.as_deref() {
        Some("quota") => Some(KeptHere::Quota),
        Some("day") => Some(KeptHere::Day),
        _ => None,
    };
    let conflict = state == "conflict";
    let taken = !conflict && !changed && is_base == Some(true);
    let elsewhere = match (number, fields.as_deref().and_then(fields_of)) {
        (Some(number), Some(fields)) if conflict || taken => Some(OtherVersion {
            number,
            fields,
            saved_at: saved_at.unwrap_or_default(),
            words: words.unwrap_or_default(),
            taken,
        }),
        _ => None,
    };
    Ok(Some(DraftServer {
        kept_here,
        elsewhere,
    }))
}
