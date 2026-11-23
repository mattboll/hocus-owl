//! What the store keeps of set apart (search-mcp.md, sections 7 and 8):
//! each message's verdict with the rules' version that gave it, each
//! conversation's state (`apart_conversations`, kept by migration 0005's
//! triggers), the conversations set apart by hand, and what the rescan
//! asks. The check itself is `owl-apart`'s, run by the caller; the store
//! commits its verdict with the index entry it covers.

use owl_types::apart::UNCHECKED;
use owl_types::{ConversationId, LocalId, ThreadId};
use rusqlite::{OptionalExtension, Transaction, params};

use crate::error::StoreError;
use crate::rescan::{Pass, RescanAt, RescanPage, walk};
use crate::store::{NewMessage, Store, index, now, snippet};

/// A message's set-apart verdict as the store keeps it: owl-apart's
/// reasons as bits, and the version of the rules that gave them. The
/// default, version 0, was never checked: agents see it as unsure until it
/// is.
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq)]
pub struct Apart {
    pub reasons: u8,
    pub version: u32,
}

/// Every conversation's state worked out again from what its messages
/// give (migration 0005's view), and carried on them.
const REBUILD: &str = "
    DELETE FROM apart_conversations;
    INSERT INTO apart_conversations (conversation, reasons)
    SELECT c, r FROM (
        SELECT c, max(g & 1) | max(g & 2) | max(g & 4) | max(g & 8) | max(g & 16) AS r
        FROM apart_gives GROUP BY c)
    WHERE r <> 0;
    UPDATE messages SET conversation_apart = coalesce((
        SELECT reasons FROM apart_conversations
        WHERE conversation = coalesce(messages.thread, -messages.id)), 0)
    WHERE conversation_apart <> coalesce((
        SELECT reasons FROM apart_conversations
        WHERE conversation = coalesce(messages.thread, -messages.id)), 0);";

/// What setting a conversation apart by hand did.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum ByHand {
    Done,
    NoSuchConversation,
    /// Off Gmail, none of its messages has a Message-ID: nothing would
    /// keep new messages apart with it.
    NoIdentity,
}

/// A conversation's stable identity (search-mcp.md, section 7).
enum Identity {
    Gmail(i64),
    Root(String),
}

/// What names a conversation for set apart by hand.
enum Named {
    NoSuch,
    /// There, with nothing stable to name it by.
    Nameless,
    By(Identity),
}

/// The identity of `conversation`: Gmail's conversation id, else the
/// Message-ID of its oldest message that has one.
fn identity(tx: &Transaction<'_>, conversation: ConversationId) -> Result<Named, StoreError> {
    let err = StoreError::sqlite;
    match conversation {
        ConversationId::Thread(ThreadId(t)) => {
            let gm: Option<Option<i64>> = tx
                .query_row(
                    "SELECT gm_thrid FROM threads WHERE id = ?1",
                    params![t],
                    |r| r.get(0),
                )
                .optional()
                .map_err(err("reading a conversation"))?;
            let root = || {
                tx.query_row(
                    "SELECT message_id FROM messages
                     WHERE thread = ?1 AND message_id IS NOT NULL
                     ORDER BY internal_date, id LIMIT 1",
                    params![t],
                    |r| r.get(0),
                )
                .optional()
                .map_err(err("reading a conversation's root"))
            };
            Ok(match gm {
                None => Named::NoSuch,
                Some(Some(gm)) => Named::By(Identity::Gmail(gm)),
                Some(None) => root()?.map_or(Named::Nameless, |r| Named::By(Identity::Root(r))),
            })
        }
        ConversationId::Message(LocalId(id)) => {
            let row: Option<(Option<i64>, Option<String>)> = tx
                .query_row(
                    "SELECT gm_thrid, message_id FROM messages WHERE id = ?1 AND thread IS NULL",
                    params![id],
                    |r| Ok((r.get(0)?, r.get(1)?)),
                )
                .optional()
                .map_err(err("reading a message"))?;
            Ok(match row {
                None => Named::NoSuch,
                Some((Some(gm), _)) => Named::By(Identity::Gmail(gm)),
                Some((None, Some(root))) => Named::By(Identity::Root(root)),
                Some((None, None)) => Named::Nameless,
            })
        }
    }
}

/// A stable identity as the tables keyed by it hold it, in two columns:
/// `gm_thrid`, `root`; one of them set.
pub(crate) type Columns = (Option<i64>, Option<String>);

