//! The outbox's sender's parts (writing.md section 6): the ring the
//! background process tells it by ([`Post`]), the Message-IDs it has looked
//! for in Gmail's All Mail over the session the account holds
//! ([`Lookups`]), and one entry's SMTP session ([`submit`]). When and in
//! what order entries go is the runner's (`runner/posting.rs`).
//!
//! Sending is never a gesture: an entry is written by the window's `send`
//! alone, and every SMTP line is read by `owl-smtp`'s guard against it.
//! Once the message's final dot may have reached the server, it is never
//! sent again by itself (SYNC-20): only the user's Renvoyer does.

use std::collections::VecDeque;
use std::sync::{Arc, Mutex};

use owl_imap::{Kind, ReadSession};
use owl_smtp::{Credentials, Server, SmtpSession, Submission};
use owl_store::{DraftError, OutboxEntry};
use owl_types::{BlobHash, OutboxId, OutboxState, Wire};
use tokio::sync::{Notify, oneshot, watch};

use crate::copy::CopyError;
use crate::storage::Storage;

/// Tells the account's outbox sender an entry was written, or moved by the
/// user (Annuler, Renvoyer, Garder en brouillon): it looks again at once.
/// Cloned, it is the same.
#[derive(Debug, Clone)]
pub struct Post(Arc<watch::Sender<u64>>);

impl Default for Post {
    fn default() -> Self {
        Post(Arc::new(watch::Sender::new(0)))
    }
}

impl Post {
    pub fn ring(&self) {
        self.0.send_modify(|n| *n = n.wrapping_add(1));
    }

    /// A listener: changed each time the post rings.
    pub(crate) fn listen(&self) -> watch::Receiver<u64> {
        self.0.subscribe()
    }
}

/// What a look in All Mail found.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(crate) enum Looked {
    Found,
    Missing,
    /// No search ran: no session, no All Mail known, or the server said no.
    Failed,
}

type Asked = (String, oneshot::Sender<Looked>);

/// Message-IDs to look for in Gmail's All Mail (`X-GM-RAW
/// "rfc822msgid:…"`), asked by the outbox's sender and served by *work*
/// between two steps, on the account's own session (SYNC-51). Cloned, it is
/// the same queue.
#[derive(Debug, Clone, Default)]
pub(crate) struct Lookups(Arc<Inner>);

#[derive(Debug, Default)]
struct Inner {
    queue: Mutex<VecDeque<Asked>>,
    asked: Notify,
}

impl Lookups {
    /// Asks whether the message `id` (without angle brackets) is in All
    /// Mail; the answer comes once a session served it.
    pub(crate) fn ask(&self, id: &str) -> oneshot::Receiver<Looked> {
        let (tx, rx) = oneshot::channel();
        self.lock().push_back((id.to_owned(), tx));
        self.0.asked.notify_one();
        rx
    }

    pub(crate) fn is_waiting(&self) -> bool {
        let mut queue = self.lock();
        queue.retain(|(_, tx)| !tx.is_closed());
        !queue.is_empty()
    }

    /// A look was asked since the last call.
    pub(crate) async fn asked(&self) {
        self.0.asked.notified().await;
    }

    fn lock(&self) -> std::sync::MutexGuard<'_, VecDeque<Asked>> {
        self.0.queue.lock().unwrap_or_else(|e| e.into_inner())
    }

    /// Looks for every waiting Message-ID in All Mail over `session`, each
    /// answered. A session's error ends it: the looks after stay queued.
    pub(crate) async fn serve<S: Storage>(
        &self,
        storage: &S,
        session: &mut ReadSession,
    ) -> Result<(), CopyError> {
        if !self.is_waiting() {
            return Ok(());
        }
        let all = storage.run(|s| s.mailbox_of_use("\\All")).await??;
        let Some(all) = all else {
            // Before the copy listed it: asked again later.
            while let Some((_, tx)) = self.next() {
                let _ = tx.send(Looked::Failed);
            }
            return Ok(());
        };
        session.examine(&all).await?;
        while let Some((id, tx)) = self.next() {
            if tx.is_closed() {
                continue;
            }
            // Ours are `<random@domain>`: anything else cannot be one.
            if id.is_empty() || !id.is_ascii() || id.contains([' ', '"', '\\', '{']) {
                let _ = tx.send(Looked::Missing);
                continue;
            }
            match session
                .uid_search(&format!("X-GM-RAW \"rfc822msgid:{id}\""))
                .await
            {
                Ok(found) => {
                    let looked = if found.is_empty() {
                        Looked::Missing
                    } else {
                        Looked::Found
                    };
                    let _ = tx.send(looked);
                }
                Err(e) if matches!(e.kind(), Kind::No { .. }) => {
                    tracing::warn!(error = %e, "looking for a sent message in All Mail");
                    let _ = tx.send(Looked::Failed);
                }
                Err(e) => {
                    let _ = tx.send(Looked::Failed);
                    return Err(e.into());
                }
            }
        }
        Ok(())
    }

    fn next(&self) -> Option<Asked> {
        self.lock().pop_front()
    }
}

/// How one entry's session ended.
#[derive(Debug)]
pub(crate) enum Submitted {
    /// No session: the entry is still `queued`, nothing was given.
    NotSignedIn(owl_smtp::Error),
    /// Signed in, but the entry had left `queued` (the user's Garder en
    /// brouillon): nothing was given.
    NotNow,
    /// The entry moved from `submitting` to this state; `bug` when the
    /// guard refused a line (a bug of ours: the account goes to `error`).
    Moved {
        to: OutboxState,
        bug: Option<owl_smtp::Error>,
    },
}

