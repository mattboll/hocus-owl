//! One writer thread per store (foundations.md, section 4): it owns the
//! store's SQLite write connection; the rest sends it jobs through a
//! channel and gets owned answers back. After each job that writes, and
//! before its answer, it publishes the change feed's last `seq`, which
//! subscribers wake on. The account's sync reaches its store through it
//! too, as owl-sync's [`Storage`].

use std::fs;
use std::io;
use std::path::{Path, PathBuf};
use std::sync::mpsc::{self, RecvTimeoutError};
use std::sync::{Arc, Mutex};
use std::thread::JoinHandle;
use std::time::{Duration, Instant};

use owl_store::{
    Apart, AttachmentId, Audience, Checked, CopyPhase, CurrentRights, GestureError, Options, Pace,
    PendingAttachment, ReadError, Recorded, Rights, Store, StoreError, StoreState, TextStatus,
    Undone, Who,
};
use owl_sync::{Gone, Outbox, Storage};
use owl_types::{AccountId, AgentsDo, Gesture};
use tokio::sync::{oneshot, watch};

/// How often a paused store looks for space again.
const RESUME_EVERY: Duration = Duration::from_secs(60);

/// The account's settings a gesture is checked against, owned: the
/// configuration may change between a job's sending and its turn.
#[derive(Debug, Clone)]
pub struct Allowed {
    pub name: String,
    pub agents_on: bool,
    pub agents_do: AgentsDo,
    /// What agents read of the account: what is set apart for them is
    /// refused to their gestures too.
    pub agents_read: Audience,
}

/// An account's settings as they are now: a gesture's job reads them when
/// it writes, not when it was sent, so a change made meanwhile (the kill
/// switch first) wins.
pub type Settings = Box<dyn Fn() -> Allowed + Send>;

/// [`Settings`] read inside the record's transaction.
struct Now<'a>(&'a Settings);

impl CurrentRights for Now<'_> {
    fn with<T>(&self, f: impl FnOnce(&Rights<'_>) -> T) -> T {
        let allowed = (self.0)();
        f(&allowed.rights())
    }
}

impl Allowed {
    fn rights(&self) -> Rights<'_> {
        Rights {
            account: &self.name,
            agents_on: self.agents_on,
            agents_do: self.agents_do,
            agents_read: &self.agents_read,
        }
    }
}

/// What `status` reads from the writer.
#[derive(Debug)]
pub struct Shape {
    pub state: StoreState,
    pub messages: Result<u64, StoreError>,
}

enum Job {
    Status(oneshot::Sender<Shape>),
    Gesture {
        who: Who,
        gesture: Gesture,
        settings: Settings,
        reply: oneshot::Sender<Result<Recorded, GestureError>>,
    },
    Undo {
        who: Who,
        settings: Settings,
        reply: oneshot::Sender<Result<Undone, GestureError>>,
    },
    Check(oneshot::Sender<Result<Checked, StoreError>>),
    /// The survey's facts kept (JSON), for the copy and its panel; whether
    /// the copy has started already.
    Survey {
        facts: String,
        reply: oneshot::Sender<Result<bool, StoreError>>,
    },
    /// The user's go: a copy not started moves to its first phase. Whether
    /// it was not started.
    StartCopy(oneshot::Sender<Result<bool, StoreError>>),
    /// The next attachment whose text is to read, with its message's bytes.
    NextAttachment(oneshot::Sender<Result<Option<ToRead>, StoreError>>),
    /// An attachment's text, or why there is none.
    AttachmentText {
        id: AttachmentId,
        status: TextStatus,
        text: Option<String>,
        /// The text's verdict, which joins its message's.
        apart: Apart,
        reply: oneshot::Sender<Result<(), StoreError>>,
    },
    /// The sync's work on the store (owl-sync's [`Storage`]).
    Run(Box<dyn FnOnce(&mut Store) + Send>),
    /// Ends the thread once the jobs before it are done.
    Stop,
}

/// An attachment to read, and the whole message that holds it.
#[derive(Debug)]
pub struct ToRead {
    pub attachment: PendingAttachment,
    pub raw: Vec<u8>,
}

/// The writer did not take the job: it is stopping, or stopped.
#[derive(Debug)]
pub struct Stopped;

