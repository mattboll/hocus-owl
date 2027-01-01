//! One writer thread per store (foundations.md, section 4): it owns the
//! store's SQLite write connection; the rest sends it jobs through a
//! channel and gets owned answers back. After each job that writes, and
//! before its answer, it publishes the change feed's last `seq`, which
//! subscribers wake on, then a `gesture` event for each record whose state
//! or counts the job changed (triage.md, section 12), a `draft` event for
//! each draft and an `outbox` event for each entry it changed (writing.md,
//! section 12), whoever changed them: a request, the sync's senders, the
//! kill switch. The account's sync reaches its store through it too, as
//! owl-sync's [`Storage`].

use std::cell::RefCell;
use std::collections::HashMap;
use std::fs;
use std::io;
use std::path::{Path, PathBuf};
use std::sync::mpsc::{self, RecvTimeoutError};
use std::sync::{Arc, Mutex};
use std::thread::JoinHandle;
use std::time::{Duration, Instant};

use owl_link::{DraftEvent, Event, GestureEvent, Kinds, OutboxEvent};
use owl_store::{
    Apart, AttachmentId, Audience, Checked, CopyPhase, CurrentRights, GestureError, Moved, Options,
    Pace, PendingAttachment, ReadError, Record, RecordId, Recorded, Rights, Store, StoreError,
    StoreState, TargetState, TextStatus, Undone, Who,
};
use owl_sync::{Gone, Outbox, Post, Storage};
use owl_types::{AccountId, AgentsDo, DraftId, Gesture, OutboxId, OutboxState};
use tokio::sync::{broadcast, oneshot, watch};

