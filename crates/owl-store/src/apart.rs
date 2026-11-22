//! What the store keeps of set apart (search-mcp.md, sections 7 and 8):
//! each message's verdict with the rules' version that gave it, each
//! conversation's state (`apart_conversations`, kept by migration 0005's
//! triggers), the conversations set apart by hand, and what the rescan
//! asks. The check itself is `owl-apart`'s, run by the caller; the store
//! commits its verdict with the index entry it covers.

use owl_types::LocalId;
use rusqlite::{OptionalExtension, params};

use crate::error::StoreError;
use crate::query::ConversationId;
use crate::store::{Store, now};
use crate::threads::ThreadId;

/// A message's set-apart verdict as the store keeps it: owl-apart's
/// reasons as bits, and the version of the rules that gave them. The
/// default, version 0, was never checked: agents see it as unsure until it
/// is.
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq)]
pub struct Apart {
    pub reasons: u8,
    pub version: u32,
}

/// In a conversation's state only: one of its messages was never checked,
/// or under other rules than the store's.
pub(crate) const UNCHECKED: u8 = 8;
/// In a conversation's state only: the user set it apart by hand.
pub(crate) const BY_HAND: u8 = 16;

/// Every conversation's state worked out again from its messages, and
/// carried on them (migration 0005's, for the whole store).
const REBUILD: &str = "
    DELETE FROM apart_conversations;
    INSERT INTO apart_conversations (conversation, reasons)
    SELECT c, r FROM (
        SELECT c, max(g & 1) | max(g & 2) | max(g & 4) | max(g & 8) | max(g & 16) AS r
        FROM (
            SELECT coalesce(m.thread, -m.id) AS c,
                   (m.apart & 7)
                   | CASE WHEN m.apart_version = 0
                            OR m.apart_version <> (SELECT apart_version FROM meta WHERE id = 1)
                          THEN 8 ELSE 0 END
                   | CASE WHEN m.gm_thrid IN (SELECT gm_thrid FROM apart_by_hand)
                            OR m.message_id IN (SELECT root FROM apart_by_hand)
                          THEN 16 ELSE 0 END AS g
            FROM messages m)
        GROUP BY c)
    WHERE r <> 0;
    UPDATE messages SET conversation_apart = coalesce((
        SELECT reasons FROM apart_conversations
        WHERE conversation = coalesce(messages.thread, -messages.id)), 0)
    WHERE conversation_apart <> coalesce((
        SELECT reasons FROM apart_conversations
        WHERE conversation = coalesce(messages.thread, -messages.id)), 0);";

/// Where the rescan is, newest first: the last message it looked at.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct RescanAt {
    pub internal_date: i64,
    pub id: LocalId,
}

/// A message to check again.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct ToRecheck {
    pub id: LocalId,
    pub internal_date: i64,
    /// Only its headers are here: its subject is what there is to check.
    pub headers_only: bool,
    pub subject: String,
}

