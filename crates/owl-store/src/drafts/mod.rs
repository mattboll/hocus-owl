//! Drafts in the store (writing.md, sections 4, 7, 11 and 13): saved here
//! at once, in the writer's transaction, with their files' bytes as blobs;
//! their versions kept for good; their records (`create_draft`,
//! `update_draft`, `save_draft`, `discard_draft`) in the journal, naming
//! the draft rather than messages. Uploading is the sender's (`owl-sync`);
//! a newer upload of a draft cancels the one still waiting (SYNC-41).
//! Where the server has no `\Drafts`, drafts stay on this computer
//! ([`server`]).
//!
//! The copy brings our versions back: migration 0009's triggers link each
//! to its draft by Message-ID and size, and mark every `\Draft` message,
//! which readers keep out of conversations' messages.

mod outbox;
mod read;
mod server;
mod told;

use std::collections::BTreeSet;
use std::fmt;
use std::time::Instant;

use owl_types::{
    Actor, ConversationId, DraftId, DraftMode, DraftState, GestureKind, GmMsgId, LocalId, Origin,
    OutboxId, VersionState, Written,
};
use rusqlite::{Connection, OptionalExtension, Transaction, params};

use crate::blob;
use crate::error::{ReadError, StoreError};
use crate::journal::{
    ChangeKind, CurrentRights, GestureError, Pace, Record, RecordId, RecordState, Refusal,
    Undoable, UndoneHow, Who, add_draft_change, cancel, insert_draft_record, last_seq,
    refuse_apart, set_state,
};
use crate::reading::Person;
use crate::store::{Pause, Store, now};
use crate::{BLOBS, TMP};

pub use outbox::{NewSend, OutboxEntry, OutboxMoved, ServerLimits};
pub(crate) use outbox::{sent_folder, server_limits};
pub use read::{DraftRef, DraftRow};
pub(crate) use read::{draft, drafted_conversations, drafts, key_of, outbox};
pub(crate) use server::draft_server;
pub use server::{
    BIG, BIG_EVERY, DAY_BYTES, DraftServer, Elsewhere, Gone, IDLE, Keep, KeptHere, Lineage,
    OtherVersion, STOPPED, ServerVersion, Upload,
};
pub use told::{StuckSend, StuckSends, Unsent};

/// Every blob drafts and the outbox name: the sweep keeps them, an erase
/// leaves them.
pub(crate) const BLOBS_NAMED: &str = "SELECT blob FROM draft_versions
     UNION SELECT blob FROM draft_attachments
     UNION SELECT blob FROM outbox WHERE blob IS NOT NULL
     UNION SELECT blob_with_bcc FROM outbox WHERE blob_with_bcc IS NOT NULL";

/// A draft's text at most, in bytes (section 4: the link's lines stop at 1
/// MiB).
pub const MAX_TEXT: usize = 512 * 1024;

/// What the user or an agent writes of a draft.
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct DraftFields {
    pub to: Vec<Person>,
    pub cc: Vec<Person>,
    /// In the envelope only, never in a header (CONT-02).
    pub bcc: Vec<Person>,
    pub subject: String,
    pub text: String,
    /// The From address's signature goes under the text, as a block
    /// (richer-writing.md section 2.6); `false` once the user left it out
    /// of this mail.
    pub signed: bool,
    /// The text's formats as JSON (owl_compose::rich, richer-writing.md
    /// section 4.6); `None` in plain text ("Texte brut").
    pub formats: Option<String>,
}

/// A draft as it is created.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct NewDraft {
    pub mode: DraftMode,
    /// A reply's or a forward's conversation.
    pub conversation: Option<ConversationId>,
    /// The message answered or forwarded.
    pub answered: Option<LocalId>,
    /// The account's address, with its display name.
    pub from: Person,
    pub fields: DraftFields,
    /// Fixed at creation, kept in every version (CONT-32): without angle
    /// brackets.
    pub in_reply_to: Option<String>,
    pub references: Vec<String>,
}

/// A server version: Gmail's id, or a plain server's place.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum Base {
    Gmail(GmMsgId),
    Place(owl_types::Uid),
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord, Hash)]
pub struct DraftAttachmentId(pub i64);

/// A file of a draft, its bytes in the store.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct DraftAttachment {
    pub id: DraftAttachmentId,
    /// As the user sees it (CONT-22, CONT-23).
    pub name: String,
    pub mime_type: String,
    pub size: u64,
    /// Its blob's hash.
    pub blob: String,
}

/// A draft, as kept.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Draft {
    pub id: DraftId,
    /// The user, or the agent that prepared it.
    pub origin: Actor,
    /// An agent's draft the user changed: his from then on.
    pub edited_by_user: bool,
    pub mode: DraftMode,
    /// Its conversation now, from its stable identity; `None` for a new
    /// message, or a conversation no longer here.
    pub conversation: Option<ConversationId>,
    pub answered: Option<LocalId>,
    pub from: Person,
    pub fields: DraftFields,
    pub in_reply_to: Option<String>,
    pub references: Vec<String>,
    /// The server version it was last in step with.
    pub base: Option<Base>,
    pub changed_since_base: bool,
    pub state: DraftState,
    /// Seconds since the epoch, UTC.
    pub created_at: i64,
    pub saved_at: i64,
    pub uploaded_at: Option<i64>,
    pub attachments: Vec<DraftAttachment>,
}

/// A version to keep: one built for an upload, or a successor taken from
/// elsewhere.
#[derive(Debug, Clone, Copy)]
pub struct NewVersion<'a> {
    /// Without angle brackets: its upload marker (SYNC-14).
    pub message_id: &'a str,
    pub bytes: &'a [u8],
    pub words: u32,
    pub written: Written,
    pub record: Option<RecordId>,
}

/// A draft's version, as kept.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct DraftVersion {
    pub number: u32,
    pub message_id: String,
    pub blob: String,
    pub size: u64,
    pub saved_at: i64,
    pub words: u32,
    pub written: Written,
    pub server: Option<Base>,
    pub state: VersionState,
    pub record: Option<RecordId>,
    /// The message the copy brought it back as.
    pub message: Option<LocalId>,
}

/// A draft created: its record when an agent made it.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct DraftCreated {
    pub draft: DraftId,
    pub record: Option<RecordId>,
    pub seq: i64,
}

/// A draft's record written and shown.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct DraftRecorded {
    pub record: RecordId,
    pub seq: i64,
}

/// Why a draft's write did nothing.
#[derive(Debug)]
pub enum DraftError {
    /// An agent's rights or limits, or a name that is not there: in words.
    Refused(Refusal),
    NoSuchDraft(DraftId),
    /// Not now: the draft is sent, discarded, in the outbox, or (to send)
    /// in conflict.
    NotNow {
        draft: DraftId,
        state: DraftState,
    },
    /// Over [`MAX_TEXT`].
    TooLong {
        bytes: usize,
    },
    NoSuchAttachment(DraftAttachmentId),
    NoSuchVersion {
        draft: DraftId,
        number: u32,
    },
    NoSuchEntry(owl_types::OutboxId),
    /// Not in the outbox's graph ([`owl_types::OutboxState::may_become`]).
    Transition {
        entry: owl_types::OutboxId,
        from: owl_types::OutboxState,
        to: owl_types::OutboxState,
    },
    /// Not in the copy's graph ([`owl_types::SentCopy::may_become`]), or
    /// the entry not where its copy goes on.
    CopyTransition {
        entry: owl_types::OutboxId,
        from: owl_types::SentCopy,
        to: owl_types::SentCopy,
    },
    /// The disk refused a blob.
    Paused(Pause),
    Store(StoreError),
}