/// A store's writer thread.
#[derive(Debug)]
pub struct Writer {
    account: AccountId,
    dir: PathBuf,
    jobs: mpsc::Sender<Job>,
    thread: Mutex<Option<JoinHandle<()>>>,
    seq: watch::Receiver<i64>,
    /// Rung once a record is made or undone: the account's sender sends it.
    outbox: Outbox,
}

/// A writer whose store is opening.
pub struct Opening {
    writer: Writer,
    opened: oneshot::Receiver<Result<(), String>>,
}

impl Opening {
    /// The writer once its store is open, migrated and recovered; or why
    /// it would not open, in plain words.
    pub async fn ready(self) -> Result<Writer, String> {
        match self.opened.await {
            Ok(Ok(())) => Ok(self.writer),
            Ok(Err(words)) => Err(words),
            Err(_) => Err("its writer stopped while opening the store".to_owned()),
        }
    }
}

impl Writer {
    /// Starts the thread, which opens the store in `dir` first. `wake` is
    /// told each time the store changes.
    pub fn start(
        account: &AccountId,
        dir: &Path,
        pace: Arc<Mutex<Pace>>,
        wake: watch::Sender<()>,
    ) -> Opening {
        let (jobs, rx) = mpsc::channel();
        let (seq_tx, seq) = watch::channel(0);
        let (opened_tx, opened) = oneshot::channel();
        let outbox = Outbox::default();
        let ring = outbox.clone();
        let (id, folder) = (account.clone(), dir.to_owned());
        let thread = std::thread::Builder::new()
            .name(format!("writer {account}"))
            .spawn(move || {
                let span = tracing::info_span!("writer", account = %id);
                let _entered = span.enter();
                let mut store = match Store::open(&folder, &id, Options::default()) {
                    Ok(store) => store,
                    Err(e) => {
                        tracing::error!(error = %e, "the store does not open");
                        let _ = opened_tx.send(Err(e.to_string()));
                        return;
                    }
                };
                // Verdicts under other rules than this program's, or given
                // to text another way of deciding what is visible found,
                // are unsure from now on, until the rescan checks them
                // again and indexes them anew.
                let held = store
                    .set_visible_version(owl_mime::VISIBLE_VERSION)
                    .and_then(|_| store.set_apart_version(owl_sync::apart::version()));
                if let Err(e) = held {
                    tracing::error!(error = %e, "the store does not open");
                    let _ = opened_tx.send(Err(e.to_string()));
                    return;
                }
                let changed = Changed {
                    seq: &seq_tx,
                    wake: &wake,
                    outbox: &ring,
                };
                changed.publish(&store);
                let _ = opened_tx.send(Ok(()));
                serve(store, &rx, &changed, &pace);
            });
        let thread = match thread {
            Ok(thread) => Some(thread),
            Err(e) => {
                tracing::error!(account = %account, error = %e, "starting a writer thread");
                None
            }
        };
        Opening {
            writer: Writer {
                account: account.clone(),
                dir: dir.to_owned(),
                jobs,
                thread: Mutex::new(thread),
                seq,
                outbox,
            },
            opened,
        }
    }

    pub fn dir(&self) -> &Path {
        &self.dir
    }

    /// The change feed's last `seq`, followed.
    pub fn seq(&self) -> watch::Receiver<i64> {
        self.seq.clone()
    }

    /// What the account's sender hears records by.
    pub fn outbox(&self) -> Outbox {
        self.outbox.clone()
    }

    pub async fn status(&self) -> Result<Shape, Stopped> {
        self.ask(Job::Status).await
    }

    pub async fn gesture(
        &self,
        who: Who,
        gesture: Gesture,
        settings: Settings,
    ) -> Result<Result<Recorded, GestureError>, Stopped> {
        self.ask(|reply| Job::Gesture {
            who,
            gesture,
            settings,
            reply,
        })
        .await
    }

    pub async fn undo(
        &self,
        who: Who,
        settings: Settings,
    ) -> Result<Result<Undone, GestureError>, Stopped> {
        self.ask(|reply| Job::Undo {
            who,
            settings,
            reply,
        })
        .await
    }

    pub async fn check(&self) -> Result<Result<Checked, StoreError>, Stopped> {
        self.ask(Job::Check).await
    }

    pub async fn survey(&self, facts: String) -> Result<Result<bool, StoreError>, Stopped> {
        self.ask(|reply| Job::Survey { facts, reply }).await
    }