/// One step of the rescan.
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct RescanPage {
    pub to_check: Vec<ToRecheck>,
    /// Where the next step starts; `None` once the oldest was looked at.
    pub next: Option<RescanAt>,
}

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
        let (date, id) = after.map_or((i64::MAX, i64::MAX), |a| (a.internal_date, a.id.0));
        let mut statement = self
            .db
            .prepare_cached(
                "SELECT id, internal_date, apart_version, content = 'headers', subject
                 FROM messages WHERE (internal_date, id) < (?1, ?2)
                 ORDER BY internal_date DESC, id DESC LIMIT ?3",
            )
            .map_err(StoreError::sqlite("finding messages to check again"))?;
        let rows: Vec<(i64, i64, u32, bool, String)> = statement
            .query_map(params![date, id, scan], |r| {
                Ok((r.get(0)?, r.get(1)?, r.get(2)?, r.get(3)?, r.get(4)?))
            })
            .and_then(|rows| rows.collect())
            .map_err(StoreError::sqlite("finding messages to check again"))?;
        let mut page = RescanPage::default();
        let mut last = None;
        for (id, internal_date, checked, headers_only, subject) in &rows {
            last = Some(RescanAt {
                internal_date: *internal_date,
                id: LocalId(*id),
            });
            if *checked == version && version != 0 {
                continue;
            }
            page.to_check.push(ToRecheck {
                id: LocalId(*id),
                internal_date: *internal_date,
                headers_only: *headers_only,
                subject: subject.clone(),
            });
            if page.to_check.len() == limit {
                break;
            }
        }
        let ended = rows.len() < scan as usize && page.to_check.len() < limit;
        page.next = if ended { None } else { last };
        Ok(page)
    }

    /// A message checked again by the rescan: its verdict, and the snippet
    /// a message stored before them lacks. Its attachments' texts were
    /// never checked under these rules: they leave the index and wait for
    /// the worker again, checked as they come back.
    pub fn rechecked(
        &mut self,
        id: LocalId,
        apart: Apart,
        snippet: Option<&str>,
    ) -> Result<(), StoreError> {
        let err = StoreError::sqlite;
        let tx = self
            .db
            .transaction()
            .map_err(err("starting a message's check"))?;
        tx.execute(
            "UPDATE messages SET apart = ?2, apart_version = ?3, snippet = coalesce(?4, snippet)
             WHERE id = ?1",
            params![id.0, apart.reasons, apart.version, snippet],
        )
        .map_err(err("keeping a message's verdict"))?;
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
        let (thread, lone) = match conversation {
            ConversationId::Thread(t) => (Some(t), None),
            ConversationId::Message(id) => (None, Some(id)),
        };
        let identity: Option<Option<Identity>> = match (thread, lone) {
            (Some(ThreadId(t)), _) => {
                let gm: Option<Option<i64>> = tx
                    .query_row(
                        "SELECT gm_thrid FROM threads WHERE id = ?1",
                        params![t],
                        |r| r.get(0),
                    )
                    .optional()
                    .map_err(err("reading a conversation"))?;
                match gm {
                    None => None,
                    Some(Some(gm)) => Some(Some(Identity::Gmail(gm))),
                    Some(None) => Some(
                        tx.query_row(
                            "SELECT message_id FROM messages
                             WHERE thread = ?1 AND message_id IS NOT NULL
                             ORDER BY internal_date, id LIMIT 1",
                            params![t],
                            |r| r.get(0),
                        )
                        .optional()
                        .map_err(err("reading a conversation's root"))?
                        .map(Identity::Root),
                    ),
                }
            }
            (None, Some(LocalId(id))) => tx
                .query_row(
                    "SELECT gm_thrid, message_id FROM messages WHERE id = ?1 AND thread IS NULL",
                    params![id],
                    |r| Ok((r.get::<_, Option<i64>>(0)?, r.get::<_, Option<String>>(1)?)),
                )
                .optional()
                .map_err(err("reading a message"))?
                .map(|(gm, root)| gm.map(Identity::Gmail).or(root.map(Identity::Root))),
            (None, None) => None,
        };
        let identity = match identity {
            None => return Ok(ByHand::NoSuchConversation),
            Some(None) => return Ok(ByHand::NoIdentity),
            Some(Some(identity)) => identity,
        };
        let (gm, root) = match identity {
            Identity::Gmail(gm) => (Some(gm), None),
            Identity::Root(root) => (None, Some(root)),
        };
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
                params![gm, root, thread.map(|t| t.0), lone.map(|l| l.0)],
            )
            .map_err(err("bringing a conversation back"))?;
        }
        tx.execute(
            "INSERT INTO changes (what, message)
             SELECT 'apart', id FROM messages WHERE thread = ?1 OR (thread IS NULL AND id = ?2)",
            params![thread.map(|t| t.0), lone.map(|l| l.0)],
        )
        .map_err(err("recording a change"))?;
        tx.commit()
            .map_err(err("committing a conversation set apart"))?;
        Ok(ByHand::Done)
    }
}