impl Identity {
    fn columns(self) -> Columns {
        match self {
            Identity::Gmail(gm) => (Some(gm), None),
            Identity::Root(root) => (None, Some(root)),
        }
    }
}

/// A conversation's stable identity, in its columns. `None` when it has
/// none, or is not there.
pub(crate) fn stable_identity(
    tx: &Transaction<'_>,
    conversation: ConversationId,
) -> Result<Option<Columns>, StoreError> {
    Ok(match identity(tx, conversation)? {
        Named::By(identity) => Some(identity.columns()),
        Named::NoSuch | Named::Nameless => None,
    })
}

impl Store {
    /// The rules' version the store's verdicts are held to.
    pub fn apart_version(&self) -> Result<u32, StoreError> {
        self.db
            .query_row("SELECT apart_version FROM meta WHERE id = 1", [], |r| {
                r.get(0)
            })
            .map_err(StoreError::sqlite("reading the rules' version"))
    }

    /// Holds the verdicts to the rules' `version` (the program's): when it
    /// changes, every message checked under another is unsure until the
    /// rescan checks it again, from this commit on. Whether it changed.
    pub fn set_apart_version(&mut self, version: u32) -> Result<bool, StoreError> {
        let err = StoreError::sqlite;
        let tx = self
            .db
            .transaction()
            .map_err(err("starting the rules' version"))?;
        let changed = tx
            .execute(
                "UPDATE meta SET apart_version = ?1 WHERE id = 1 AND apart_version <> ?1",
                params![version],
            )
            .map_err(err("recording the rules' version"))?
            > 0;
        if changed {
            tx.execute_batch(REBUILD)
                .map_err(err("setting apart what the new rules must check"))?;
            tracing::info!(version, "set-apart rules changed: their rescan is due");
        }
        tx.commit().map_err(err("committing the rules' version"))?;
        Ok(changed)
    }

    /// Whether a message was never checked, or under other rules: the
    /// rescan has work. Cheap: conversations, not messages.
    pub fn unchecked_left(&self) -> Result<bool, StoreError> {
        self.db
            .query_row(
                "SELECT EXISTS (SELECT 1 FROM apart_conversations WHERE reasons & ?1 <> 0)",
                params![UNCHECKED],
                |r| r.get(0),
            )
            .map_err(StoreError::sqlite("looking for unchecked messages"))
    }

    /// The rescan's next step: of the `scan` messages after `after`, newest
    /// first, at most `limit` not checked under the store's rules. Bounded
    /// either way, so the writer never holds long.
    pub fn to_recheck(
        &self,
        after: Option<RescanAt>,
        scan: u32,
        limit: usize,
    ) -> Result<RescanPage, StoreError> {
        let version = self.apart_version()?;
        walk(&self.db, Pass::Apart, version, after, scan, limit)
    }

    /// Holds the index to the program's way of deciding visible text
    /// (`owl_mime::VISIBLE_VERSION`): when it changes, every whole message
    /// is unchecked from this commit on, and the set-apart rescan reads it
    /// again from its blob, its index entry worked out again with its
    /// verdict (copy.md section 8). Whether it changed.
    pub fn set_visible_version(&mut self, version: i64) -> Result<bool, StoreError> {
        let err = StoreError::sqlite;
        let tx = self
            .db
            .transaction()
            .map_err(err("starting the visible text's version"))?;
        let changed = tx
            .execute(
                "UPDATE meta SET visible_version = ?1 WHERE id = 1 AND visible_version <> ?1",
                params![version],
            )
            .map_err(err("recording the visible text's version"))?
            > 0;
        if changed {
            // Migration 0005's triggers set their conversations apart.
            tx.execute(
                "UPDATE messages SET apart_version = 0
                 WHERE content = 'full' AND apart_version <> 0",
                [],
            )
            .map_err(err("setting apart what the new visible text must check"))?;
            tracing::info!(version, "visible text's method changed: its rescan is due");
        }
        tx.commit()
            .map_err(err("committing the visible text's version"))?;
        Ok(changed)
    }

