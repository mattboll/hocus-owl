//! The outbox's sender's parts (writing.md section 6): the ring the
//! background process tells it by ([`Post`]), the Message-IDs it has looked
//! for where the server files what it sends (Gmail's All Mail, a plain
//! server's Sent) over the session the account holds ([`Lookups`]), and
//! one entry's SMTP session ([`submit`]). When and in
//! what order entries go is the runner's (`runner/posting.rs`).
//!
//! Sending is never a gesture: an entry is written by the window's `send`
//! alone, and every SMTP line is read by `owl-smtp`'s guard against it.
//! Once the message's final dot may have reached the server, it is never
//! sent again by itself (SYNC-20): only the user's Renvoyer does.

use std::collections::VecDeque;
use std::sync::{Arc, Mutex};

use owl_imap::{Item, Kind, ReadSession};
use owl_smtp::{Credentials, Server, SmtpSession, Submission};
use owl_store::{DraftError, OutboxEntry};
use owl_types::{BlobHash, DraftId, OutboxId, OutboxState, Wire};
use tokio::sync::{Notify, oneshot, watch};

use crate::copy::CopyError;
use crate::send::{Watched, check_draft_base};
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

/// What a look where the server files what it sends found.
#[derive(Debug, Clone, PartialEq, Eq)]
pub(crate) enum Looked {
    /// There, with the `From:` address its copy carries: Gmail's own when
    /// it replaced an address it does not send from (SYNC-24,
    /// richer-writing.md section 3.1). `None` when the header said none.
    Found(Option<String>),
    Missing,
    /// No search ran: no session, no All Mail or Sent known, or the server
    /// said no.
    Failed,
}

/// One look asked.
#[derive(Debug)]
enum Asked {
    /// A Message-ID where the server files what it sends.
    Sent(String, oneshot::Sender<Looked>),
    /// A draft's base in Drafts: before its send (`true`), or while it is
    /// open or idle.
    Base(DraftId, bool, oneshot::Sender<Watched>),
}

impl Asked {
    fn is_closed(&self) -> bool {
        match self {
            Asked::Sent(_, tx) => tx.is_closed(),
            Asked::Base(_, _, tx) => tx.is_closed(),
        }
    }
}

/// Message-IDs to look for where the server files what it sends (Gmail's
/// All Mail, a plain server's Sent), and drafts' bases to read in Drafts
/// (writing.md section 4), asked by the outbox's sender and served by
/// *work* between two steps, on the account's own session (SYNC-51).
/// Cloned, it is the same queue.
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
        self.lock().push_back(Asked::Sent(id.to_owned(), tx));
        self.0.asked.notify_one();
        rx
    }

    /// Asks whether `draft`'s base is still in Drafts: before its send
    /// (`sending`), or while it is open or idle, when the phone's version
    /// is taken at once (`check_draft_base`).
    pub(crate) fn ask_base(&self, draft: DraftId, sending: bool) -> oneshot::Receiver<Watched> {
        let (tx, rx) = oneshot::channel();
        self.lock().push_back(Asked::Base(draft, sending, tx));
        self.0.asked.notify_one();
        rx
    }

    pub(crate) fn is_waiting(&self) -> bool {
        let mut queue = self.lock();
        queue.retain(|asked| !asked.is_closed());
        !queue.is_empty()
    }

    /// A look was asked since the last call.
    pub(crate) async fn asked(&self) {
        self.0.asked.notified().await;
    }

    fn lock(&self) -> std::sync::MutexGuard<'_, VecDeque<Asked>> {
        self.0.queue.lock().unwrap_or_else(|e| e.into_inner())
    }

    /// Looks for every waiting Message-ID where the server files what it
    /// sends over `session`, each answered: Gmail's All Mail (`X-GM-RAW
    /// "rfc822msgid:…"`), a plain server's Sent (`HEADER Message-ID`). A
    /// session's error ends it: the looks after stay queued.
    pub(crate) async fn serve<S: Storage>(
        &self,
        storage: &S,
        session: &mut ReadSession,
    ) -> Result<(), CopyError> {
        if !self.is_waiting() {
            return Ok(());
        }
        let asked: Vec<Asked> = self.lock().drain(..).collect();
        let mut sent = VecDeque::new();
        for one in asked {
            match one {
                Asked::Sent(id, tx) => sent.push_back((id, tx)),
                Asked::Base(draft, sending, tx) => {
                    if tx.is_closed() {
                        continue;
                    }
                    match check_draft_base(storage, session, draft, sending).await {
                        Ok(watched) => {
                            let _ = tx.send(watched);
                        }
                        Err(e) => {
                            let _ = tx.send(Watched::Failed);
                            // The looks not served are asked again.
                            for (id, tx) in sent {
                                self.lock().push_front(Asked::Sent(id, tx));
                            }
                            return Err(e);
                        }
                    }
                }
            }
        }
        if sent.is_empty() {
            return Ok(());
        }
        let gmail = session.is_gmail();
        let filed = if gmail {
            storage.run(|s| s.mailbox_of_use("\\All")).await??
        } else {
            storage.run(|s| s.sent_folder()).await??
        };
        let Some(filed) = filed else {
            // Before the copy listed it: asked again later.
            for (_, tx) in sent {
                let _ = tx.send(Looked::Failed);
            }
            return Ok(());
        };
        session.examine(&filed).await?;
        while let Some((id, tx)) = sent.pop_front() {
            if tx.is_closed() {
                continue;
            }
            // Ours are `<random@domain>`: anything else cannot be one.
            if id.is_empty() || !id.is_ascii() || id.contains([' ', '"', '\\', '{', '<', '>']) {
                let _ = tx.send(Looked::Missing);
                continue;
            }
            let criteria = if gmail {
                format!("X-GM-RAW \"rfc822msgid:{id}\"")
            } else {
                format!("HEADER Message-ID \"<{id}>\"")
            };
            match session.uid_search(&criteria).await {
                Ok(found) => {
                    let looked = match found.iter().max() {
                        None => Looked::Missing,
                        // Read now, not once the catch-up stores the copy:
                        // Gmail's Sent is a label it may not look at soon.
                        Some(uid) => Looked::Found(copy_from(session, *uid).await?),
                    };
                    let _ = tx.send(looked);
                }
                Err(e) if matches!(e.kind(), Kind::No { .. }) => {
                    tracing::warn!(error = %e, "looking for a sent message");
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
}

/// The `From:` address of the copy at `uid`, in the examined mailbox.
async fn copy_from(session: &mut ReadSession, uid: u32) -> Result<Option<String>, CopyError> {
    let items = [Item::HeaderFields(vec!["From".to_owned()])];
    let fetched = session.uid_fetch(&uid.to_string(), &items, None).await?;
    let Some(header) = fetched.into_iter().find_map(|f| f.header) else {
        return Ok(None);
    };
    let owl_mime::Parsed::Read(parsed) = owl_mime::parse(&header, 0) else {
        return Ok(None);
    };
    Ok(parsed
        .addresses
        .into_iter()
        .find(|a| a.role == owl_mime::Role::From)
        .map(|a| a.address))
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
        blob: entry
            .blob
            .as_deref()
            .and_then(BlobHash::from_hex)
            .ok_or(CopyError::Unusable("an outbox blob's name"))?,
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
        let words = format!("Hocus Owl refused to send it: a bug of Hocus Owl ({e})");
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