    pub async fn start_copy(&self) -> Result<Result<bool, StoreError>, Stopped> {
        self.ask(Job::StartCopy).await
    }

    pub async fn next_attachment(&self) -> Result<Result<Option<ToRead>, StoreError>, Stopped> {
        self.ask(Job::NextAttachment).await
    }

    pub async fn attachment_text(
        &self,
        id: AttachmentId,
        status: TextStatus,
        text: Option<String>,
        apart: Apart,
    ) -> Result<Result<(), StoreError>, Stopped> {
        self.ask(|reply| Job::AttachmentText {
            id,
            status,
            text,
            apart,
            reply,
        })
        .await
    }

    pub fn account(&self) -> &AccountId {
        &self.account
    }

    async fn ask<T>(&self, job: impl FnOnce(oneshot::Sender<T>) -> Job) -> Result<T, Stopped> {
        let (reply, answer) = oneshot::channel();
        self.jobs.send(job(reply)).map_err(|_| Stopped)?;
        answer.await.map_err(|_| Stopped)
    }

    /// Lets the jobs already sent finish, then ends the thread and waits
    /// for it: a gesture in progress is done, or not started.
    pub async fn stop(&self) {
        let _ = self.jobs.send(Job::Stop);
        let thread = self.thread.lock().unwrap_or_else(|e| e.into_inner()).take();
        if let Some(thread) = thread {
            let account = self.account.clone();
            let joined = tokio::task::spawn_blocking(move || thread.join()).await;
            if !matches!(joined, Ok(Ok(()))) {
                tracing::error!(account = %account, "a writer thread ended badly");
            }
        }
    }
}

fn serve(mut store: Store, jobs: &mpsc::Receiver<Job>, seq: &Changed<'_>, pace: &Mutex<Pace>) {
    loop {
        let job = match jobs.recv_timeout(RESUME_EVERY) {
            Ok(job) => job,
            Err(RecvTimeoutError::Timeout) => {
                store.resume_if_space();
                continue;
            }
            Err(RecvTimeoutError::Disconnected) => return,
        };
        match job {
            Job::Status(reply) => {
                store.resume_if_space();
                let _ = reply.send(Shape {
                    state: store.state(),
                    messages: store.count(),
                });
            }
            Job::Gesture {
                who,
                gesture,
                settings,
                reply,
            } => {
                // One pace for every account: an agent's limit is its own,
                // whichever account it acts on.
                let mut pace = pace.lock().unwrap_or_else(|e| e.into_inner());
                let recorded =
                    store.record(&who, &gesture, &Now(&settings), &mut pace, Instant::now());
                drop(pace);
                seq.publish(&store);
                if recorded.is_ok() {
                    seq.outbox.ring();
                }
                match &recorded {
                    Ok(r) => tracing::info!(
                        record = r.id.0,
                        kind = gesture.kind.name(),
                        conversations = r.conversations,
                        messages = r.messages,
                        who = %who.actor,
                        "gesture recorded"
                    ),
                    Err(GestureError::Refused(refusal)) => tracing::info!(
                        kind = gesture.kind.name(),
                        who = %who.actor,
                        code = refusal.code(),
                        "gesture refused"
                    ),
                    Err(GestureError::Store(e)) => {
                        tracing::error!(error = %e, "recording a gesture")
                    }
                }
                let _ = reply.send(recorded);
            }
            Job::Undo {
                who,
                settings,
                reply,
            } => {
                let undone = store.undo(&who, &Now(&settings));
                seq.publish(&store);
                if undone.is_ok() {
                    seq.outbox.ring();
                }
                match &undone {
                    Ok(u) => tracing::info!(record = u.record.0, who = %who.actor, "undone"),
                    Err(GestureError::Store(e)) => tracing::error!(error = %e, "undoing"),
                    Err(GestureError::Refused(_)) => {}
                }
                let _ = reply.send(undone);
            }
            Job::Check(reply) => {
                let checked = store.check();
                seq.publish(&store);
                match &checked {
                    Ok(c) => tracing::info!(
                        messages = c.messages,
                        damaged = c.damaged.len(),
                        "store checked"
                    ),
                    Err(e) => tracing::error!(error = %e, "checking the store"),
                }
                let _ = reply.send(checked);
            }
            Job::Survey { facts, reply } => {
                let kept = store.sync_state().and_then(|mut state| {
                    state.survey = Some(facts);
                    store.set_sync_state(&state)?;
                    Ok(state.phase != CopyPhase::NotStarted)
                });
                if let Err(e) = &kept {
                    tracing::error!(error = %e, "keeping the survey");
                }
                let _ = reply.send(kept);
            }
            Job::StartCopy(reply) => {
                let started = store.sync_state().and_then(|mut state| {
                    if state.phase != CopyPhase::NotStarted {
                        return Ok(false);
                    }
                    state.phase = CopyPhase::Headers;
                    store.set_sync_state(&state).map(|()| true)
                });
                if let Err(e) = &started {
                    tracing::error!(error = %e, "starting the copy");
                }
                let _ = reply.send(started);
            }
            Job::NextAttachment(reply) => {
                let next = next_attachment(&mut store);
                seq.publish(&store);
                if let Err(e) = &next {
                    tracing::error!(error = %e, "finding an attachment to read");
                }
                let _ = reply.send(next);
            }
            Job::AttachmentText {
                id,
                status,
                text,
                apart,
                reply,
            } => {
                let set = store.set_attachment_text(id, status, text.as_deref(), apart);
                seq.publish(&store);
                if let Err(e) = &set {
                    tracing::error!(error = %e, "keeping an attachment's text");
                }
                let _ = reply.send(set);
            }
            Job::Run(job) => {
                job(&mut store);
                seq.publish(&store);
            }
            Job::Stop => return,
        }
    }
}