impl fmt::Display for DraftError {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            DraftError::Refused(r) => r.fmt(f),
            DraftError::NoSuchDraft(d) => write!(f, "there is no draft {} here", d.0),
            DraftError::NotNow { draft, state } => {
                write!(f, "draft {} is {state}: not now", draft.0)
            }
            DraftError::TooLong { bytes } => {
                write!(f, "a draft's text of {bytes} bytes, {MAX_TEXT} at most")
            }
            DraftError::NoSuchAttachment(a) => write!(f, "there is no attachment {} here", a.0),
            DraftError::NoSuchVersion { draft, number } => {
                write!(f, "draft {} has no version {number}", draft.0)
            }
            DraftError::NoSuchEntry(e) => write!(f, "there is no outbox entry {} here", e.0),
            DraftError::Transition { entry, from, to } => {
                write!(f, "outbox entry {}: {from} never becomes {to}", entry.0)
            }
            DraftError::CopyTransition { entry, from, to } => {
                write!(
                    f,
                    "outbox entry {}: a copy {from} never becomes {to} now",
                    entry.0
                )
            }
            DraftError::Paused(pause) => write!(f, "not written: {pause}"),
            DraftError::Store(e) => write!(f, "the draft could not be written: {e}"),
        }
    }
}

impl std::error::Error for DraftError {
    fn source(&self) -> Option<&(dyn std::error::Error + 'static)> {
        match self {
            DraftError::Store(e) => Some(e),
            _ => None,
        }
    }
}

impl From<StoreError> for DraftError {
    fn from(e: StoreError) -> Self {
        DraftError::Store(e)
    }
}

impl From<Refusal> for DraftError {
    fn from(r: Refusal) -> Self {
        DraftError::Refused(r)
    }
}

impl From<GestureError> for DraftError {
    fn from(e: GestureError) -> Self {
        match e {
            GestureError::Refused(r) => DraftError::Refused(r),
            GestureError::Store(e) => DraftError::Store(e),
        }
    }
}

/// What its composer closing on a draft does (`drafts.at_close`, section
/// 4).
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum AtClose {
    /// The user's: it ends when it is empty, and is kept otherwise.
    EndsEmpty,
    /// It stays whatever it holds: an agent's, and one the user asked to
    /// send or to discard.
    Stays,
    /// Its composer closed on it empty: a composer still on it brings it
    /// back.
    Ended,
}

impl AtClose {
    fn as_str(self) -> &'static str {
        match self {
            AtClose::EndsEmpty => "ends_empty",
            AtClose::Stays => "stays",
            AtClose::Ended => "ended",
        }
    }
}

/// The one meaning of "nothing written" (section 4, #274, #283), as SQL
/// over a row of `drafts`: nothing of the user's own is in it. Every
/// recipient is one its opening put (a reply's), the subject and the text
/// are blank or still as the opening put them (a reply's "Re: " and
/// quote), and every file on it is the opening's (a forward's): what he
/// took off does not count, what he added or rewrote does. De, the
/// signature and the format are not read. Where the opening is not known
/// (an agent's draft), only blank fields and no file are nothing written.
macro_rules! nothing_written {
    () => {
        "
    NOT EXISTS (SELECT 1 FROM json_each(to_list) WHERE value NOT IN
                    (SELECT value FROM json_each(coalesce(opening_to, '[]'))))
    AND NOT EXISTS (SELECT 1 FROM json_each(cc_list) WHERE value NOT IN
                        (SELECT value FROM json_each(coalesce(opening_cc, '[]'))))
    AND NOT EXISTS (SELECT 1 FROM json_each(bcc_list) WHERE value NOT IN
                        (SELECT value FROM json_each(coalesce(opening_bcc, '[]'))))
    AND (trim(subject, char(9, 10, 13, 32)) = '' OR subject IS opening_subject)
    AND (trim(text, char(9, 10, 13, 32)) = '' OR text IS opening_text)
    AND NOT EXISTS (SELECT 1 FROM draft_attachments
                    WHERE draft = drafts.id AND opening = 0)"
    };
}

/// [`nothing_written!`]: such a draft yields to one written elsewhere
/// beside it (section 4's table, #235).
pub(super) const NOTHING_WRITTEN: &str = nothing_written!();

/// Whether a row of `drafts` is empty (section 4): one the user's composer
/// ends at its close, with [`NOTHING_WRITTEN`] in it. Never so for a draft
/// that stays whatever it holds.
pub(super) const EMPTY: &str = concat!("at_close = 'ends_empty' AND ", nothing_written!());

fn json<T: serde::Serialize>(value: &T) -> Result<String, StoreError> {
    serde_json::to_string(value).map_err(|e| StoreError::Sqlite {
        doing: "writing a draft's JSON",
        error: rusqlite::Error::ToSqlConversionFailure(Box::new(e)),
    })
}

fn check_text(fields: &DraftFields) -> Result<(), DraftError> {
    match fields.text.len() {
        bytes if bytes > MAX_TEXT => Err(DraftError::TooLong { bytes }),
        _ => Ok(()),
    }
}

/// What a draft's writes check: whose it is, and where it stands.
pub(crate) struct Row {
    origin: Actor,
    edited_by_user: bool,
    state: DraftState,
}

fn row(db: &Connection, draft: DraftId) -> Result<Row, DraftError> {
    let found: Option<(String, bool, String)> = db
        .query_row(
            "SELECT origin, edited_by_user, state FROM drafts WHERE id = ?1",
            params![draft.0],
            |r| Ok((r.get(0)?, r.get(1)?, r.get(2)?)),
        )
        .optional()
        .map_err(StoreError::sqlite("reading a draft"))?;
    let (origin, edited_by_user, state) = found.ok_or(DraftError::NoSuchDraft(draft))?;
    let bad = |what: String| StoreError::Corrupt {
        doing: "reading a draft",
        what,
    };
    Ok(Row {
        origin: Actor::try_from(origin.clone()).map_err(|_| bad(origin))?,
        edited_by_user,
        state: DraftState::parse(&state).ok_or_else(|| bad(state))?,
    })
}

/// The draft, there and in a state the user may change.
fn live(db: &Connection, draft: DraftId) -> Result<Row, DraftError> {
    let row = row(db, draft)?;
    if !row.state.live() {
        return Err(DraftError::NotNow {
            draft,
            state: row.state,
        });
    }
    Ok(row)
}

/// An agent may change only its own draft, and only until the user took
/// it over: edited it, or has it open (section 7).
fn agents_own(row: &Row, who: &Actor) -> Result<(), Refusal> {
    if row.origin != *who {
        return Err(Refusal::NotItsDraft);
    }
    if row.edited_by_user || row.state == DraftState::Open {
        return Err(Refusal::TakenOver);
    }
    Ok(())
}

/// Whose an upload's record is: the agent's while the draft is still its
/// own, so that sending it makes nothing the user's (section 7).
pub(crate) fn uploader(row: &Row, who: &Who) -> Who {
    match &row.origin {
        Actor::Agent(_) if !row.edited_by_user => Who {
            actor: row.origin.clone(),
            origin: Origin::Mcp,
        },
        _ => who.clone(),
    }
}