/// How often a paused store looks for space again.
const RESUME_EVERY: Duration = Duration::from_secs(60);
/// When the user looked is written at most this often (daily-use.md,
/// section 7.2), and always before the writer stops.
const LOOKED_EVERY: Duration = Duration::from_secs(60);
/// `gesture`, `draft` and `outbox` events kept for a subscriber slow to
/// read them; past this it misses the oldest, and reads the rows' states
/// from the store anyway.
const STORE_EVENTS: usize = 1024;
/// Records, drafts and entries whose last event is remembered, so a job
/// that leaves one as it was tells nothing; past this the memory starts
/// again.
const REMEMBERED: usize = 4096;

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
pub(crate) struct Now<'a>(pub(crate) &'a Settings);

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
    /// Annuler: the latest record, or the one named.
    Undo {
        who: Who,
        record: Option<RecordId>,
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
        /// A calendar part's events (gmail-misses.md section 6.3).
        events: Vec<owl_types::invitation::Invitation>,
        reply: oneshot::Sender<Result<(), StoreError>>,
    },
    /// The sync's work on the store (owl-sync's [`Storage`]).
    Run(Box<dyn FnOnce(&mut Store) + Send>),
    /// The user looked, at this many milliseconds since the epoch: kept,
    /// and written when [`LOOKED_EVERY`] allows.
    Looked(i64),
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
    feed: watch::Receiver<Feed>,
    /// Rung once a record is made or undone: the account's sender sends it.
    outbox: Outbox,
    /// Rung once an outbox entry is written or moved: the outbox's sender
    /// looks again.
    post: Post,
    /// `gesture`, `draft` and `outbox` events, in the order of the
    /// changes.
    events: broadcast::Sender<Event>,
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
        let (feed_tx, feed) = watch::channel(Feed::default());
        let (opened_tx, opened) = oneshot::channel();
        let outbox = Outbox::default();
        let ring = outbox.clone();
        let post = Post::default();
        let posted = post.clone();
        let events = broadcast::Sender::new(STORE_EVENTS);
        let (id, folder, told) = (account.clone(), dir.to_owned(), events.clone());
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
                // No composer is on a draft of a store that opens: one
                // left open is a run's that ended, closed as its composer
                // would have (writing.md, section 4). Not closed, it stays
                // in Brouillons: nothing is lost.
                // An unsubscribing held when the last run stopped is taken
                // back: no one saw its toast end (gmail-misses.md 1.4).
                if let Err(e) = store.unsubscribes_at_start() {
                    tracing::error!(error = %e, "settling the unsubscribings left");
                }
                match store.close_open_drafts() {
                    Ok(0) => {}
                    Ok(drafts) => tracing::info!(drafts, "drafts left open: closed"),
                    Err(e) => tracing::error!(error = %e, "closing the drafts left open"),
                }
                let changed = Changed {
                    account: &id,
                    seq: &seq_tx,
                    feed: &feed_tx,
                    wake: &wake,
                    outbox: &ring,
                    post: &posted,
                    events: &told,
                    told: RefCell::default(),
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
                feed,
                outbox,
                post,
                events,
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

    /// The change feed's last `seq` and what moved when, followed.
    pub fn feed(&self) -> watch::Receiver<Feed> {
        self.feed.clone()
    }

    /// What the account's sender hears records by.
    pub fn outbox(&self) -> Outbox {
        self.outbox.clone()
    }

    /// What the account's outbox's sender hears entries by.
    pub fn post(&self) -> Post {
        self.post.clone()
    }

    /// The `gesture`, `draft` and `outbox` events from now on.
    pub fn events(&self) -> broadcast::Receiver<Event> {
        self.events.subscribe()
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
            record: None,
            settings,
            reply,
        })
        .await
    }

    /// Annuler on `record`, a notification's (daily-use.md, section 1.4).
    pub async fn undo_record(
        &self,
        who: Who,
        record: RecordId,
        settings: Settings,
    ) -> Result<Result<Undone, GestureError>, Stopped> {
        self.ask(|reply| Job::Undo {
            who,
            record: Some(record),
            settings,
            reply,
        })
        .await
    }

    /// The window opened `conversation` (from Spam: `spam`): read, Annuler
    /// skipping it.
    pub async fn opened(
        &self,
        conversation: owl_types::ConversationId,
        spam: bool,
    ) -> Result<Result<Recorded, GestureError>, Stopped> {
        let opened = self
            .run(move |store| store.record_opening(conversation, spam))
            .await
            .map_err(|Gone| Stopped);
        self.outbox.ring();
        opened
    }

    /// "Réessayer" on a refused record.
    pub async fn retry(
        &self,
        record: RecordId,
        settings: Settings,
    ) -> Result<Result<(), GestureError>, Stopped> {
        let retried = self
            .run(move |store| store.retry(record, &Now(&settings)))
            .await
            .map_err(|Gone| Stopped);
        self.outbox.ring();
        retried
    }

    /// "Laisser" on a refused record.
    pub async fn drop_refused(
        &self,
        record: RecordId,
        settings: Settings,
    ) -> Result<Result<(), GestureError>, Stopped> {
        self.run(move |store| store.drop_refused(record, &Now(&settings)))
            .await
            .map_err(|Gone| Stopped)
    }

    /// The names of the store's special mailboxes: the account's language
    /// on Gmail.
    pub async fn special_mailboxes(&self) -> Result<Result<Vec<String>, StoreError>, Stopped> {
        self.run(|store| store.special_mailboxes())
            .await
            .map_err(|Gone| Stopped)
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
        events: Vec<owl_types::invitation::Invitation>,
    ) -> Result<Result<(), StoreError>, Stopped> {
        self.ask(|reply| Job::AttachmentText {
            id,
            status,
            text,
            apart,
            events,
            reply,
        })
        .await
    }

    pub fn account(&self) -> &AccountId {
        &self.account
    }

    /// The user looked at `at` (milliseconds since the epoch, UTC): the
    /// store keeps it within a minute, and before the writer stops.
    pub fn looked(&self, at: i64) {
        let _ = self.jobs.send(Job::Looked(at));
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

fn serve(mut store: Store, jobs: &mpsc::Receiver<Job>, changed: &Changed<'_>, pace: &Mutex<Pace>) {
    let mut looked = Looked::default();
    loop {
        looked.keep(&mut store, false);
        let job = match jobs.recv_timeout(looked.wait().min(RESUME_EVERY)) {
            Ok(job) => job,
            Err(RecvTimeoutError::Timeout) => {
                store.resume_if_space();
                continue;
            }
            Err(RecvTimeoutError::Disconnected) => {
                looked.keep(&mut store, true);
                return;
            }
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
                changed.publish(&store);
                if recorded.is_ok() {
                    changed.outbox.ring();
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
                record,
                settings,
                reply,
            } => {
                let undone = match record {
                    Some(record) => store.undo_record(&who, &Now(&settings), record),
                    None => store.undo(&who, &Now(&settings)),
                };
                changed.publish(&store);
                if undone.is_ok() {
                    changed.outbox.ring();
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
                changed.publish(&store);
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
                changed.publish(&store);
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
                events,
                reply,
            } => {
                let set = store.set_attachment_read(id, status, text.as_deref(), apart, &events);
                changed.publish(&store);
                if let Err(e) = &set {
                    tracing::error!(error = %e, "keeping an attachment's text");
                }
                let _ = reply.send(set);
            }
            Job::Run(job) => {
                job(&mut store);
                changed.publish(&store);
            }
            Job::Looked(at) => looked.at = looked.at.max(Some(at)),
            Job::Stop => {
                looked.keep(&mut store, true);
                return;
            }
        }
    }
}

/// When the user last looked, as the writer was told it, and when it last
/// wrote it.
#[derive(Default)]
struct Looked {
    at: Option<i64>,
    written: Option<i64>,
    written_at: Option<Instant>,
}

impl Looked {
    /// How long until the look told can be written; a long while when it
    /// is written already.
    fn wait(&self) -> Duration {
        match self.written_at {
            _ if self.at <= self.written => Duration::MAX,
            None => Duration::ZERO,
            Some(at) => LOOKED_EVERY.saturating_sub(at.elapsed()),
        }
    }

    /// Writes the look told when its minute allows, or now when the
    /// writer stops.
    fn keep(&mut self, store: &mut Store, stopping: bool) {
        let Some(at) = self.at else { return };
        if self.at <= self.written || (!stopping && !self.wait().is_zero()) {
            return;
        }
        match store.set_looked_at(at) {
            Ok(()) => self.written = Some(at),
            Err(e) => tracing::error!(error = %e, "keeping when the user looked"),
        }
        self.written_at = Some(Instant::now());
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
/// last `seq` and by `gesture`, `draft` and `outbox` events, and the
/// attachments' queue.
struct Changed<'a> {
    account: &'a AccountId,
    seq: &'a watch::Sender<i64>,
    feed: &'a watch::Sender<Feed>,
    wake: &'a watch::Sender<()>,
    outbox: &'a Outbox,
    post: &'a Post,
    events: &'a broadcast::Sender<Event>,
    told: RefCell<Told>,
}

/// The change feed as subscribers follow it: its last `seq`, and the last
/// at which each kind moved, and something a person waits to see
/// (smoothness.md, section 1.3).
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq)]
pub struct Feed {
    pub seq: i64,
    rows: i64,
    flags: i64,
    content: i64,
    prompt: i64,
}

impl Feed {
    /// What moved after `told`.
    pub fn since(&self, told: i64) -> Kinds {
        Kinds {
            rows: self.rows > told,
            flags: self.flags > told,
            content: self.content > told,
        }
    }

    /// Whether a new mail, a gesture's result or an undo came after
    /// `told`: no pace holds it.
    pub fn prompt_since(&self, told: i64) -> bool {
        self.prompt > told
    }

    fn moved(&mut self, last: i64, moved: Moved) {
        self.seq = last;
        for (on, at) in [
            (moved.rows, &mut self.rows),
            (moved.flags, &mut self.flags),
            (moved.content, &mut self.content),
            (moved.prompt, &mut self.prompt),
        ] {
            if on {
                *at = last;
            }
        }
    }
}

/// What the events have said: from which `seq` on the feed is still to
/// read, and each record's, draft's and entry's last event.
#[derive(Default)]
struct Told {
    /// `None` until the store's first publish: what happened before this
    /// process is no news.
    seq: Option<i64>,
    records: Remembered<RecordId, GestureEvent>,
    drafts: Remembered<DraftId, DraftEvent>,
    entries: Remembered<OutboxId, OutboxEvent>,
}

/// Each one's last event.
struct Remembered<K, E>(HashMap<K, E>);

impl<K, E> Default for Remembered<K, E> {
    fn default() -> Self {
        Remembered(HashMap::new())
    }
}

impl<K: std::hash::Hash + Eq, E: PartialEq + Clone> Remembered<K, E> {
    /// Whether `event` is news: not what `key` last told.
    fn news(&mut self, key: K, event: &E) -> bool {
        if self.0.get(&key) == Some(event) {
            return false;
        }
        if self.0.len() >= REMEMBERED {
            self.0.clear();
        }
        self.0.insert(key, event.clone());
        true
    }
}

impl Changed<'_> {
    /// Tells them, when the feed moved; the outbox's sender, when it
    /// names an outbox entry.
    fn publish(&self, store: &Store) {
        match store.last_seq() {
            Ok(last) => {
                let before = *self.seq.borrow();
                let moved = self.seq.send_if_modified(|s| {
                    let moved = *s != last;
                    *s = last;
                    moved
                });
                if moved {
                    self.feed_moved(store, before, last);
                    self.wake.send_replace(());
                    match store.outbox_changed_since(before) {
                        Ok(true) => self.post.ring(),
                        Ok(false) => {}
                        Err(e) => tracing::error!(error = %e, "reading the outbox's changes"),
                    }
                }
                self.tell(store, last);
            }
            Err(e) => tracing::error!(error = %e, "reading the change feed"),
        }
    }

    /// What moved after `before`, kept by kind for the subscribers. The
    /// store's first publish names no kind: what came before this process
    /// is anything.
    fn feed_moved(&self, store: &Store, before: i64, last: i64) {
        let moved = if self.told.borrow().seq.is_none() {
            Moved::ALL
        } else {
            store.moved_since(before).unwrap_or_else(|e| {
                tracing::error!(error = %e, "reading what the change feed moved");
                Moved::ALL
            })
        };
        self.feed.send_modify(|feed| feed.moved(last, moved));
    }

    /// The events of what the feed names since the last publish: records,
    /// then drafts, then the outbox's entries, each when it is not what
    /// was last told of it.
    fn tell(&self, store: &Store, last: i64) {
        let mut told = self.told.borrow_mut();
        let Some(after) = told.seq.replace(last) else {
            return;
        };
        if last <= after {
            return;
        }
        self.tell_gestures(store, after, &mut told.records);
        self.tell_drafts_and_entries(store, after, &mut told);
    }

    /// A `gesture` event for each record the feed names after `after`,
    /// when its state or its counts are not what was last told.
    fn tell_gestures(
        &self,
        store: &Store,
        after: i64,
        told: &mut Remembered<RecordId, GestureEvent>,
    ) {
        let records = match store.records_changed_since(after) {
            Ok(records) => records,
            Err(e) => {
                tracing::error!(error = %e, "reading the records changed");
                return;
            }
        };
        for id in records {
            let record = match store.record_of(id) {
                Ok(Some(record)) => record,
                Ok(None) => continue,
                Err(e) => {
                    tracing::error!(record = id.0, error = %e, "reading a record changed");
                    continue;
                }
            };
            let event = gesture_event(self.account, &record);
            if told.news(id, &event) {
                // Nobody following is no error: the rows read the store.
                let _ = self.events.send(Event::Gesture(Box::new(event)));
            }
        }
    }

    /// A `draft` event for each draft, and an `outbox` event for each
    /// entry, the feed names after `after`, when not what was last told.
    fn tell_drafts_and_entries(&self, store: &Store, after: i64, told: &mut Told) {
        let (drafts, entries) = match store.drafts_and_entries_changed_since(after) {
            Ok(changed) => changed,
            Err(e) => {
                tracing::error!(error = %e, "reading the drafts changed");
                return;
            }
        };
        for id in drafts {
            match store.draft(id) {
                Ok(Some(draft)) => {
                    let server = store.draft_server(id).unwrap_or_else(|e| {
                        tracing::error!(draft = id.0, error = %e, "reading a draft's server side");
                        None
                    });
                    let event = draft_event(self.account, &draft, server.unwrap_or_default());
                    if told.drafts.news(id, &event) {
                        let _ = self.events.send(Event::Draft(Box::new(event)));
                    }
                }
                Ok(None) => {}
                Err(e) => tracing::error!(draft = id.0, error = %e, "reading a draft changed"),
            }
        }
        for id in entries {
            match store.outbox_entry(id) {
                Ok(Some(entry)) => {
                    let event = outbox_event(self.account, &entry);
                    if told.entries.news(id, &event) {
                        let _ = self.events.send(Event::Outbox(Box::new(event)));
                    }
                }
                Ok(None) => {}
                Err(e) => tracing::error!(entry = id.0, error = %e, "reading an entry changed"),
            }
        }
    }
}

