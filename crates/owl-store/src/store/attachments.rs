//! Attachments' text: what the extractor writes, and what it reads next.

use owl_types::LocalId;
use rusqlite::{OptionalExtension, params};

use super::Store;
use crate::apart::Apart;
use crate::error::StoreError;
use crate::fold::fold;

/// An attachment's row.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub struct AttachmentId(pub i64);

/// What became of an attachment's text (spike 10's worker).
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum TextStatus {
    Pending,
    Text,
    /// A kind with no text.
    NoText,
    TooLarge,
    Bomb,
    WorkerDied,
    TimedOut,
}

impl TextStatus {
    const ALL: [TextStatus; 7] = [
        TextStatus::Pending,
        TextStatus::Text,
        TextStatus::NoText,
        TextStatus::TooLarge,
        TextStatus::Bomb,
        TextStatus::WorkerDied,
        TextStatus::TimedOut,
    ];

    pub(crate) fn parse(s: &str) -> Option<TextStatus> {
        TextStatus::ALL.into_iter().find(|t| t.as_str() == s)
    }

    /// As the store keeps it: `pending`, `text`, `none`, `too_large`…
    pub fn as_str(self) -> &'static str {
        match self {
            TextStatus::Pending => "pending",
            TextStatus::Text => "text",
            TextStatus::NoText => "none",
            TextStatus::TooLarge => "too_large",
            TextStatus::Bomb => "bomb",
            TextStatus::WorkerDied => "worker_died",
            TextStatus::TimedOut => "timed_out",
        }
    }
}

/// An attachment whose text is still to read, and where it is.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct PendingAttachment {
    pub id: AttachmentId,
    pub message: LocalId,
    /// The MIME part's number, `2.1`.
    pub part: String,
    pub name: Option<String>,
    pub mime_type: String,
    /// Decoded bytes.
    pub size: u64,
}

impl Store {
    /// An attachment's extracted text, or why there is none; its text
    /// replaces any earlier one in the index, and its verdict (`apart`,
    /// the caller's check of that text) joins its message's in the same
    /// transaction: nothing is searchable before it is checked.
    pub fn set_attachment_text(
        &mut self,
        id: AttachmentId,
        status: TextStatus,
        text: Option<&str>,
        apart: Apart,
    ) -> Result<(), StoreError> {
        self.set_attachment_read(id, status, text, apart, &[])
    }

    /// As [`Store::set_attachment_text`], with the events read of a
    /// calendar part (gmail-misses.md section 6.3), in the same
    /// transaction: they replace any read of it before.
    pub fn set_attachment_read(
        &mut self,
        id: AttachmentId,
        status: TextStatus,
        text: Option<&str>,
        apart: Apart,
        events: &[owl_types::invitation::Invitation],
    ) -> Result<(), StoreError> {
        let tx = self
            .db
            .transaction()
            .map_err(StoreError::sqlite("starting an attachment's transaction"))?;
        let message: i64 = tx
            .query_row(
                "UPDATE attachments SET text_status = ?2 WHERE id = ?1 RETURNING message",
                params![id.0, status.as_str()],
                |r| r.get(0),
            )
            .map_err(StoreError::sqlite("recording an attachment's text"))?;
        tx.execute(
            "DELETE FROM fts_attachments WHERE rowid = ?1",
            params![id.0],
        )
        .map_err(StoreError::sqlite("unindexing an attachment"))?;
        if let Some(text) = text {
            tx.execute(
                "INSERT INTO fts_attachments (rowid, text) VALUES (?1, ?2)",
                params![id.0, fold(text)],
            )
            .map_err(StoreError::sqlite("indexing an attachment"))?;
            // Checked under other rules than its message, the message is
            // checked again.
            tx.execute(
                "UPDATE messages SET apart = apart | ?2,
                    apart_version = CASE WHEN apart_version = ?3 THEN apart_version ELSE 0 END
                 WHERE id = ?1 AND (?2 & ~apart <> 0 OR apart_version <> ?3)",
                params![message, apart.reasons, apart.version],
            )
            .map_err(StoreError::sqlite("setting an attachment's message apart"))?;
        }
        crate::invitations::set(&tx, id, message, events)?;
        tx.execute(
            "INSERT INTO changes (what, message) VALUES ('attachment', ?1)",
            params![message],
        )
        .map_err(StoreError::sqlite("recording a change"))?;
        tx.commit()
            .map_err(StoreError::sqlite("committing an attachment's text"))
    }

    /// The newest attachment whose text is still to read, of a message
    /// here whole and not damaged.
    pub fn next_pending_attachment(&self) -> Result<Option<PendingAttachment>, StoreError> {
        self.db
            .query_row(
                "SELECT a.id, a.message, a.part, a.name, a.type, a.size
                 FROM attachments a JOIN messages m ON m.id = a.message
                 WHERE a.text_status = 'pending' AND m.content = 'full' AND m.state != 'damaged'
                 ORDER BY a.id DESC LIMIT 1",
                [],
                |r| {
                    Ok(PendingAttachment {
                        id: AttachmentId(r.get(0)?),
                        message: LocalId(r.get(1)?),
                        part: r.get(2)?,
                        name: r.get(3)?,
                        mime_type: r.get(4)?,
                        size: r.get::<_, i64>(5)? as u64,
                    })
                },
            )
            .optional()
            .map_err(StoreError::sqlite("finding an attachment to read"))
    }

    /// A message's attachments, with their parts.
    pub fn attachments_of(&self, id: LocalId) -> Result<Vec<(AttachmentId, String)>, StoreError> {
        let mut statement = self
            .db
            .prepare("SELECT id, part FROM attachments WHERE message = ?1 ORDER BY id")
            .map_err(StoreError::sqlite("listing attachments"))?;
        statement
            .query_map(params![id.0], |r| Ok((AttachmentId(r.get(0)?), r.get(1)?)))
            .and_then(|rows| rows.collect())
            .map_err(StoreError::sqlite("listing attachments"))
    }
}