fn set_draft_state(
    tx: &Transaction<'_>,
    draft: DraftId,
    state: DraftState,
) -> Result<(), StoreError> {
    tx.execute(
        "UPDATE drafts SET state = ?2 WHERE id = ?1",
        params![draft.0, state.as_str()],
    )
    .map(|_| ())
    .map_err(StoreError::sqlite("writing a draft's state"))
}

/// The draft's uploads still waiting, cancelled: only the newest version
/// goes (SYNC-41).
fn supersede(tx: &Transaction<'_>, draft: DraftId) -> Result<(), StoreError> {
    let waiting: Vec<i64> = tx
        .prepare_cached(
            "SELECT id FROM journal
             WHERE kind IN ('save_draft', 'update_draft') AND state IN ('recorded', 'waiting')
               AND json_extract(args, '$.draft') = ?1",
        )
        .and_then(|mut s| s.query_map(params![draft.0], |r| r.get(0))?.collect())
        .map_err(StoreError::sqlite("finding a draft's waiting uploads"))?;
    for id in waiting {
        cancel(tx, RecordId(id))?;
    }
    Ok(())
}

/// The conversation's key set for an agent's check: none for a new
/// message.
fn keys_of(conversation: Option<ConversationId>) -> BTreeSet<i64> {
    conversation.map(|c| c.key()).into_iter().collect()
}

impl Store {
    /// A draft's blob: durable before any row names it. Drafts may use the
    /// reserve the copy leaves free (SYNC-08), and are written while the
    /// copy is paused.
    fn write_draft_blob(&self, raw: &[u8]) -> Result<String, DraftError> {
        let hash = blob::hash_of(raw).to_string();
        let blobs = self.dir.join(BLOBS);
        let path = blob::path_of(&blobs, &hash);
        if !path.exists() {
            blob::write(&blobs, &self.dir.join(TMP), &hash, raw).map_err(|e| {
                let error = StoreError::io("writing a draft's blob", path, e);
                match error.pause() {
                    Some(pause) => {
                        tracing::warn!(error = %error, "the disk refused a draft's blob");
                        DraftError::Paused(pause)
                    }
                    None => DraftError::Store(error),
                }
            })?;
        }
        Ok(hash)
    }