    /// A message checked again by the rescan: its verdict, and, when it is
    /// whole, what its blob gives now: its index entry, snippet and hidden
    /// characters, worked out again in the verdict's transaction (a new
    /// way of deciding visible text, or a message stored before the
    /// snippets). Its attachments' texts were never checked under these
    /// rules: they leave the index and wait for the worker again, checked
    /// as they come back.
    pub fn rechecked(
        &mut self,
        id: LocalId,
        apart: Apart,
        whole: Option<&NewMessage<'_>>,
    ) -> Result<(), StoreError> {
        let err = StoreError::sqlite;
        let tx = self
            .db
            .transaction()
            .map_err(err("starting a message's check"))?;
        tx.execute(
            "UPDATE messages SET apart = ?2, apart_version = ?3 WHERE id = ?1",
            params![id.0, apart.reasons, apart.version],
        )
        .map_err(err("keeping a message's verdict"))?;
        if let Some(m) = whole {
            tx.execute(
                "UPDATE messages SET snippet = coalesce(?2, snippet), hidden_chars = ?3
                 WHERE id = ?1",
                params![id.0, snippet(m), m.hidden_chars as i64],
            )
            .map_err(err("keeping a message's snippet"))?;
            tx.execute("DELETE FROM fts_messages WHERE rowid = ?1", params![id.0])
                .map_err(err("unindexing a message checked again"))?;
            index(&tx, id.0, m)?;
        }
        tx.execute(
            "DELETE FROM fts_attachments WHERE rowid IN
                (SELECT id FROM attachments WHERE message = ?1 AND text_status = 'text')",
            params![id.0],
        )
        .and_then(|_| {
            tx.execute(
                "UPDATE attachments SET text_status = 'pending'
                 WHERE message = ?1 AND text_status = 'text'",
                params![id.0],
            )
        })
        .map_err(err("reading a message's attachments again"))?;
        tx.commit().map_err(err("committing a message's check"))
    }

    /// Reasons found in a message after it was stored: its text, checked
    /// again on its way to an agent, tripped a rule (search-mcp.md,
    /// section 7). Its conversation is set apart there and then.
    pub fn add_apart(&mut self, id: LocalId, reasons: u8) -> Result<(), StoreError> {
        let err = StoreError::sqlite;
        let tx = self
            .db
            .transaction()
            .map_err(err("starting to set a message apart"))?;
        let changed = tx
            .execute(
                "UPDATE messages SET apart = apart | ?2 WHERE id = ?1 AND ?2 & ~apart <> 0",
                params![id.0, reasons],
            )
            .map_err(err("setting a message apart"))?;
        if changed > 0 {
            tx.execute(
                "INSERT INTO changes (what, message) VALUES ('apart', ?1)",
                params![id.0],
            )
            .map_err(err("recording a change"))?;
        }
        tx.commit().map_err(err("committing a message set apart"))
    }

    /// Sets a conversation apart by hand, or no longer: kept by its stable
    /// identity (Gmail's conversation id, else its first message's
    /// Message-ID), so the messages that join it later are apart with it.
    /// Local only: nothing changes on the server.
    pub fn set_apart_by_hand(
        &mut self,
        conversation: ConversationId,
        on: bool,
    ) -> Result<ByHand, StoreError> {
        let err = StoreError::sqlite;
        let tx = self
            .db
            .transaction()
            .map_err(err("starting to set a conversation apart"))?;
        let (gm, root) = match identity(&tx, conversation)? {
            Named::NoSuch => return Ok(ByHand::NoSuchConversation),
            Named::Nameless => return Ok(ByHand::NoIdentity),
            Named::By(identity) => identity.columns(),
        };
        let (thread, lone) = match conversation {
            ConversationId::Thread(t) => (Some(t.0), None),
            ConversationId::Message(id) => (None, Some(id.0)),
        };
        // Migration 0005's triggers carry the change to its messages.
        if on {
            tx.execute(
                "INSERT OR IGNORE INTO apart_by_hand (gm_thrid, root, since) VALUES (?1, ?2, ?3)",
                params![gm, root, now()],
            )
            .map_err(err("setting a conversation apart"))?;
        } else {
            // Every row naming one of its messages: a root kept before
            // older mail joined it included.
            tx.execute(
                "DELETE FROM apart_by_hand WHERE gm_thrid = ?1 OR root = ?2
                    OR root IN (SELECT message_id FROM messages
                                WHERE (thread = ?3 OR id = ?4) AND message_id IS NOT NULL)",
                params![gm, root, thread, lone],
            )
            .map_err(err("bringing a conversation back"))?;
        }
        tx.execute(
            "INSERT INTO changes (what, message)
             SELECT 'apart', id FROM messages WHERE thread = ?1 OR (thread IS NULL AND id = ?2)",
            params![thread, lone],
        )
        .map_err(err("recording a change"))?;
        tx.commit()
            .map_err(err("committing a conversation set apart"))?;
        Ok(ByHand::Done)
    }
}