/// A draft as its `draft` event says it.
fn draft_event(
    account: &AccountId,
    draft: &owl_store::Draft,
    server: owl_store::DraftServer,
) -> DraftEvent {
    DraftEvent {
        account: account.clone(),
        draft: draft.id.0,
        state: draft.state,
        saved_at: crate::reading::utc(draft.saved_at),
        words: None,
        kept_here: server.kept_here.map(|why| match why {
            owl_store::KeptHere::Quota => owl_link::KeptHere::Quota,
            owl_store::KeptHere::Day => owl_link::KeptHere::Day,
        }),
        elsewhere_at: server
            .elsewhere
            .map(|other| crate::reading::utc(other.saved_at)),
    }
}

/// An entry as its `outbox` event says it: held, with the undo delay.
fn outbox_event(account: &AccountId, entry: &owl_store::OutboxEntry) -> OutboxEvent {
    OutboxEvent {
        account: account.clone(),
        entry: entry.id.0,
        draft: entry.draft.0,
        state: entry.state,
        hold_ms: (entry.state == OutboxState::Held).then(crate::drafts::hold_ms),
        words: entry.words.clone(),
        sent_copy: Some(entry.sent_copy),
        from: Some(entry.from.clone()),
        copy_from: entry.copy_from.clone(),
    }
}