    /// A new draft: the window's (no record: the user's uploads are
    /// `save_draft`), or an agent's `create_draft`, checked as its
    /// gestures are (the right, set apart, the pace) and recorded to be
    /// uploaded. The user's opens in the composer, and its fields are kept
    /// as its opening's: empty until he puts something of his own in it
    /// (section 4). An agent's waits closed, and stays.
    pub fn create_draft<R: CurrentRights>(
        &mut self,
        who: &Who,
        new: &NewDraft,
        rights: &R,
        pace: &mut Pace,
        at: Instant,
    ) -> Result<DraftCreated, DraftError> {
        check_text(&new.fields)?;
        let err = StoreError::sqlite;
        let tx = self.db.transaction().map_err(err("starting a draft"))?;
        if let Actor::Agent(name) = &who.actor {
            rights.with(|rights| -> Result<(), GestureError> {
                rights.allow(GestureKind::CreateDraft)?;
                refuse_apart(&tx, rights, &keys_of(new.conversation))?;
                pace.take(name, 1, at)?;
                Ok(())
            })?;
        }
        let conversation = match new.conversation {
            Some(c) => {
                let there: bool = tx
                    .query_row(
                        "SELECT EXISTS (SELECT 1 FROM messages
                                        WHERE coalesce(thread, -id) = ?1 AND draft = 0)",
                        params![c.key()],
                        |r| r.get(0),
                    )
                    .map_err(err("finding a draft's conversation"))?;
                if !there {
                    return Err(Refusal::NoSuchConversation(c).into());
                }
                // One without a stable identity cannot hold its draft.
                crate::apart::stable_identity(&tx, c)?.unwrap_or_default()
            }
            None => (None, None),
        };
        let answered: (Option<i64>, Option<String>) = match new.answered {
            Some(id) => tx
                .query_row(
                    "SELECT gm_msgid, message_id FROM messages WHERE id = ?1",
                    params![id.0],
                    |r| Ok((r.get(0)?, r.get(1)?)),
                )
                .optional()
                .map_err(err("reading the message answered"))?
                .ok_or(Refusal::NoSuchMessage(id))?,
            None => (None, None),
        };
        let (state, at_close) = match who.actor {
            Actor::User => (DraftState::Open, AtClose::EndsEmpty),
            Actor::Agent(_) => (DraftState::Closed, AtClose::Stays),
        };
        let f = &new.fields;
        let at_now = now();
        tx.execute(
            "INSERT INTO drafts (origin, mode, conversation_gm_thrid, conversation_root,
                                 answered_gm_msgid, answered_message_id, from_name, from_address,
                                 to_list, cc_list, bcc_list, subject, text, in_reply_to,
                                 reference_list, state, created_at, saved_at, signed, formats,
                                 at_close, opening_to, opening_cc, opening_bcc,
                                 opening_subject, opening_text)
             VALUES (?1, ?2, ?3, ?4, ?5, ?6, ?7, ?8, ?9, ?10, ?11, ?12, ?13, ?14, ?15, ?16,
                     ?17, ?17, ?18, ?19, ?20,
                     iif(?21, ?9, NULL), iif(?21, ?10, NULL), iif(?21, ?11, NULL),
                     iif(?21, ?12, NULL), iif(?21, ?13, NULL))",
            params![
                who.actor.to_string(),
                new.mode.as_str(),
                conversation.0,
                conversation.1,
                answered.0,
                answered.1,
                new.from.name,
                new.from.address,
                json(&f.to)?,
                json(&f.cc)?,
                json(&f.bcc)?,
                f.subject,
                f.text,
                new.in_reply_to,
                json(&new.references)?,
                state.as_str(),
                at_now,
                f.signed,
                f.formats,
                at_close.as_str(),
                who.actor == Actor::User,
            ],
        )
        .map_err(err("writing a draft"))?;
        let draft = DraftId(tx.last_insert_rowid());
        let record = match who.actor {
            Actor::User => None,
            Actor::Agent(_) => Some(insert_draft_record(
                &tx,
                who,
                GestureKind::CreateDraft,
                draft,
                None,
                Undoable::Yes,
            )?),
        };
        add_draft_change(&tx, ChangeKind::Draft, draft, None)?;
        tx.commit().map_err(err("committing a draft"))?;
        tracing::info!(draft = draft.0, actor = %who.actor, "draft created");
        if let Some(record) = record {
            self.apply(record)?;
        }
        Ok(DraftCreated {
            draft,
            record,
            seq: last_seq(&self.db)?,
        })
    }

    /// The user's `draft_save`: the whole draft, committed before the
    /// answer. Nothing changed, nothing is written; a change makes an
    /// agent's draft the user's. A draft that ended when its composer
    /// closed on it empty is open again first: a composer still on it
    /// (the closing was not its own) loses nothing typed since.
    pub fn save_draft(&mut self, draft: DraftId, fields: &DraftFields) -> Result<i64, DraftError> {
        check_text(fields)?;
        let tx = self
            .db
            .transaction()
            .map_err(StoreError::sqlite("starting a draft's save"))?;
        revive(&tx, draft)?;
        live(&tx, draft)?;
        if write_fields(&tx, draft, fields, true)? {
            add_draft_change(&tx, ChangeKind::Draft, draft, None)?;
        }
        tx.commit()
            .map_err(StoreError::sqlite("committing a draft's save"))?;
        Ok(last_seq(&self.db)?)
    }

    /// The user's De changed (richer-writing.md section 3.2): the draft's
    /// From, and whether that address's signature goes under the text,
    /// committed before the answer.
    pub fn set_draft_from(
        &mut self,
        draft: DraftId,
        from: &Person,
        signed: bool,
    ) -> Result<i64, DraftError> {
        let tx = self
            .db
            .transaction()
            .map_err(StoreError::sqlite("starting a draft's From"))?;
        live(&tx, draft)?;
        if write_from(&tx, draft, from, signed)? {
            add_draft_change(&tx, ChangeKind::Draft, draft, None)?;
        }
        tx.commit()
            .map_err(StoreError::sqlite("committing a draft's From"))?;
        Ok(last_seq(&self.db)?)
    }

    /// An agent's `update_draft`: its own draft, until the user took it
    /// over; the fields saved and their upload recorded, the one waiting
    /// cancelled.
    pub fn update_draft<R: CurrentRights>(
        &mut self,
        who: &Who,
        draft: DraftId,
        fields: &DraftFields,
        rights: &R,
        pace: &mut Pace,
        at: Instant,
    ) -> Result<DraftRecorded, DraftError> {
        check_text(fields)?;
        let Actor::Agent(name) = &who.actor else {
            return Err(Refusal::NotItsDraft.into());
        };
        let tx = self
            .db
            .transaction()
            .map_err(StoreError::sqlite("starting a draft's update"))?;
        let row = live(&tx, draft)?;
        let conversation = key_of(&tx, draft)?.map(ConversationId::from_key);
        rights.with(|rights| -> Result<(), GestureError> {
            rights.allow(GestureKind::UpdateDraft)?;
            agents_own(&row, &who.actor)?;
            refuse_apart(&tx, rights, &keys_of(conversation))?;
            pace.take(name, 1, at)?;
            Ok(())
        })?;
        write_fields(&tx, draft, fields, false)?;
        supersede(&tx, draft)?;
        let record = insert_draft_record(
            &tx,
            who,
            GestureKind::UpdateDraft,
            draft,
            None,
            Undoable::No,
        )?;
        tx.commit()
            .map_err(StoreError::sqlite("committing a draft's update"))?;
        let seq = self.apply(record)?;
        Ok(DraftRecorded { record, seq })
    }

    /// Supprimer: the user's only (an agent's record cannot hold it, by
    /// its kind's right). The draft ends here at once; its versions go to
    /// the server's Trash when the record is sent. Its waiting uploads are
    /// cancelled. Annuler brings it back (section 4).
    pub fn discard_draft<R: CurrentRights>(
        &mut self,
        who: &Who,
        draft: DraftId,
        rights: &R,
    ) -> Result<DraftRecorded, DraftError> {
        if let Actor::Agent(_) = who.actor {
            rights.with(|rights| rights.allow(GestureKind::DiscardDraft))?;
        }
        let tx = self
            .db
            .transaction()
            .map_err(StoreError::sqlite("starting a discard"))?;
        live(&tx, draft)?;
        let (record, local) = discard(&tx, who, draft)?;
        tx.commit()
            .map_err(StoreError::sqlite("committing a discard"))?;
        tracing::info!(draft = draft.0, record = record.0, local, "draft discarded");
        let seq = match local {
            true => last_seq(&self.db)?,
            false => self.apply(record)?,
        };
        Ok(DraftRecorded { record, seq })
    }

    /// "Tout couper" (section 13): the agents' records not yet sent are
    /// cancelled, and each agent's draft the user never edited is
    /// discarded as Supprimer does, `who`'s gesture: ended here, its
    /// versions on the server to its Trash once the record is sent,
    /// Annuler bringing it back. The user's edited ones stay his. One in
    /// `conflict` or gone elsewhere is left too: a version made elsewhere,
    /// perhaps by the user, is in it.
    pub fn cut_off_agents(&mut self, who: &Who) -> Result<CutOff, StoreError> {
        let err = StoreError::sqlite;
        let tx = self
            .db
            .transaction()
            .map_err(err("starting to cut agents off"))?;
        let cancelled = crate::journal::cancel_agents(&tx)?;
        let drafts: Vec<DraftId> = tx
            .prepare(
                "SELECT id FROM drafts
                 WHERE origin LIKE 'agent:%' AND edited_by_user = 0
                   AND state IN ('open', 'closed')
                 ORDER BY id",
            )
            .and_then(|mut s| s.query_map([], |r| r.get(0).map(DraftId))?.collect())
            .map_err(err("finding agents' drafts"))?;
        let mut discards = Vec::with_capacity(drafts.len());
        for draft in drafts {
            discards.push(discard(&tx, who, draft)?);
        }
        tx.commit().map_err(err("committing agents cut off"))?;
        for (record, local) in &discards {
            if !local {
                self.apply(*record)?;
            }
        }
        if !discards.is_empty() {
            tracing::info!(
                drafts = discards.len(),
                "agents cut off: their drafts discarded"
            );
        }
        Ok(CutOff {
            cancelled,
            discarded: discards.into_iter().map(|(record, _)| record).collect(),
        })
    }

    /// The composer opened or closed on the draft: `open` and `closed`
    /// only; a draft in another state keeps it. Closed empty, the draft
    /// ends here instead (section 4): a version of it on the server goes
    /// to the Trash, and opened again it is as it was, open and empty.
    pub fn set_draft_open(&mut self, draft: DraftId, open: bool) -> Result<i64, DraftError> {
        let tx = self
            .db
            .transaction()
            .map_err(StoreError::sqlite("starting a draft's opening"))?;
        set_open(&tx, draft, open)?;
        tx.commit()
            .map_err(StoreError::sqlite("committing a draft's opening"))?;
        Ok(last_seq(&self.db)?)
    }

    /// Every draft left open, closed as [`Store::set_draft_open`] closes
    /// one: for whoever knows that no composer is on any (the background
    /// process, as a store opens; section 4). How many.
    pub fn close_open_drafts(&mut self) -> Result<usize, DraftError> {
        let tx = self
            .db
            .transaction()
            .map_err(StoreError::sqlite("starting the open drafts' closing"))?;
        let open: Vec<i64> = tx
            .prepare("SELECT id FROM drafts WHERE state = 'open' ORDER BY id")
            .and_then(|mut s| s.query_map([], |r| r.get(0))?.collect())
            .map_err(StoreError::sqlite("reading the drafts left open"))?;
        for draft in &open {
            set_open(&tx, DraftId(*draft), false)?;
        }
        tx.commit()
            .map_err(StoreError::sqlite("committing the open drafts' closing"))?;
        Ok(open.len())
    }

    /// A file attached: its bytes copied into the store at once (rule 1),
    /// so the draft keeps it if the file moves or changes. The user's
    /// makes an agent's draft his; an agent attaches only to its own.
    pub fn attach(
        &mut self,
        by: &Actor,
        draft: DraftId,
        name: &str,
        mime_type: &str,
        bytes: &[u8],
    ) -> Result<DraftAttachmentId, DraftError> {
        self.attach_file(Some(by), draft, name, mime_type, bytes)
    }

    /// A file the draft opens with (a forward's): kept as [`Store::attach`]
    /// keeps one, but not the user's own: it leaves the draft empty.
    pub fn attach_opening(
        &mut self,
        draft: DraftId,
        name: &str,
        mime_type: &str,
        bytes: &[u8],
    ) -> Result<DraftAttachmentId, DraftError> {
        self.attach_file(None, draft, name, mime_type, bytes)
    }

    /// The file kept on the draft: `by`'s change, or the opening's own.
    fn attach_file(
        &mut self,
        by: Option<&Actor>,
        draft: DraftId,
        name: &str,
        mime_type: &str,
        bytes: &[u8],
    ) -> Result<DraftAttachmentId, DraftError> {
        let attaching = |db: &Connection| -> Result<(), DraftError> {
            let row = live(db, draft)?;
            if let Some(by @ Actor::Agent(_)) = by {
                agents_own(&row, by)?;
            }
            Ok(())
        };
        attaching(&self.db)?;
        let hash = self.write_draft_blob(bytes)?;
        let tx = self
            .db
            .transaction()
            .map_err(StoreError::sqlite("starting an attachment"))?;
        attaching(&tx)?;
        tx.execute(
            "INSERT INTO draft_attachments (draft, blob, name, type, size, position, opening)
             VALUES (?1, ?2, ?3, ?4, ?5,
                     (SELECT coalesce(max(position), -1) + 1 FROM draft_attachments
                      WHERE draft = ?1),
                     ?6)",
            params![
                draft.0,
                hash,
                name,
                mime_type,
                bytes.len() as i64,
                by.is_none()
            ],
        )
        .map_err(StoreError::sqlite("attaching a file"))?;
        let id = DraftAttachmentId(tx.last_insert_rowid());
        match by {
            Some(by) => changed(&tx, draft, by)?,
            None => add_draft_change(&tx, ChangeKind::Draft, draft, None)?,
        }
        tx.commit()
            .map_err(StoreError::sqlite("committing an attachment"))?;
        Ok(id)
    }

    /// A file taken off the draft; its bytes stay while a version holds
    /// them.
    pub fn detach(
        &mut self,
        by: &Actor,
        draft: DraftId,
        attachment: DraftAttachmentId,
    ) -> Result<i64, DraftError> {
        let tx = self
            .db
            .transaction()
            .map_err(StoreError::sqlite("starting a detachment"))?;
        let row = live(&tx, draft)?;
        if let Actor::Agent(_) = by {
            agents_own(&row, by)?;
        }
        let gone = tx
            .execute(
                "DELETE FROM draft_attachments WHERE id = ?1 AND draft = ?2",
                params![attachment.0, draft.0],
            )
            .map_err(StoreError::sqlite("detaching a file"))?;
        if gone == 0 {
            return Err(DraftError::NoSuchAttachment(attachment));
        }
        changed(&tx, draft, by)?;
        tx.commit()
            .map_err(StoreError::sqlite("committing a detachment"))?;
        Ok(last_seq(&self.db)?)
    }

    /// A version kept: built for an upload (its marker first, SYNC-14), or
    /// a successor taken from elsewhere. Its number.
    pub fn add_version(
        &mut self,
        draft: DraftId,
        version: &NewVersion<'_>,
    ) -> Result<u32, DraftError> {
        row(&self.db, draft)?;
        let hash = self.write_draft_blob(version.bytes)?;
        let tx = self
            .db
            .transaction()
            .map_err(StoreError::sqlite("starting a draft's version"))?;
        let number = insert_version(
            &tx,
            draft,
            &VersionRow {
                message_id: version.message_id,
                blob: &hash,
                size: version.bytes.len() as i64,
                words: i64::from(version.words),
                written: version.written,
                record: version.record,
                server: None,
            },
            "keeping a draft's version",
        )?;
        add_draft_change(&tx, ChangeKind::Draft, draft, version.record)?;
        tx.commit()
            .map_err(StoreError::sqlite("committing a draft's version"))?;
        Ok(number)
    }

    /// A version confirmed on the server: the draft's base now, the one
    /// before it replaced. Changes saved after the version was built still
    /// count as changed since.
    pub fn version_on_server(
        &mut self,
        draft: DraftId,
        number: u32,
        server: &Base,
    ) -> Result<i64, DraftError> {
        let err = StoreError::sqlite;
        let (gm, mailbox, validity, uid) = base_columns(Some(server));
        let tx = self
            .db
            .transaction()
            .map_err(err("starting a version's upload"))?;
        row(&tx, draft)?;
        let saved_at: i64 = tx
            .query_row(
                "SELECT saved_at FROM draft_versions WHERE draft = ?1 AND number = ?2",
                params![draft.0, number],
                |r| r.get(0),
            )
            .optional()
            .map_err(err("reading a draft's version"))?
            .ok_or(DraftError::NoSuchVersion { draft, number })?;
        tx.execute(
            "UPDATE draft_versions SET state = 'replaced'
             WHERE draft = ?1 AND number <> ?2 AND state = 'on_server'",
            params![draft.0, number],
        )
        .and_then(|_| {
            tx.execute(
                "UPDATE draft_versions SET state = 'on_server', gm_msgid = ?3, mailbox = ?4,
                                           uidvalidity = ?5, uid = ?6
                 WHERE draft = ?1 AND number = ?2",
                params![draft.0, number, gm, mailbox, validity, uid],
            )
        })
        .and_then(|_| {
            tx.execute(
                "UPDATE drafts SET base_gm_msgid = ?2, base_mailbox = ?3, base_uidvalidity = ?4,
                                   base_uid = ?5, changed_since_base = (saved_at > ?6),
                                   uploaded_at = ?7
                 WHERE id = ?1",
                params![draft.0, gm, mailbox, validity, uid, saved_at, now()],
            )
        })
        .map_err(err("keeping a draft's base"))?;
        add_draft_change(&tx, ChangeKind::Draft, draft, None)?;
        tx.commit().map_err(err("committing a version's upload"))?;
        Ok(last_seq(&self.db)?)
    }

    /// A version moved to the server's Trash: replaced, or discarded.
    pub fn version_trashed(&mut self, draft: DraftId, number: u32) -> Result<(), DraftError> {
        let tx = self
            .db
            .transaction()
            .map_err(StoreError::sqlite("starting a version's trashing"))?;
        tx.execute(
            "UPDATE draft_versions SET state = 'trashed' WHERE draft = ?1 AND number = ?2",
            params![draft.0, number],
        )
        .map_err(StoreError::sqlite("trashing a draft's version"))?;
        add_draft_change(&tx, ChangeKind::Draft, draft, None)?;
        tx.commit()
            .map_err(StoreError::sqlite("committing a version's trashing"))
            .map_err(DraftError::from)
    }

    pub fn draft(&self, draft: DraftId) -> Result<Option<Draft>, StoreError> {
        read::draft(&self.db, draft)
    }

    /// A blob of a draft or the outbox (a file attached, a version, the
    /// bytes to send), checked against its hash: `None` when missing or
    /// altered.
    pub fn draft_blob(&self, hash: &str) -> Result<Option<Vec<u8>>, StoreError> {
        let blobs = self.dir.join(BLOBS);
        match blob::read(&blobs, hash) {
            Ok(blob::Read::Good(raw)) => Ok(Some(raw)),
            Ok(blob::Read::Missing | blob::Read::Altered) => {
                tracing::warn!("a draft's blob is missing or altered");
                Ok(None)
            }
            Err(e) => Err(StoreError::io(
                "reading a draft's blob",
                blob::path_of(&blobs, hash),
                e,
            )),
        }
    }

    pub fn versions(&self, draft: DraftId) -> Result<Vec<DraftVersion>, StoreError> {
        read::versions(&self.db, draft)
    }

    /// Brouillons: ours not ended, and those written elsewhere, newest
    /// first.
    pub fn drafts(&self) -> Result<Vec<DraftRow>, StoreError> {
        read::drafts(&self.db, None)
    }

    pub fn conversation_drafts(
        &self,
        conversation: ConversationId,
    ) -> Result<Vec<DraftRow>, StoreError> {
        read::drafts(&self.db, Some(conversation))
    }

    /// The message a reply or a forward of `conversation` answers
    /// (writing.md, section 3): its newest not from the user (`mine` says
    /// which addresses are his), else its newest. Drafts are not mail.
    pub fn to_answer(
        &self,
        conversation: ConversationId,
        mine: impl Fn(&str) -> bool,
    ) -> Result<Option<LocalId>, StoreError> {
        let err = StoreError::sqlite("finding the message to answer");
        let ids: Vec<i64> = self
            .db
            .prepare_cached(
                "SELECT id FROM messages WHERE coalesce(thread, -id) = ?1 AND draft = 0
                 ORDER BY internal_date DESC, id DESC",
            )
            .and_then(|mut s| {
                s.query_map(params![conversation.key()], |r| r.get(0))?
                    .collect()
            })
            .map_err(err)?;
        let mut senders = self
            .db
            .prepare_cached("SELECT address FROM addresses WHERE message = ?1 AND role = 'from'")
            .map_err(StoreError::sqlite("reading a message's sender"))?;
        for id in &ids {
            let from: Vec<String> = senders
                .query_map(params![id], |r| r.get(0))
                .and_then(|rows| rows.collect())
                .map_err(StoreError::sqlite("reading a message's sender"))?;
            if !from.iter().all(|address| mine(address)) || from.is_empty() {
                return Ok(Some(LocalId(*id)));
            }
        }
        Ok(ids.first().map(|id| LocalId(*id)))
    }

    /// A message's bytes and its INTERNALDATE: what a reply or a forward
    /// starts from.
    pub fn original(&mut self, id: LocalId) -> Result<(Vec<u8>, i64), ReadError> {
        let raw = self.read_raw(id)?;
        let internal_date = self
            .db
            .query_row(
                "SELECT internal_date FROM messages WHERE id = ?1",
                params![id.0],
                |r| r.get(0),
            )
            .map_err(StoreError::sqlite("reading a message's date"))?;
        Ok((raw, internal_date))
    }

    /// The drafts, then the outbox's entries, the change feed names after
    /// `after`, each once, in the order of its first change there: the
    /// link's `draft` and `outbox` events.
    pub fn drafts_and_entries_changed_since(
        &self,
        after: i64,
    ) -> Result<(Vec<DraftId>, Vec<OutboxId>), StoreError> {
        let err = StoreError::sqlite("reading the drafts changed");
        let drafts = self
            .db
            .prepare_cached(
                "SELECT draft FROM changes WHERE seq > ?1 AND draft IS NOT NULL
                 GROUP BY draft ORDER BY min(seq)",
            )
            .and_then(|mut s| {
                s.query_map(params![after], |r| Ok(DraftId(r.get(0)?)))?
                    .collect()
            })
            .map_err(err)?;
        let entries = self
            .db
            .prepare_cached(
                "SELECT outbox FROM changes WHERE seq > ?1 AND outbox IS NOT NULL
                 GROUP BY outbox ORDER BY min(seq)",
            )
            .and_then(|mut s| {
                s.query_map(params![after], |r| Ok(OutboxId(r.get(0)?)))?
                    .collect()
            })
            .map_err(StoreError::sqlite("reading the outbox's entries changed"))?;
        Ok((drafts, entries))
    }
}

