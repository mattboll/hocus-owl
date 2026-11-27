//! A plain server's copy in Envoyés of what the outbox sent (opening.md
//! section 3.2, writing.md section 6), on the gesture session the account
//! holds, through its guard's one `APPEND` (writing.md section 12).
//!
//! Once the server said `250` to an entry's final dot (`accepted`) on an
//! account that appends its own copies (`ClientSaves`), the exact bytes
//! sent, with their `Bcc:` field, go to Sent with `(\Seen)`. The copy is
//! `appending`, committed, before its `APPEND` leaves; a cut or a stop after
//! that is settled by searching Sent for its Message-ID, never by appending
//! blind (SYNC-14). A refusal (`[OVERQUOTA]`…) never makes the mail "not
//! sent": the copy waits, the server's words beside it, and is tried again
//! later (SYNC-22). Without a Sent folder, no copy is made, and none is
//! created.
//!
//! Who files the copy is found out, never asked (SYNC-11). While the
//! account's filing is unknown, Sent is searched for the Message-ID before
//! the first `APPEND`: found, the server filed its own (`ServerSaves` from
//! then on, the entry sent, nothing appended, so nothing twice). After an
//! `APPEND`, the copies of its Message-ID are counted: one, while unknown,
//! makes the account `ClientSaves` (no search first from then on); two
//! mean a server that files its own a little late, `ServerSaves` from then
//! on, the extra copy left where it is.

use owl_imap::{GestureSession, Kind};
use owl_store::{DraftError, OutboxEntry, Store};
use owl_types::{OutboxId, OutboxState, SentCopy, SentCopyBy};

use super::Sender;
use crate::copy::CopyError;
use crate::storage::Storage;

/// How appending the copies ended, when the session may go on.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(super) enum Copied {
    /// Each due copy went, or waits for its time.
    Done,
    /// The session's rules are no longer the settings': the rest waits
    /// for a session opened again.
    Stale,
}

/// What a count of copies after an `APPEND` may teach of who files them.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum Filing {
    /// Right after our own `APPEND`, while the filing is unknown: one copy
    /// means the account appends its own.
    ToLearn,
    /// Known already, or after a cut, where one copy may be anyone's.
    Unread,
}

/// What became of one copy.
enum One {
    /// In Sent (or moved on meanwhile): nothing more to do.
    Settled,
    /// The server said no, in these words: the copy waits for its time.
    Refused(String),
    /// Its bytes are not whole here: nothing was sent, it waits too.
    Unsendable,
}