/// A record as its `gesture` event says it.
fn gesture_event(account: &AccountId, record: &Record) -> GestureEvent {
    let count = |state| record.count(state) as u64;
    GestureEvent {
        account: account.clone(),
        record: record.id.0,
        kind: record.kind,
        who: record.who.actor.clone(),
        conversations: record.conversations as u64,
        state: record.state,
        done: count(TargetState::Done),
        moot: count(TargetState::Moot),
        refused: count(TargetState::Refused),
        words: record.words.clone(),
        draft: record.draft.map(|d| d.0),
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

#[cfg(test)]
mod tests {
    use std::time::Duration;

    use owl_harness::Bench;
    use owl_store::{Outcome, TargetResult};
    use owl_types::{Actor, GestureKind, LocalId, RecordState};

    use super::*;

    fn settings() -> Settings {
        Box::new(|| Allowed {
            name: "Travail".to_owned(),
            agents_on: true,
            agents_do: AgentsDo::Tidy,
            agents_read: Audience::User,
        })
    }

    /// The sender's work through the writer, as owl-sync's will be: each
    /// job a `gesture` event when it moved the record.
    async fn sender(writer: &Writer, record: RecordId, result: Option<TargetResult>) {
        writer
            .run(move |store| {
                store.begin(record).unwrap().unwrap();
                if let Some(result) = result {
                    let outcome = Outcome {
                        message: LocalId(1),
                        result,
                        sent_to: None,
                        modseq: None,
                    };
                    store.settle(record, &[outcome]).unwrap().unwrap();
                }
            })
            .await
            .unwrap();
    }

    async fn next(events: &mut broadcast::Receiver<Event>) -> GestureEvent {
        let event = tokio::time::timeout(Duration::from_secs(10), events.recv())
            .await
            .expect("an event in time")
            .expect("the writer's events");
        match event {
            Event::Gesture(event) => *event,
            other => panic!("not a gesture's event: {other:?}"),
        }
    }

    /// Triage.md, section 12: a gesture's events in order, sent, refused,
    /// sent again, done, then undone, each with who and its counts; a job
    /// that changes no record tells nothing.
    #[tokio::test(flavor = "current_thread")]
    async fn a_gesture_s_events_follow_its_states_in_order() {
        let bench = Bench::new();
        bench.seed("travail", 2);
        let account = owl_harness::id("travail");
        let (wake, _) = watch::channel(());
        let writer = Writer::start(&account, &bench.store_dir("travail"), Arc::default(), wake)
            .ready()
            .await
            .unwrap();
        let mut events = writer.events();
        let archive = Gesture::on_messages(GestureKind::Archive, vec![LocalId(1)]);
        let recorded = writer
            .gesture(Who::user(), archive, settings())
            .await
            .unwrap()
            .unwrap();
        let id = recorded.id;
        let states = |e: &GestureEvent| (e.record, e.state, e.done, e.moot, e.refused);

        let e = next(&mut events).await;
        assert_eq!(
            (e.kind, e.who.clone(), e.conversations, e.account.clone()),
            (GestureKind::Archive, Actor::User, 1, account.clone())
        );
        assert_eq!(states(&e), (id.0, RecordState::Waiting, 0, 0, 0));
        // Sent, then refused in the server's words.
        sender(&writer, id, None).await;
        assert_eq!(
            states(&next(&mut events).await),
            (id.0, RecordState::Sending, 0, 0, 0)
        );
        let refused = TargetResult::Refused("[CANNOT] Not now".to_owned());
        writer
            .run(move |store| {
                let outcome = Outcome {
                    message: LocalId(1),
                    result: refused,
                    sent_to: None,
                    modseq: None,
                };
                store.settle(id, &[outcome]).unwrap().unwrap();
            })
            .await
            .unwrap();
        let e = next(&mut events).await;
        assert_eq!(states(&e), (id.0, RecordState::Refused, 0, 0, 1));
        assert_eq!(e.words.as_deref(), Some("[CANNOT] Not now"));
        // A job that moves no record says nothing.
        writer.check().await.unwrap().unwrap();
        // Réessayer: waiting again, then sent and done.
        writer.retry(id, settings()).await.unwrap().unwrap();
        let e = next(&mut events).await;
        assert_eq!(
            (states(&e), e.words),
            ((id.0, RecordState::Waiting, 0, 0, 0), None)
        );
        sender(&writer, id, Some(TargetResult::Done)).await;
        assert_eq!(
            states(&next(&mut events).await),
            (id.0, RecordState::Done, 1, 0, 0),
            "begin and settle in one job: one event, the state it ends in"
        );
        // Annuler: the record undone, then its undo, waiting.
        let undone = writer.undo(Who::user(), settings()).await.unwrap().unwrap();
        assert_eq!(undone.record, id);
        assert_eq!(
            states(&next(&mut events).await),
            (id.0, RecordState::Undone, 1, 0, 0)
        );
        let e = next(&mut events).await;
        assert_eq!(
            (e.kind, e.state, e.conversations),
            (GestureKind::MoveToInbox, RecordState::Waiting, 1)
        );
        assert!(e.record > id.0);
        assert!(
            events.try_recv().is_err(),
            "nothing more: {:?}",
            events.try_recv()
        );
        writer.stop().await;
    }
}