/// Writes the draft's fields when they differ; whether they did. The
/// user's change makes an agent's draft his.
fn write_fields(
    tx: &Transaction<'_>,
    draft: DraftId,
    fields: &DraftFields,
    by_user: bool,
) -> Result<bool, StoreError> {
    let changed = tx
        .execute(
            "UPDATE drafts
             SET to_list = ?2, cc_list = ?3, bcc_list = ?4, subject = ?5, text = ?6,
                 saved_at = ?7, changed_since_base = 1,
                 edited_by_user = edited_by_user OR (?8 AND origin LIKE 'agent:%'),
                 signed = ?9, formats = ?10
             WHERE id = ?1
               AND (to_list IS NOT ?2 OR cc_list IS NOT ?3 OR bcc_list IS NOT ?4
                    OR subject IS NOT ?5 OR text IS NOT ?6 OR signed IS NOT ?9
                    OR formats IS NOT ?10)",
            params![
                draft.0,
                json(&fields.to)?,
                json(&fields.cc)?,
                json(&fields.bcc)?,
                fields.subject,
                fields.text,
                now(),
                by_user,
                fields.signed,
                fields.formats,
            ],
        )
        .map_err(StoreError::sqlite("saving a draft"))?;
    Ok(changed > 0)
}

/// The draft's From, when another: `true` when it changed.
fn write_from(
    tx: &Transaction<'_>,
    draft: DraftId,
    from: &Person,
    signed: bool,
) -> Result<bool, StoreError> {
    let changed = tx
        .execute(
            "UPDATE drafts
             SET from_name = ?2, from_address = ?3, signed = ?5, saved_at = ?4,
                 changed_since_base = 1
             WHERE id = ?1
               AND (from_name IS NOT ?2 OR from_address IS NOT ?3 OR signed IS NOT ?5)",
            params![draft.0, from.name, from.address, now(), signed],
        )
        .map_err(StoreError::sqlite("saving a draft's From"))?;
    Ok(changed > 0)
}