impl<S: Storage> Sender<'_, S> {
    /// Appends the copies the account owes, each when `due` says it may go.
    /// An error ends the session: a copy in flight stays `appending`, to
    /// search for next time.
    pub(super) async fn copies(
        &self,
        session: &mut GestureSession,
        due: &(dyn Fn(OutboxId) -> bool + Sync),
    ) -> Result<Copied, CopyError> {
        let (mut by, entries) = self
            .store(|s| Ok((s.server_limits()?.sent_copy, s.outbox()?)))
            .await?;
        if by == Some(SentCopyBy::Server) {
            session.no_copies_to_sent();
            return Ok(Copied::Done);
        }
        let owed: Vec<OutboxEntry> = entries
            .into_iter()
            .filter(|e| e.state == OutboxState::Accepted && e.sent_copy.owed())
            .collect();
        if owed.is_empty() {
            return Ok(Copied::Done);
        }
        if session.copies_to_sent().map_err(CopyError::Imap)?.is_none() {
            // Never created: a folder the phone does not show would hide
            // mail. A copy perhaps made waits for a Sent to search.
            for entry in owed.iter().filter(|e| e.sent_copy == SentCopy::Pending) {
                tracing::warn!(entry = entry.id.0, "no Sent folder on the server: no copy");
                self.settle(entry.id, SentCopy::None).await?;
            }
            return Ok(Copied::Done);
        }
        for entry in owed {
            if self.fresh.is_some_and(|fresh| !fresh()) {
                return Ok(Copied::Stale);
            }
            if !due(entry.id) {
                continue;
            }
            *self.selected() = None;
            let id = entry.id;
            match self.one_copy(session, &entry, by).await? {
                One::Settled => {}
                One::Refused(words) => {
                    tracing::info!(entry = id.0, "the server refused the sent copy: later");
                    self.copy_job(move |s| s.copy_refused(id, &words)).await?;
                    self.later(id);
                }
                One::Unsendable => self.later(id),
            }
            by = self.store(|s| s.server_limits()).await?.sent_copy;
            if by == Some(SentCopyBy::Server) {
                // The rest are the server's to file.
                session.no_copies_to_sent();
                break;
            }
        }
        Ok(Copied::Done)
    }

    /// One entry's copy, `by` who files the account's copies as known
    /// (`None`: not yet): searched for first when an `APPEND` may have
    /// made it, or while the filing is unknown; else appended, then the
    /// copies of its Message-ID counted.
    async fn one_copy(
        &self,
        session: &mut GestureSession,
        entry: &OutboxEntry,
        by: Option<SentCopyBy>,
    ) -> Result<One, CopyError> {
        let id = entry.id;
        // The bytes sent, with their `Bcc:` field (CONT-02).
        let Some(blob) = entry.blob_with_bcc.clone().or_else(|| entry.blob.clone()) else {
            tracing::error!(entry = id.0, "an accepted entry without its bytes: no copy");
            return Ok(One::Unsendable);
        };
        let Some(bytes) = self.store(move |s| s.draft_blob(&blob)).await? else {
            tracing::error!(entry = id.0, "a sent copy's bytes are missing or altered");
            return Ok(One::Unsendable);
        };
        let unknown = by.is_none();
        if unknown && entry.sent_copy == SentCopy::Pending {
            // Never appended: a copy in Sent is the server's own.
            match self.count(session, &entry.message_id).await? {
                Err(words) => return Ok(One::Refused(words)),
                Ok(0) => {}
                Ok(_) => return self.server_filed(id).await,
            }
        }
        // The server's Sent takes nothing larger: never tried, it would be
        // refused each time. The mail is sent; its bytes stay here.
        let too_large = bytes.len() as u64 > session.append_limit();
        if too_large && entry.sent_copy == SentCopy::Pending {
            tracing::warn!(
                entry = id.0,
                "a sent copy larger than the server takes: no copy"
            );
            self.settle(id, SentCopy::None).await?;
            return Ok(One::Settled);
        }
        if entry.sent_copy == SentCopy::Appending {
            match self.count(session, &entry.message_id).await? {
                Err(words) => return Ok(One::Refused(words)),
                Ok(0) if too_large => {
                    // The limit fell since: pending again, then none.
                    return Ok(One::Refused("larger than the server takes".to_owned()));
                }
                Ok(0) => tracing::info!(entry = id.0, "a copy perhaps made is not in Sent"),
                Ok(n) => {
                    // Ours or the server's: it says nothing of who files.
                    tracing::info!(entry = id.0, "a copy perhaps made is in Sent");
                    return self.appended(id, n, Filing::Unread).await;
                }
            }
        } else if !self.copy_job(move |s| s.copy_appending(id)).await? {
            // Moved on meanwhile.
            return Ok(One::Settled);
        }
        if let Err(e) = session.append_sent(&bytes).await {
            let said = session.said();
            return refused(e, said).map(One::Refused);
        }
        tracing::info!(entry = id.0, "sent copy appended");
        let filing = if unknown {
            Filing::ToLearn
        } else {
            Filing::Unread
        };
        match self.count(session, &entry.message_id).await? {
            Ok(n) => self.appended(id, n.max(1), filing).await,
            // Appended, its count not read: one, as far as is known.
            Err(_) => self.appended(id, 1, Filing::Unread).await,
        }
    }

    /// The copy is in Sent, `n` times with its Message-ID: the entry sent.
    /// More than once, the server files its own too; once, right after our
    /// own `APPEND` while the filing was unknown (`ToLearn`), the account
    /// appends its own.
    async fn appended(&self, id: OutboxId, n: usize, filing: Filing) -> Result<One, CopyError> {
        self.settle(id, SentCopy::Appended).await?;
        if n > 1 {
            tracing::info!(entry = id.0, "two copies in Sent: the server files its own");
            self.store(Store::server_files_copies).await?;
        } else if filing == Filing::ToLearn {
            tracing::info!(
                entry = id.0,
                "one copy in Sent: the account appends its own"
            );
            self.store(|s| s.set_sent_copy_by(SentCopyBy::Client))
                .await?;
        }
        Ok(One::Settled)
    }

    /// Found in Sent before any `APPEND`: the server filed its own copy.
    async fn server_filed(&self, id: OutboxId) -> Result<One, CopyError> {
        match self.storage.run(move |s| s.server_filed(id)).await? {
            Ok(_) => {}
            Err(DraftError::Store(e)) => return Err(CopyError::Store(e)),
            Err(e) => tracing::info!(entry = id.0, error = %e, "the entry moved on meanwhile"),
        }
        Ok(One::Settled)
    }

    /// How many copies Sent holds with `message_id`, or the server's words
    /// when it refused the search.
    async fn count(
        &self,
        session: &mut GestureSession,
        message_id: &str,
    ) -> Result<Result<usize, String>, CopyError> {
        match session.find_in_sent(message_id).await {
            Ok(uids) => Ok(Ok(uids.len())),
            Err(e) => {
                let said = session.said();
                refused(e, said).map(Err)
            }
        }
    }

    /// The entry sent, its copy `copy`; one that moved on meanwhile (a
    /// catch-up found it) is left as it is.
    async fn settle(&self, id: OutboxId, copy: SentCopy) -> Result<(), CopyError> {
        match self.storage.run(move |s| s.outbox_sent(id, copy)).await? {
            Ok(_) => {
                tracing::info!(entry = id.0, copy = %copy, "sent, its copy settled");
                Ok(())
            }
            Err(DraftError::Store(e)) => Err(CopyError::Store(e)),
            Err(e) => {
                tracing::info!(entry = id.0, error = %e, "the entry moved on meanwhile");
                Ok(())
            }
        }
    }

    /// A copy's move on the store.
    async fn copy_job<T: Send + 'static>(
        &self,
        job: impl FnOnce(&mut Store) -> Result<T, DraftError> + Send + 'static,
    ) -> Result<T, CopyError> {
        match self.storage.run(job).await? {
            Ok(done) => Ok(done),
            Err(DraftError::Store(e)) => Err(CopyError::Store(e)),
            Err(e) => {
                tracing::error!(error = %e, "a sent copy's move");
                Err(CopyError::Unusable("a sent copy's move"))
            }
        }
    }

    /// The copy of `id` waits for its time.
    fn later(&self, id: OutboxId) {
        self.copies_refused
            .lock()
            .unwrap_or_else(|e| e.into_inner())
            .push(id);
    }
}

/// A command about the copy that failed: the server's refusal in its words
/// (`NO`, a limit, the folder gone), which the session survives; else the
/// session's end (a cut: what was in flight is searched for next time; a
/// bug: the account in `error`).
fn refused(error: owl_imap::Error, said: Option<String>) -> Result<String, CopyError> {
    match error.kind() {
        Kind::No { .. }
        | Kind::Limited
        | Kind::Unavailable
        | Kind::Nonexistent
        | Kind::TooManyConnections => {
            Ok(said.unwrap_or_else(|| "the server did not take the copy".to_owned()))
        }
        _ => Err(CopyError::Imap(error)),
    }
}