/// The entry's SMTP session, from signing in to the answer to its final
/// dot (writing.md section 6): `submitting` once signed in, then
/// `accepted` (250 to the dot), `deferred` (4xx, or lost before the dot),
/// `rejected` (5xx, with the server's words) or `unknown` (lost after the
/// dot: the server may have it).
pub(crate) async fn submit<S: Storage>(
    storage: &S,
    server: &Server,
    credentials: &Credentials<'_>,
    wire: &Wire,
    entry: &OutboxEntry,
    bytes: &[u8],
) -> Result<Submitted, CopyError> {
    let record = Submission {
        from: entry.from.clone(),
        recipients: entry.recipients.clone(),
        size: bytes.len() as u64,
        blob: blob_hash(&entry.blob).ok_or(CopyError::Unusable("an outbox blob's name"))?,
    };
    let mut session = match owl_smtp::connect(server, credentials, record, wire).await {
        Ok(session) => session,
        Err(e) => return Ok(Submitted::NotSignedIn(e)),
    };
    let size = session.size_limit();
    storage
        .run(move |s| s.set_server_limits(None, size))
        .await??;
    let id = entry.id;
    if !move_to(storage, id, OutboxState::Submitting, None).await? {
        let _ = session.quit().await;
        return Ok(Submitted::NotNow);
    }
    tracing::info!(entry = id.0, "submitting");
    let sent = steps(&mut session, entry, bytes).await;
    let (to, words, bug) = match &sent {
        Ok(()) => (OutboxState::Accepted, None, None),
        Err(e) => fate(e),
    };
    // A server that answered is told goodbye; a silent or closed one is not
    // waited for.
    if answered(&sent) {
        let _ = session.quit().await;
    }
    tracing::info!(entry = id.0, to = %to, during = sent.as_ref().err().map(|e| e.during()), "submitted");
    move_to(storage, id, to, words.as_deref()).await?;
    Ok(Submitted::Moved { to, bug })
}

/// `MAIL`, each `RCPT` (Bcc included), `DATA`, the message: any refusal
/// stops it, so a message goes to all its recipients or to none.
async fn steps(
    session: &mut SmtpSession,
    entry: &OutboxEntry,
    bytes: &[u8],
) -> owl_smtp::Result<()> {
    session.mail(&entry.from, Some(bytes.len() as u64)).await?;
    for to in &entry.recipients {
        session.rcpt(to).await?;
    }
    session.data().await?;
    session.message(bytes).await.map(drop)
}

/// Where a failed session leaves its entry, the server's words, and the
/// error when it is a bug of ours.
fn fate(e: &owl_smtp::Error) -> (OutboxState, Option<String>, Option<owl_smtp::Error>) {
    use owl_smtp::Kind as K;
    if e.is_bug() {
        let words = format!("hocus-owl refused to send it: a bug of hocus-owl ({e})");
        return (OutboxState::Rejected, Some(words), Some(e.clone()));
    }
    let words = e.words().map(str::to_owned);
    match e.kind() {
        K::Permanent { .. } => (OutboxState::Rejected, words, None),
        K::Transient { .. } => (OutboxState::Deferred, words, None),
        _ if e.after_dot() => (OutboxState::Unknown, None, None),
        _ => (OutboxState::Deferred, None, None),
    }
}

/// Whether the session ended on an answer of the server.
fn answered(sent: &owl_smtp::Result<()>) -> bool {
    match sent {
        Ok(()) => true,
        Err(e) => matches!(
            e.kind(),
            owl_smtp::Kind::Permanent { .. } | owl_smtp::Kind::Transient { .. }
        ),
    }
}

/// Moves `entry` to `to`; `false` when it had moved elsewhere meanwhile
/// (the user's gesture won).
pub(crate) async fn move_to<S: Storage>(
    storage: &S,
    entry: OutboxId,
    to: OutboxState,
    words: Option<&str>,
) -> Result<bool, CopyError> {
    let words = words.map(str::to_owned);
    let moved = storage
        .run(move |s| s.outbox_move(entry, to, words.as_deref()))
        .await?;
    match moved {
        Ok(_) => Ok(true),
        Err(DraftError::Transition { from, .. }) => {
            tracing::info!(entry = entry.0, from = %from, to = %to, "the entry moved meanwhile");
            Ok(false)
        }
        Err(DraftError::NoSuchEntry(_)) => Ok(false),
        Err(DraftError::Store(e)) => Err(CopyError::Store(e)),
        Err(e) => {
            tracing::error!(entry = entry.0, error = %e, "moving an outbox entry");
            Err(CopyError::Unusable("an outbox entry's move"))
        }
    }
}

/// A blob's name, its SHA-256 in hexadecimal.
fn blob_hash(name: &str) -> Option<BlobHash> {
    if name.len() != 64 {
        return None;
    }
    let mut hash = [0u8; 32];
    for (i, byte) in hash.iter_mut().enumerate() {
        *byte = u8::from_str_radix(name.get(2 * i..2 * i + 2)?, 16).ok()?;
    }
    Some(BlobHash(hash))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_blob_s_name_reads_back_as_its_hash() {
        let hash = BlobHash([0xab; 32]);
        assert_eq!(blob_hash(&hash.to_string()), Some(hash));
        assert_eq!(blob_hash("abc"), None);
        assert_eq!(blob_hash(&"zz".repeat(32)), None);
    }
}