/// An attachment added or removed: the draft changed, by `by`.
fn changed(tx: &Transaction<'_>, draft: DraftId, by: &Actor) -> Result<(), StoreError> {
    tx.execute(
        "UPDATE drafts SET saved_at = ?2, changed_since_base = 1,
                           edited_by_user = edited_by_user OR (?3 AND origin LIKE 'agent:%')
         WHERE id = ?1",
        params![draft.0, now(), *by == Actor::User],
    )
    .map_err(StoreError::sqlite("saving a draft"))?;
    add_draft_change(tx, ChangeKind::Draft, draft, None)
}

/// The draft is the user's to keep, whatever it holds: he asked to send it
/// or to discard it. Brought back, it no longer ends when its composer
/// closes on it empty.
pub(super) fn stays(tx: &Transaction<'_>, draft: DraftId) -> Result<(), StoreError> {
    tx.execute(
        "UPDATE drafts SET at_close = ?2 WHERE id = ?1",
        params![draft.0, AtClose::Stays.as_str()],
    )
    .map(|_| ())
    .map_err(StoreError::sqlite("keeping a draft"))
}

/// Whether something of the draft is in the server's Drafts, or may yet
/// be: a version there, an upload on its way that may still land, or one
/// that went unanswered and may have left its copy (#236).
fn may_be_on_server(db: &Connection, draft: DraftId) -> Result<bool, StoreError> {
    Ok(on_server(db, draft)? || upload_out(db, draft)? || copy_unknown(db, draft)?)
}