impl Storage for Writer {
    fn run<T, F>(&self, job: F) -> impl Future<Output = Result<T, Gone>> + Send + 'static
    where
        F: FnOnce(&mut Store) -> T + Send + 'static,
        T: Send + 'static,
    {
        let (reply, answer) = oneshot::channel();
        let queued = self
            .jobs
            .send(Job::Run(Box::new(move |store: &mut Store| {
                let _ = reply.send(job(store));
            })))
            .is_ok();
        async move {
            if !queued {
                return Err(Gone);
            }
            answer.await.map_err(|_| Gone)
        }
    }
}

/// The next attachment the worker can read. One too large is marked so at
/// once, and one whose message's file is damaged gets no text: neither is
/// sent to the worker.
fn next_attachment(store: &mut Store) -> Result<Option<ToRead>, StoreError> {
    loop {
        let Some(attachment) = store.next_pending_attachment()? else {
            return Ok(None);
        };
        if attachment.size > owl_extract::MAX_IN as u64 {
            store.set_attachment_text(
                attachment.id,
                TextStatus::TooLarge,
                None,
                Apart::default(),
            )?;
            continue;
        }
        match store.read_raw(attachment.message) {
            Ok(raw) => return Ok(Some(ToRead { attachment, raw })),
            Err(ReadError::Store(e)) => return Err(e),
            Err(e) => {
                tracing::warn!(
                    message = attachment.message.0,
                    error = %e,
                    "an attachment's message cannot be read: no text"
                );
                store.set_attachment_text(
                    attachment.id,
                    TextStatus::NoText,
                    None,
                    Apart::default(),
                )?;
            }
        }
    }
}

/// Who hears of the store's changes: subscribers, by the change feed's
/// last `seq`, and the attachments' queue.
struct Changed<'a> {
    seq: &'a watch::Sender<i64>,
    wake: &'a watch::Sender<()>,
    outbox: &'a Outbox,
}

impl Changed<'_> {
    /// Tells them, when the feed moved.
    fn publish(&self, store: &Store) {
        match store.last_seq() {
            Ok(last) => {
                let moved = self.seq.send_if_modified(|s| {
                    let moved = *s != last;
                    *s = last;
                    moved
                });
                if moved {
                    self.wake.send_replace(());
                }
            }
            Err(e) => tracing::error!(error = %e, "reading the change feed"),
        }
    }
}

/// Bytes the store takes on disk: its database and its files. Walks the
/// folder: run it off the event loop.
pub fn size_on_disk(dir: &Path) -> io::Result<u64> {
    use std::os::unix::fs::MetadataExt;
    let mut total = 0;
    let mut folders = vec![dir.to_owned()];
    while let Some(folder) = folders.pop() {
        for entry in fs::read_dir(&folder)? {
            let entry = entry?;
            let meta = entry.metadata()?;
            if meta.is_dir() {
                folders.push(entry.path());
            } else {
                total += meta.blocks() * 512;
            }
        }
    }
    Ok(total)
}