/// Whether any of the draft is on the server: a base, or a version there.
fn on_server(db: &Connection, draft: DraftId) -> Result<bool, StoreError> {
    db.query_row(
        "SELECT EXISTS (SELECT 1 FROM drafts
                        WHERE id = ?1 AND (base_gm_msgid IS NOT NULL OR base_uid IS NOT NULL))
             OR EXISTS (SELECT 1 FROM draft_versions WHERE draft = ?1 AND state = 'on_server')",
        params![draft.0],
        |r| r.get(0),
    )
    .map_err(StoreError::sqlite("reading where a draft is"))
}

/// A version's row, as [`insert_version`] writes it.
struct VersionRow<'a> {
    /// Its upload marker (SYNC-14): written without angle brackets.
    message_id: &'a str,
    blob: &'a str,
    size: i64,
    words: i64,
    written: Written,
    record: Option<RecordId>,
    /// Where it is, for a version taken from the server; `None` keeps it
    /// `local`.
    server: Option<OnServer<'a>>,
}

/// A version taken from the server: where it is, its thread, its fields.
struct OnServer<'a> {
    at: &'a Base,
    thread: Option<u64>,
    /// [`DraftFields`] as JSON.
    fields: String,
}

/// The one insert of a draft's version, numbered after the draft's last.
/// Its number.
fn insert_version(
    tx: &Transaction<'_>,
    draft: DraftId,
    row: &VersionRow<'_>,
    doing: &'static str,
) -> Result<u32, StoreError> {
    let server = row.server.as_ref();
    let (gm, mailbox, validity, uid) = base_columns(server.map(|s| s.at));
    let state = match server {
        Some(_) => "on_server",
        None => "local",
    };
    tx.query_row(
        "INSERT INTO draft_versions (draft, number, message_id, blob, size, saved_at, words,
                                     written, gm_msgid, mailbox, uidvalidity, uid, state,
                                     record, gm_thrid, fields)
         VALUES (?1, (SELECT coalesce(max(number), 0) + 1 FROM draft_versions WHERE draft = ?1),
                 ?2, ?3, ?4, ?5, ?6, ?7, ?8, ?9, ?10, ?11, ?12, ?13, ?14, ?15)
         RETURNING number",
        params![
            draft.0,
            row.message_id.trim_matches(['<', '>', ' ']),
            row.blob,
            row.size,
            now(),
            row.words,
            row.written.as_str(),
            gm,
            mailbox,
            validity,
            uid,
            state,
            row.record.map(|r| r.0),
            server.and_then(|s| s.thread).map(|t| t as i64),
            server.map(|s| s.fields.as_str()),
        ],
        |r| r.get(0),
    )
    .map_err(StoreError::sqlite(doing))
}

/// A base or a version's server identity in its columns.
fn base_columns(base: Option<&Base>) -> (Option<i64>, Option<String>, Option<i64>, Option<i64>) {
    match base {
        None => (None, None, None, None),
        Some(Base::Gmail(gm)) => (Some(gm.0 as i64), None, None, None),
        Some(Base::Place(at)) => (
            None,
            Some(at.mailbox.clone()),
            Some(i64::from(at.validity.0.get())),
            Some(i64::from(at.uid.get())),
        ),
    }
}

/// A draft's record cancelled before it was sent ([`cancel`], "Tout
/// couper"): an agent's draft never uploaded is removed, unless the user
/// made it his; a discard brings its draft back.
pub(crate) fn cancelled(
    tx: &Transaction<'_>,
    record: RecordId,
    draft: DraftId,
) -> Result<(), StoreError> {
    let kind: String = tx
        .query_row(
            "SELECT kind FROM journal WHERE id = ?1",
            params![record.0],
            |r| r.get(0),
        )
        .map_err(StoreError::sqlite("reading a cancelled record"))?;
    match GestureKind::from_name(&kind) {
        Some(GestureKind::CreateDraft) => {
            tx.execute(
                "UPDATE drafts SET state = 'discarded'
                 WHERE id = ?1 AND edited_by_user = 0
                   AND state IN ('open', 'closed', 'conflict', 'gone_elsewhere')",
                params![draft.0],
            )
            .map_err(StoreError::sqlite("ending an agent's draft"))?;
        }
        Some(GestureKind::DiscardDraft) => back(tx, draft, false)?,
        _ => {}
    }
    add_draft_change(tx, ChangeKind::Cancelled, draft, Some(record))
}

/// What "Tout couper" did in an account: the agents' records cancelled,
/// and the discards of their drafts.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct CutOff {
    pub cancelled: Vec<RecordId>,
    pub discarded: Vec<RecordId>,
}

/// Supprimer's steps in `tx`, on a live draft: its waiting uploads
/// cancelled, the draft ended here, a `discard_draft` record, and whether
/// that record is already done.
fn discard(
    tx: &Transaction<'_>,
    who: &Who,
    draft: DraftId,
) -> Result<(RecordId, bool), StoreError> {
    supersede(tx, draft)?;
    // Annuler brings back a draft that stays.
    stays(tx, draft)?;
    set_draft_state(tx, draft, DraftState::Discarded)?;
    let record = insert_draft_record(
        tx,
        who,
        GestureKind::DiscardDraft,
        draft,
        None,
        Undoable::Yes,
    )?;
    // A draft never on the server has nothing to move to its Trash: its
    // record is done at once, so it never waits, nor holds back the records
    // after it (#112). Annuler still brings the draft back. Else the
    // record waits, for the sender to look.
    let local = !may_be_on_server(tx, draft)?;
    if local {
        set_state(tx, record, RecordState::Done)?;
        add_draft_change(tx, ChangeKind::Draft, draft, Some(record))?;
    }
    Ok((record, local))
}

/// Whether one of the draft's uploads is being sent.
fn upload_out(db: &Connection, draft: DraftId) -> Result<bool, StoreError> {
    db.query_row(
        "SELECT EXISTS (SELECT 1 FROM journal
                        WHERE kind IN ('save_draft', 'create_draft', 'update_draft')
                          AND state IN ('sending', 'checking')
                          AND json_extract(args, '$.draft') = ?1)",
        params![draft.0],
        |r| r.get(0),
    )
    .map_err(StoreError::sqlite("reading a draft's uploads"))
}

/// Whether a copy of the draft may be in Drafts unknown to the store: a
/// version built here that the server never confirmed, though its upload
/// went (an `APPEND` whose answer was lost, its record ended since; #236).
/// One whose upload was cancelled before it went left nothing there.
fn copy_unknown(db: &Connection, draft: DraftId) -> Result<bool, StoreError> {
    db.query_row(
        "SELECT EXISTS (SELECT 1 FROM draft_versions v JOIN journal j ON j.id = v.record
                        WHERE v.draft = ?1 AND v.written = 'here' AND v.state = 'local'
                          AND j.state IN ('sending', 'checking', 'done', 'refused'))",
        params![draft.0],
        |r| r.get(0),
    )
    .map_err(StoreError::sqlite("reading a draft's unconfirmed uploads"))
}

/// The composer opened or closed on the draft, in `tx`: between `open` and
/// `closed` only, and a draft closed empty ends here (section 4).
fn set_open(tx: &Transaction<'_>, draft: DraftId, open: bool) -> Result<(), DraftError> {
    row(tx, draft)?;
    if !open && end_empty(tx, draft)? {
        return Ok(());
    }
    let (from, to) = match open {
        true => (DraftState::Closed, DraftState::Open),
        false => (DraftState::Open, DraftState::Closed),
    };
    let moved = tx
        .execute(
            "UPDATE drafts SET state = ?3 WHERE id = ?1 AND state = ?2",
            params![draft.0, from.as_str(), to.as_str()],
        )
        .map_err(StoreError::sqlite("opening a draft"))?;
    if moved > 0 {
        add_draft_change(tx, ChangeKind::Draft, draft, None)?;
    }
    if open {
        revive(tx, draft)?;
    }
    Ok(())
}

/// The composer closed on an open draft that is empty: it ends here, and
/// whether it did. Its uploads still waiting are cancelled. A version of
/// it in the server's Drafts, or one that may be, goes to the Trash as a
/// discarded draft's does: a `discard_draft` of the user's, waiting at
/// once. Not undoable: he did not ask it, and the composer still on the
/// draft brings it back ([`revive`]).
fn end_empty(tx: &Transaction<'_>, draft: DraftId) -> Result<bool, StoreError> {
    let ended = tx
        .execute(
            &format!(
                "UPDATE drafts SET state = 'discarded', at_close = ?2
                 WHERE id = ?1 AND state = 'open' AND {EMPTY}"
            ),
            params![draft.0, AtClose::Ended.as_str()],
        )
        .map_err(StoreError::sqlite("ending an empty draft"))?;
    if ended == 0 {
        return Ok(false);
    }
    supersede(tx, draft)?;
    let record = match may_be_on_server(tx, draft)? {
        true => {
            let record = insert_draft_record(
                tx,
                &Who::user(),
                GestureKind::DiscardDraft,
                draft,
                None,
                Undoable::No,
            )?;
            set_state(tx, record, RecordState::Waiting)?;
            Some(record)
        }
        false => None,
    };
    add_draft_change(tx, ChangeKind::Draft, draft, record)?;
    tracing::info!(
        draft = draft.0,
        record = record.map(|r| r.0),
        "an empty draft ended as its composer closed"
    );
    Ok(true)
}

/// A draft that ended because its composer closed on it empty, open again
/// as it was. The record that takes its versions to the Trash is cancelled
/// while it waits: they stay the draft's. Gone or on their way there, the
/// draft has no base, and its next upload is a new draft.
fn revive(tx: &Transaction<'_>, draft: DraftId) -> Result<(), StoreError> {
    let back = tx
        .execute(
            "UPDATE drafts SET state = 'open', at_close = ?2
             WHERE id = ?1 AND state = 'discarded' AND at_close = ?3",
            params![
                draft.0,
                AtClose::EndsEmpty.as_str(),
                AtClose::Ended.as_str()
            ],
        )
        .map_err(StoreError::sqlite("opening an ended draft again"))?;
    if back == 0 {
        return Ok(());
    }
    let closing: Option<(i64, String)> = tx
        .query_row(
            "SELECT id, state FROM journal
             WHERE kind = 'discard_draft' AND json_extract(args, '$.draft') = ?1
             ORDER BY id DESC LIMIT 1",
            params![draft.0],
            |r| Ok((r.get(0)?, r.get(1)?)),
        )
        .optional()
        .map_err(StoreError::sqlite("reading an ended draft's record"))?;
    match closing.map(|(id, state)| (RecordId(id), RecordState::parse(&state))) {
        Some((id, Some(RecordState::Recorded | RecordState::Waiting))) => cancel(tx, id)?,
        Some((_, Some(RecordState::Sending | RecordState::Checking | RecordState::Done))) => {
            server::base_to(tx, draft, None, true)?;
        }
        // None, or one that took nothing to the Trash: an earlier discard
        // refused, cancelled or undone.
        _ => {}
    }
    add_draft_change(tx, ChangeKind::Draft, draft, None)
}

/// The draft ends here: discarded, its uploads still waiting cancelled.
fn end(tx: &Transaction<'_>, draft: DraftId) -> Result<(), StoreError> {
    supersede(tx, draft)?;
    tx.execute(
        "UPDATE drafts SET state = 'discarded'
         WHERE id = ?1 AND state IN ('open', 'closed', 'conflict', 'gone_elsewhere')",
        params![draft.0],
    )
    .map(|_| ())
    .map_err(StoreError::sqlite("ending a draft"))
}

/// A discarded draft back in Brouillons. Its versions went to the Trash
/// when `uploaded_again`: it has no base, and its next upload is a new
/// draft (section 4, "Discarding").
fn back(tx: &Transaction<'_>, draft: DraftId, uploaded_again: bool) -> Result<(), StoreError> {
    let base = if uploaded_again {
        ", base_gm_msgid = NULL, base_mailbox = NULL, base_uidvalidity = NULL,
           base_uid = NULL, changed_since_base = 1"
    } else {
        ""
    };
    tx.execute(
        &format!("UPDATE drafts SET state = 'closed'{base} WHERE id = ?1 AND state = 'discarded'"),
        params![draft.0],
    )
    .map(|_| ())
    .map_err(StoreError::sqlite("bringing a draft back"))
}

/// Annuler on a draft's record (sections 4 and 7): waiting, it is
/// cancelled ([`cancelled`] does the rest); sent or on its way, a new
/// record undoes it: an agent's draft is discarded (the user's discard,
/// through Supprimer's path), a discard is undone by uploading the draft
/// again as a new one. Committed here; the new record is the caller's to
/// show.
pub(crate) fn undo(
    tx: Transaction<'_>,
    who: &Who,
    record: &Record,
) -> Result<(UndoneHow, Option<RecordId>), StoreError> {
    let draft = record.draft.ok_or_else(|| StoreError::Corrupt {
        doing: "undoing a draft's record",
        what: format!("record {} names no draft", record.id.0),
    })?;
    let err = StoreError::sqlite;
    let (how, new) = match record.state {
        RecordState::Recorded | RecordState::Waiting => {
            cancel(&tx, record.id)?;
            // The user's Annuler removes the agent's draft, his edits or
            // not: what he asked.
            if record.kind == GestureKind::CreateDraft {
                end(&tx, draft)?;
            }
            (UndoneHow::Cancelled, None)
        }
        // Nothing of it reached the server.
        RecordState::Refused => {
            set_state(&tx, record.id, RecordState::Undone)?;
            match record.kind {
                GestureKind::CreateDraft => end(&tx, draft)?,
                _ => back(&tx, draft, false)?,
            }
            add_draft_change(&tx, ChangeKind::Settled, draft, Some(record.id))?;
            (UndoneHow::AlreadyAsBefore, None)
        }
        // A discard of a draft never on the server: done here at once,
        // nothing of it reached the server. Undone, it is cancelled.
        RecordState::Done
            if record.kind == GestureKind::DiscardDraft && !on_server(&tx, draft)? =>
        {
            set_state(&tx, record.id, RecordState::Cancelled)?;
            cancelled(&tx, record.id, draft)?;
            (UndoneHow::Cancelled, None)
        }
        state => {
            let inverse = match record.kind {
                GestureKind::CreateDraft => {
                    end(&tx, draft)?;
                    GestureKind::DiscardDraft
                }
                _ => {
                    back(&tx, draft, true)?;
                    GestureKind::SaveDraft
                }
            };
            // One out ends `undone` once the server answered it.
            if !matches!(state, RecordState::Sending | RecordState::Checking) {
                set_state(&tx, record.id, RecordState::Undone)?;
            }
            let new =
                insert_draft_record(&tx, who, inverse, draft, Some(record.id), Undoable::Yes)?;
            (UndoneHow::Reversed(new), Some(new))
        }
    };
    tx.commit().map_err(err("committing a draft's undo"))?;
    Ok((how, new))
}
