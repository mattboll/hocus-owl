//! The sender (triage.md section 3): each account's records sent to its
//! server in the order they were made, one at a time, over the gesture
//! session the account holds (the *watch* connection, or an on-demand
//! account's one), as deltas, never states (SYNC-40).
//!
//! A record's targets are its messages by stable identity; their UIDs are
//! resolved from the store now, never recorded earlier (SYNC-41). The
//! server is read first: what is already as the record wants is done (or,
//! for an undo, the phone's, and left alone), what is gone is moot
//! (SYNC-05), and only the rest is sent, adds before removes, in chunks of
//! [`CHUNK`] UIDs, each chunk's step committed before the next (SYNC-06).
//! An undo sends with `UNCHANGEDSINCE` the MODSEQ just read, and decides
//! again, once, on `[MODIFIED]` (SYNC-40). The untagged `FETCH` answers
//! are written to the store as the server's word when the record settles.
//!
//! A command cut before its answer leaves the record `checking`: the next
//! session reads the server before anything is sent again, and the third
//! such round gives up (SYNC-14). A `NO` refuses the targets it names, in
//! the server's words, the rest going on; a limit, an unavailable server or
//! a refused sign-in leaves the record waiting, and the account's runner
//! says why.
//!
//! On a plain server, leaving the inbox is a move (`UID MOVE`, or without
//! MOVE a copy checked by `COPYUID`, then `\Deleted` and `UID EXPUNGE` of
//! exactly those UIDs: SYNC-04) to the archive folder, which the first
//! Ranger creates when the server has none, or to a Plus tard day's
//! folder, created when missing; moves need UIDPLUS.
//!
//! A Plus tard return (a record of origin `later`) is decided as an undo,
//! and more: a message whose Plus tard labels are all gone from the server
//! is left alone, whatever else changed (the phone dealt with it). Once
//! nothing waits, on Gmail, the past days' labels hocus-owl created are
//! removed where `STATUS` says they are empty ([`Sender::tidying`]).
//!
//! The Trash has its own path ([`trash`]): moves to and from `\Trash`, and
//! Spam's two gestures the same way, to and from `\Junk`. So
//! has a plain server's copy in Envoyés of what the outbox sent
//! ([`copies`]), appended before the records when the runner asks for it.

use std::collections::{BTreeMap, BTreeSet, HashMap};
use std::sync::{Arc, Mutex};

use owl_imap::{
    Archive, Deleted, Delta, Fetched, Flag, GestureSession, Item, Kind, Label, uid_set,
};
use owl_store::{
    Answer, Answered, Attribute, Outcome, Place, Record, RecordId, RecordState, StoreError,
    TargetResult, TargetState,
};
use owl_types::{GestureKind, LocalId, Origin, OutboxId, Uid, UidValidity, later_day, later_label};
use tokio::sync::watch;

use crate::copy::CopyError;
use crate::storage::Storage;

mod copies;
mod drafts;
pub use drafts::{Watched, check_draft_base};
mod trash;

/// At most this many UIDs in one command (section 3).
pub(crate) const CHUNK: usize = 500;

/// Rounds without an answer before hocus-owl gives up knowing (section 3).
const ROUNDS: u32 = 3;

/// Tells the account's runner a record was made, undone or retried: it
/// sends within seconds. Cloned, it is the same.
#[derive(Debug, Clone)]
pub struct Outbox(Arc<watch::Sender<u64>>);

impl Default for Outbox {
    fn default() -> Self {
        Outbox(Arc::new(watch::Sender::new(0)))
    }
}

impl Outbox {
    /// A record waits.
    pub fn ring(&self) {
        self.0.send_modify(|n| *n = n.wrapping_add(1));
    }

    /// A listener: changed each time the outbox rings.
    pub(crate) fn listen(&self) -> watch::Receiver<u64> {
        self.0.subscribe()
    }
}

/// How sending ended, when the session may go on.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Sent {
    /// Nothing waits any more.
    All,
    /// The session's rules are no longer the settings' (what hocus-owl owns
    /// was named anew): the rest waits for a session opened again.
    Stale,
}

/// Sends an account's records over its gesture sessions.
pub struct Sender<'s, S> {
    storage: &'s S,
    /// The mailbox the session holds selected, on the wire.
    selected: Mutex<Option<String>>,
    /// The archive folder was created in this sending.
    archive_made: Mutex<bool>,
    /// The Plus tard folders made or found in this sending: their names on
    /// the wire, by label.
    later_made: Mutex<BTreeMap<String, String>>,
    /// Today, here (`YYYY-MM-DD`): the past days' labels hocus-owl created
    /// are removed once nothing waits. `None`: not in this sending.
    today: Option<String>,
    /// Whether the session's rules are still the settings', asked before
    /// each record.
    fresh: Option<&'s (dyn Fn() -> bool + Sync)>,
    /// Whether an entry's copy may be appended now: one the server
    /// refused waits for its time ([`Sender::copying`]). `None`: no copy
    /// in this sending.
    copy_due: Option<&'s (dyn Fn(OutboxId) -> bool + Sync)>,
    /// The entries whose copy the server refused in this sending.
    copies_refused: Mutex<Vec<OutboxId>>,
}

/// What a session tells of the server.
struct Server {
    gmail: bool,
    moves: bool,
    uidplus: bool,
    condstore: bool,
    /// The archive folder on a plain server.
    archive: Option<Archive>,
    /// `\Trash` and Gmail's `\All`, on the wire.
    trash: Option<String>,
    all: Option<String>,
    /// `\Junk`, where the server has MOVE and UIDPLUS (spam.md).
    junk: Option<String>,
    /// Gmail, or "the server": hocus-owl's own words say who.
    service: &'static str,
}

/// One record's sending: what each of its sends reads besides its
/// targets, and the steps it committed so far.
struct Pass<'a> {
    server: &'a Server,
    id: RecordId,
    /// An undo, or a return: a store waits on the modseq it read
    /// (`UNCHANGEDSINCE`).
    undo: bool,
    /// The record's steps committed in this sending (SYNC-06).
    step: u32,
}

/// Targets by their index among a record's, each at its place.
type Members = Vec<(usize, Uid)>;

/// One target on its way.
#[derive(Debug, Clone)]
struct Run {
    message: LocalId,
    /// The attributes the record changes, and the value each was.
    before: BTreeMap<Attribute, bool>,
    /// What is still to send: each attribute and the value it is to get.
    want: BTreeMap<Attribute, bool>,
    places: Vec<Place>,
    /// A copy a move without MOVE made, kept by its step (SYNC-04).
    copied: Option<Uid>,
    /// Its Message-ID, on a plain server: found again where a move took it
    /// when the move's answer was lost.
    message_id: Option<String>,
    /// As the server answered it: flags, labels, a move.
    answer: Answer,
    modseq: Option<u64>,
    sent_to: Option<Uid>,
    /// Something of it was applied in this sending.
    applied: bool,
    result: Option<TargetResult>,
}

/// One message as read on the server.
#[derive(Debug, Clone, Default)]
struct Now {
    seen: bool,
    inbox: bool,
    trash: bool,
    junk: bool,
    /// Gmail's labels (system ones but `\Inbox` left as they are), or a
    /// plain server's keywords and the folders it is in.
    names: BTreeSet<String>,
    flags: Option<Vec<String>>,
    labels: Option<Vec<String>>,
    modseq: Option<u64>,
    /// The place `flags`, `labels` and `modseq` were read at.
    read_at: Option<Uid>,
    /// Where it was found.
    at: Vec<Uid>,
}

impl Now {
    fn get(&self, attribute: &Attribute) -> bool {
        match attribute {
            Attribute::Seen => self.seen,
            Attribute::Inbox => self.inbox,
            Attribute::Trash => self.trash,
            Attribute::Junk => self.junk,
            Attribute::Label(name) => self.names.contains(name),
        }
    }
}

/// Why a command did not do its work.
enum Failure {
    /// The server said no, in these words: those targets refused.
    Refused(String),
    /// Answered without doing it (a limit, unavailable, a sign-in): the
    /// record waits, and the runner says why.
    Wait(owl_imap::Error),
    /// Cut before the answer: the command may have been done.
    Cut(owl_imap::Error),
    /// Ours: the guard would not write it, or a misuse. The account goes
    /// to `error`.
    Bug(owl_imap::Error),
}

fn failure(error: owl_imap::Error, said: Option<String>) -> Failure {
    match error.kind() {
        Kind::No { .. } | Kind::Nonexistent => {
            Failure::Refused(said.unwrap_or_else(|| "the server said no".to_owned()))
        }
        Kind::Limited
        | Kind::Unavailable
        | Kind::TooManyConnections
        | Kind::AuthenticationFailed
        | Kind::AppPasswordRequired
        | Kind::ImapDisabled => Failure::Wait(error),
        Kind::Offline(_) | Kind::DeadLink | Kind::Closed | Kind::Tls | Kind::Unreadable => {
            Failure::Cut(error)
        }
        Kind::Bad
        | Kind::Refused { .. }
        | Kind::Misuse(_)
        | Kind::NotLoopback
        | Kind::Certificate => Failure::Bug(error),
    }
}

/// How one record's sending stopped before its end.
enum Stop {
    /// The server refused what the record needs first (its mailbox): the
    /// record is refused in these words, and the next goes on.
    Refuse(String),
    /// Back to waiting: nothing in flight. `Some` when the session ends.
    Requeue(Option<CopyError>),
    /// A command left without its answer: the record is checked next time.
    Uncertain(CopyError),
    /// Ours: the record's targets refused, the account in `error`.
    Bug(owl_imap::Error),
    /// The store.
    Store(CopyError),
}

impl From<CopyError> for Stop {
    fn from(e: CopyError) -> Stop {
        Stop::Store(e)
    }
}

/// A target refused because the server moves without UIDPLUS: nothing
/// would say where the mail went.
const NO_UIDPLUS: &str = "this server cannot move mail safely (it has no UIDPLUS)";
/// A copy whose `COPYUID` did not name it: never expunged from where it is.
const NO_COPYUID: &str = "the server did not say where it copied this message";
/// All Mail's special use.
const ALL: &str = "\\All";
const JUNK: &str = "\\Junk";

impl<S> std::fmt::Debug for Sender<'_, S> {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_struct("Sender").finish_non_exhaustive()
    }
}

impl<'s, S: Storage> Sender<'s, S> {
    pub fn new(storage: &'s S) -> Self {
        Sender {
            storage,
            selected: Mutex::new(None),
            archive_made: Mutex::new(false),
            later_made: Mutex::new(BTreeMap::new()),
            today: None,
            fresh: None,
            copy_due: None,
            copies_refused: Mutex::new(Vec::new()),
        }
    }

    /// Appends, first, the copies in Envoyés a plain server's account owes
    /// (opening.md section 3.2), each when `due` says it may go:
    /// [`Sender::copies_refused`] tells which the server refused.
    pub fn copying(mut self, due: &'s (dyn Fn(OutboxId) -> bool + Sync)) -> Self {
        self.copy_due = Some(due);
        self
    }

    /// The entries whose copy the server refused in this sending, taken:
    /// each is tried again later, never at once.
    pub fn copies_refused(&self) -> Vec<OutboxId> {
        std::mem::take(
            &mut *self
                .copies_refused
                .lock()
                .unwrap_or_else(|e| e.into_inner()),
        )
    }

    /// Once nothing waits, on Gmail, removes the Plus tard labels hocus-owl
    /// created for days before `today` (`YYYY-MM-DD`, here) that `STATUS`
    /// says are empty (triage.md section 12, "Safety", case 1).
    pub fn tidying(mut self, today: Option<String>) -> Self {
        self.today = today;
        self
    }

    /// Asks `fresh` before each record whether the session still holds the
    /// rules the settings give: when not, sending stops ([`Sent::Stale`]).
    pub fn while_fresh(mut self, fresh: &'s (dyn Fn() -> bool + Sync)) -> Self {
        self.fresh = Some(fresh);
        self
    }

    fn selected(&self) -> std::sync::MutexGuard<'_, Option<String>> {
        self.selected.lock().unwrap_or_else(|e| e.into_inner())
    }

    async fn unselect(&self, session: &mut GestureSession) -> Result<(), owl_imap::Error> {
        *self.selected() = None;
        session.unselect().await
    }

    async fn store<T: Send + 'static>(
        &self,
        job: impl FnOnce(&mut owl_store::Store) -> Result<T, StoreError> + Send + 'static,
    ) -> Result<T, CopyError> {
        Ok(self.storage.run(job).await??)
    }

    /// The record's next step committed, with the copies it made: a kill
    /// after it resumes past it (SYNC-06).
    async fn step_done(
        &self,
        id: RecordId,
        step: &mut u32,
        copied: Vec<(LocalId, Uid)>,
    ) -> Result<(), CopyError> {
        *step += 1;
        let n = *step;
        self.store(move |s| s.step_done(id, n, &copied)).await
    }

    /// Sends every record waiting or to check, in order, until none is
    /// left or one waits that is not sent yet. The session is left with no
    /// mailbox selected. An error ends the session: the runner handles it
    /// as the copy's (SYNC-52); the record in flight is waiting again, or
    /// to check.
    pub async fn send(&self, session: &mut GestureSession) -> Result<Sent, CopyError> {
        let server = Server {
            gmail: session.read().is_gmail(),
            moves: session.read().has("MOVE"),
            uidplus: session.read().has("UIDPLUS"),
            condstore: session.read().condstore(),
            archive: session.archive().cloned(),
            trash: session.trash().map(str::to_owned),
            all: session.all_mail().map(str::to_owned),
            junk: session.junk().map(str::to_owned),
            service: if session.read().is_gmail() {
                "Gmail"
            } else {
                "the server"
            },
        };
        let (moves, uidplus) = (server.moves, server.uidplus);
        let drafts_go = session.drafts().is_some();
        self.store(move |s| {
            s.server_can(moves, uidplus)?;
            s.set_server_drafts(drafts_go)
        })
        .await?;
        if let Some(due) = self.copy_due
            && !server.gmail
            && self.copies(session, due).await? == copies::Copied::Stale
        {
            return Ok(Sent::Stale);
        }
        loop {
            let list = self.store(|s| s.to_send()).await?;
            if list.is_empty() {
                if let (true, Some(today)) = (server.gmail, &self.today) {
                    self.tidy(session, today).await?;
                }
                return Ok(Sent::All);
            }
            for (id, state) in list {
                if self.fresh.is_some_and(|fresh| !fresh()) {
                    let _ = self.unselect(session).await;
                    return Ok(Sent::Stale);
                }
                let record = self.store(move |s| s.record_of(id)).await?;
                let Some(record) = record else { continue };
                if !matches!(record.state, RecordState::Waiting | RecordState::Checking) {
                    continue;
                }
                let record = match state {
                    RecordState::Checking => self.store(move |s| s.take_up(id)).await?,
                    _ => self.store(move |s| s.begin(id)).await?,
                };
                let Some(record) = record else { continue };
                let sending = match record.kind.names_a_draft() {
                    true => self.draft(session, &server, &record).await,
                    false => self.one(session, &server, &record).await,
                };
                match sending {
                    Ok(()) => {}
                    Err(Stop::Refuse(words)) => {
                        tracing::info!(record = id.0, "the server refused what the record needs");
                        self.store(move |s| s.give_up(id, &words)).await?;
                    }
                    Err(stop) => {
                        *self.selected() = None;
                        return Err(self.stopped(session, &server, id, stop).await);
                    }
                }
            }
            self.unselect(session).await?;
        }
    }

    /// The record's sending stopped: it waits again, or is checked next
    /// time, or, ours, is refused; what ends the session.
    async fn stopped(
        &self,
        session: &mut GestureSession,
        server: &Server,
        id: RecordId,
        stop: Stop,
    ) -> CopyError {
        match stop {
            Stop::Requeue(error) => {
                if let Err(e) = self.store(move |s| s.requeue(id)).await {
                    return e;
                }
                error.unwrap_or(CopyError::Unusable("a record sent back without a reason"))
            }
            Stop::Uncertain(error) => {
                let words = format!("Hocus Owl could not tell whether {} did it", server.service);
                let gave_up = self
                    .store(move |s| {
                        s.uncertain(id)?;
                        if s.rounds(id)? >= ROUNDS {
                            s.give_up(id, &words)?;
                            return Ok(true);
                        }
                        Ok(false)
                    })
                    .await;
                match gave_up {
                    Ok(true) => tracing::warn!(
                        record = id.0,
                        "three rounds without an answer: the record is refused"
                    ),
                    Ok(false) => tracing::info!(record = id.0, "cut before its answer: checking"),
                    Err(e) => return e,
                }
                error
            }
            Stop::Bug(error) => {
                tracing::error!(record = id.0, %error, "a gesture Hocus Owl would not send");
                let words = format!("Hocus Owl did not send this: {error}");
                let _ = session.said();
                if let Err(e) = self.store(move |s| s.give_up(id, &words)).await {
                    return e;
                }
                CopyError::Imap(error)
            }
            Stop::Store(e) => {
                // Checked at the next try, if the store takes it; else at
                // the next start (S30).
                let _ = self.storage.run(move |s| s.uncertain(id)).await;
                e
            }
            Stop::Refuse(words) => {
                if let Err(e) = self.store(move |s| s.give_up(id, &words)).await {
                    return e;
                }
                CopyError::Unusable("a record refused")
            }
        }
    }

    /// One record, from its targets as the store holds them to its
    /// outcomes settled.
    async fn one(
        &self,
        session: &mut GestureSession,
        server: &Server,
        record: &Record,
    ) -> Result<(), Stop> {
        let id = record.id;
        let messages: Vec<LocalId> = record
            .targets
            .iter()
            .filter(|t| t.state == TargetState::Waiting)
            .map(|t| t.message)
            .collect();
        let places = {
            let messages = messages.clone();
            self.store(move |s| s.places_of(&messages)).await?
        };
        let mut ids = if server.gmail {
            HashMap::new()
        } else {
            let messages = messages.clone();
            self.store(move |s| s.message_ids(&messages)).await?
        };
        let mut runs: Vec<Run> = record
            .targets
            .iter()
            .filter(|t| t.state == TargetState::Waiting)
            .map(|t| Run {
                message: t.message,
                before: t.before.clone(),
                want: BTreeMap::new(),
                places: places.get(&t.message).cloned().unwrap_or_default(),
                copied: t.sent_to.clone(),
                message_id: ids.remove(&t.message),
                answer: Answer::default(),
                modseq: None,
                sent_to: None,
                applied: false,
                result: None,
            })
            .collect();
        // An undo, or a return, decides from the server's state: what is no
        // longer as the record found it is the phone's (section 2).
        let returning = record.who.origin == Origin::Later;
        let undo = record.undoes.is_some() || returning;
        let deciding = undo && record.state == RecordState::Sending;
        if matches!(
            record.kind,
            GestureKind::Trash | GestureKind::Untrash | GestureKind::Spam | GestureKind::NotSpam
        ) {
            self.trash(session, server, record, &mut runs, deciding)
                .await?;
        } else {
            self.read(session, server, &mut runs, deciding, returning)
                .await
                .map_err(|f| self.stop(f, false))?;
            let mut pass = Pass {
                server,
                id,
                undo,
                step: 0,
            };
            if server.gmail {
                self.gmail(session, &mut pass, &mut runs).await?;
            } else {
                self.plain(session, &mut pass, &mut runs).await?;
            }
        }
        let answered: Vec<Answered> = runs
            .into_iter()
            .map(|run| {
                let result = run.result.unwrap_or(if run.applied || !deciding {
                    TargetResult::Done
                } else {
                    TargetResult::Moot
                });
                Answered {
                    outcome: Outcome {
                        message: run.message,
                        sent_to: match result {
                            TargetResult::Done => run.sent_to,
                            _ => None,
                        },
                        modseq: run.modseq,
                        result,
                    },
                    answer: run.answer,
                }
            })
            .collect();
        let (done, moot, refused) =
            answered
                .iter()
                .fold((0, 0, 0), |(d, m, r), a| match a.outcome.result {
                    TargetResult::Done => (d + 1, m, r),
                    TargetResult::Moot => (d, m + 1, r),
                    TargetResult::Refused(_) => (d, m, r + 1),
                });
        self.store(move |s| s.settle_answered(id, &answered))
            .await?;
        tracing::info!(
            record = id.0,
            kind = record.kind.name(),
            done,
            moot,
            refused,
            "record sent"
        );
        Ok(())
    }

    fn stop(&self, failure: Failure, in_flight: bool) -> Stop {
        match failure {
            Failure::Refused(words) => Stop::Refuse(words),
            Failure::Wait(e) => Stop::Requeue(Some(CopyError::Imap(e))),
            Failure::Cut(e) if in_flight => Stop::Uncertain(CopyError::Imap(e)),
            Failure::Cut(e) => Stop::Requeue(Some(CopyError::Imap(e))),
            Failure::Bug(e) => Stop::Bug(e),
        }
    }

    // --- reading ---

    /// Reads each target's state on the server, and what is still to send:
    /// as the record wants already, it is done (an undo deciding: left to
    /// the phone); found nowhere, moot.
    async fn read(
        &self,
        session: &mut GestureSession,
        server: &Server,
        runs: &mut [Run],
        deciding: bool,
        returning: bool,
    ) -> Result<(), Failure> {
        *self.selected() = None;
        let now = if server.gmail {
            read_gmail(session, runs).await?
        } else {
            let mut now = read_plain(session, runs).await?;
            find_moved(session, server, runs, &mut now).await?;
            now
        };
        for run in runs.iter_mut() {
            let Some(now) = now.get(&run.message) else {
                run.result = Some(TargetResult::Moot);
                continue;
            };
            run.want = run
                .before
                .iter()
                .filter(|(attribute, was)| now.get(attribute) == **was)
                .map(|(attribute, was)| (attribute.clone(), !*was))
                .collect();
            run.modseq = now.modseq;
            run.answer.flags.clone_from(&now.flags);
            run.answer.labels.clone_from(&now.labels);
            run.answer.modseq = now.read_at.clone().zip(now.modseq);
            if !server.gmail
                && destination(&intent(&run.before)).is_some()
                && destination(&run.want).is_none()
            {
                // Moved already (by this record before a cut, or the
                // phone): the place it left is no longer its own.
                let left = run
                    .places
                    .iter()
                    .find(|p| folder(p) && !now.at.contains(&p.uid));
                if let Some(left) = left {
                    let to = now
                        .at
                        .iter()
                        .find(|at| !run.places.iter().any(|p| p.uid == **at))
                        .cloned();
                    run.answer.moved = Some((left.uid.clone(), to));
                }
            }
            if run.want.is_empty() {
                run.result = Some(if deciding {
                    TargetResult::Moot
                } else {
                    TargetResult::Done
                });
            } else if returning && later_gone(&run.before, now) {
                // The phone dealt with it (section 8): nothing comes back.
                run.result = Some(TargetResult::Moot);
            }
        }
        Ok(())
    }

    // --- Gmail: everything in All Mail, by labels and flags ---

    async fn gmail(
        &self,
        session: &mut GestureSession,
        pass: &mut Pass<'_>,
        runs: &mut [Run],
    ) -> Result<(), Stop> {
        // Adds before removes (section 2): a stop between leaves a message
        // with both, never with neither.
        let mut ops: BTreeMap<(bool, Attribute), Vec<usize>> = BTreeMap::new();
        for (i, run) in runs.iter().enumerate() {
            if run.result.is_some() {
                continue;
            }
            for (attribute, value) in &run.want {
                ops.entry((!*value, attribute.clone())).or_default().push(i);
            }
        }
        for ((remove, attribute), members) in ops {
            let delta = gmail_delta(&attribute, !remove);
            let members: Vec<usize> = members
                .into_iter()
                .filter(|&i| runs.get(i).is_some_and(|run| run.result.is_none()))
                .collect();
            if members.is_empty() {
                continue;
            }
            self.store_op(session, pass, runs, &members, &delta, &attribute)
                .await?;
        }
        Ok(())
    }

    /// One `UID STORE` of `delta` on the members' places, in chunks, each
    /// chunk's step committed before the next; a `NO` on several sent again
    /// one by one, so only those the server refuses are refused.
    async fn store_op(
        &self,
        session: &mut GestureSession,
        pass: &mut Pass<'_>,
        runs: &mut [Run],
        members: &[usize],
        delta: &Delta,
        attribute: &Attribute,
    ) -> Result<(), Stop> {
        // Each member at its place: the mailbox to select, its UID there.
        let mut by_mailbox: BTreeMap<String, Vec<(usize, Uid)>> = BTreeMap::new();
        for &i in members {
            let Some(run) = run_at(runs, i) else {
                continue;
            };
            match place_for(run, pass.server) {
                Some(uid) => by_mailbox
                    .entry(uid.mailbox.clone())
                    .or_default()
                    .push((i, uid)),
                None => run.want.remove(attribute).map_or((), drop),
            }
        }
        for (mailbox, members) in by_mailbox {
            self.select(session, &mailbox).await?;
            for chunk in members.chunks(CHUNK) {
                self.store_chunk(session, pass, runs, chunk, delta).await?;
                self.step_done(pass.id, &mut pass.step, Vec::new()).await?;
            }
        }
        Ok(())
    }

    async fn store_chunk(
        &self,
        session: &mut GestureSession,
        pass: &Pass<'_>,
        runs: &mut [Run],
        chunk: &[(usize, Uid)],
        delta: &Delta,
    ) -> Result<(), Stop> {
        let server = pass.server;
        let uids: Vec<u32> = chunk.iter().map(|(_, u)| u.uid.get()).collect();
        let since = (pass.undo && server.condstore)
            .then(|| chunk.iter().filter_map(|&(i, _)| runs.get(i)?.modseq).max())
            .flatten();
        match session.uid_store(&uids, delta, since).await {
            Ok(stored) => {
                for (i, at) in chunk {
                    if !stored.modified.contains(&at.uid.get())
                        && let Some(run) = run_at(runs, *i)
                    {
                        run.applied = true;
                        run.sent_to = Some(at.clone());
                    }
                }
                take_answers(runs, chunk, &stored.fetched);
                if !stored.modified.is_empty() {
                    self.modified(session, server, runs, chunk, delta, &stored.modified)
                        .await?;
                }
                Ok(())
            }
            Err(e) => match failure(e, session.said()) {
                Failure::Refused(_) if chunk.len() > 1 => {
                    tracing::info!(
                        uids = chunk.len(),
                        "a chunk refused: its messages sent one by one"
                    );
                    for one in chunk {
                        Box::pin(self.store_chunk(
                            session,
                            pass,
                            runs,
                            std::slice::from_ref(one),
                            delta,
                        ))
                        .await?;
                    }
                    Ok(())
                }
                Failure::Refused(words) => {
                    refuse_all(runs, chunk.iter().map(|&(i, _)| i), &words);
                    Ok(())
                }
                other => Err(self.stop(other, true)),
            },
        }
    }

    /// `[MODIFIED]`: the phone changed those since they were read. Read
    /// again, and sent once more where the attribute is still as the record
    /// found it; else the phone's change stands.
    async fn modified(
        &self,
        session: &mut GestureSession,
        server: &Server,
        runs: &mut [Run],
        chunk: &[(usize, Uid)],
        delta: &Delta,
        modified: &[u32],
    ) -> Result<(), Stop> {
        let again: Vec<(usize, Uid)> = chunk
            .iter()
            .filter(|(_, at)| modified.contains(&at.uid.get()))
            .cloned()
            .collect();
        let uids: Vec<u32> = again.iter().map(|(_, u)| u.uid.get()).collect();
        let set = uid_set(&uids).map_err(Stop::Bug)?;
        let items = if server.gmail {
            vec![Item::Flags, Item::GmLabels, Item::ModSeq]
        } else {
            vec![Item::Flags, Item::ModSeq]
        };
        let items = askable(session, &items);
        let fetched = session
            .read()
            .uid_fetch(&set, &items, None)
            .await
            .map_err(|e| self.stop(failure(e, None), true))?;
        let mut still = Vec::new();
        for (i, at) in &again {
            let (Some(f), Some(run)) = (
                fetched.iter().find(|f| f.uid == at.uid.get()),
                run_at(runs, *i),
            ) else {
                continue;
            };
            let now = now_of(f, server.gmail, at);
            run.modseq = now.modseq;
            let ours = attribute_of(delta).is_some_and(|(attribute, value)| {
                run.before
                    .get(&attribute)
                    .is_some_and(|was| now.get(&attribute) == *was && value != *was)
            });
            if ours {
                still.push((*i, at.clone()));
            } else {
                run.answer.flags.clone_from(&now.flags);
                run.answer.labels.clone_from(&now.labels);
                run.answer.modseq = now.read_at.clone().zip(now.modseq);
            }
        }
        if still.is_empty() {
            return Ok(());
        }
        let uids: Vec<u32> = still.iter().map(|(_, u)| u.uid.get()).collect();
        let since = still.iter().filter_map(|&(i, _)| runs.get(i)?.modseq).max();
        match session.uid_store(&uids, delta, since).await {
            Ok(stored) => {
                for (i, at) in &still {
                    if !stored.modified.contains(&at.uid.get())
                        && let Some(run) = run_at(runs, *i)
                    {
                        run.applied = true;
                        run.sent_to = Some(at.clone());
                    }
                }
                take_answers(runs, &still, &stored.fetched);
                Ok(())
            }
            Err(e) => match failure(e, session.said()) {
                Failure::Refused(words) => {
                    refuse_all(runs, still.iter().map(|&(i, _)| i), &words);
                    Ok(())
                }
                other => Err(self.stop(other, true)),
            },
        }
    }

    async fn select(&self, session: &mut GestureSession, mailbox: &str) -> Result<(), Stop> {
        if self.selected().as_deref() == Some(mailbox) {
            return Ok(());
        }
        *self.selected() = None;
        let selected = session
            .select(mailbox)
            .await
            .map_err(|e| self.stop(failure(e, None), false))?;
        if selected.read_only {
            return Err(Stop::Refuse(
                "the server keeps this mailbox read-only".to_owned(),
            ));
        }
        *self.selected() = Some(mailbox.to_owned());
        Ok(())
    }

    // --- a plain server: flags where each message is, moves for places ---

    async fn plain(
        &self,
        session: &mut GestureSession,
        pass: &mut Pass<'_>,
        runs: &mut [Run],
    ) -> Result<(), Stop> {
        let server = pass.server;
        // Flags first, where the message is now: a stop before its move
        // leaves it read in the inbox, or unread in the archive.
        let mut flags: BTreeMap<(bool, Attribute), Vec<usize>> = BTreeMap::new();
        let mut moving: BTreeMap<Dest, Vec<usize>> = BTreeMap::new();
        for (i, run) in runs.iter().enumerate() {
            if run.result.is_some() {
                continue;
            }
            for (attribute, value) in &run.want {
                match attribute {
                    Attribute::Seen => {
                        flags
                            .entry((!*value, attribute.clone()))
                            .or_default()
                            .push(i);
                    }
                    Attribute::Label(name) if name == "$Important" => {
                        flags
                            .entry((!*value, attribute.clone()))
                            .or_default()
                            .push(i);
                    }
                    // The inbox and Plus tard's days are places: below.
                    Attribute::Inbox | Attribute::Label(_) | Attribute::Trash | Attribute::Junk => {
                    }
                }
            }
            if let Some(dest) = destination(&run.want) {
                moving.entry(dest).or_default().push(i);
            }
        }
        for ((remove, attribute), members) in flags {
            let delta = plain_delta(&attribute, !remove);
            self.store_op(session, pass, runs, &members, &delta, &attribute)
                .await?;
        }
        for (dest, members) in moving {
            let members: Vec<usize> = members
                .into_iter()
                .filter(|&i| runs.get(i).is_some_and(|run| run.result.is_none()))
                .collect();
            if members.is_empty() {
                continue;
            }
            let to = match &dest {
                Dest::Inbox => "INBOX".to_owned(),
                Dest::Archive => {
                    let Some(archive) = server.archive.clone() else {
                        return Err(Stop::Bug(owl_imap::Error::misuse(
                            "no archive folder on a plain server",
                            "sending",
                        )));
                    };
                    let made = *self.archive_made.lock().unwrap_or_else(|e| e.into_inner());
                    if !archive.listed && !made {
                        self.create_archive(session, &archive).await?;
                        *self.archive_made.lock().unwrap_or_else(|e| e.into_inner()) = true;
                    }
                    archive.wire
                }
                Dest::Later(label) => match self.later_folder(session, label).await? {
                    Some(wire) => wire,
                    None => {
                        refuse_all(
                            runs,
                            members.iter().copied(),
                            "Hocus Owl cannot name this day's folder on this server",
                        );
                        continue;
                    }
                },
            };
            self.move_op(session, pass, runs, &members, &to).await?;
        }
        Ok(())
    }

    /// A Plus tard day's folder on a plain server, on the wire: made when
    /// missing (`CREATE`, which says so when it exists), once a sending.
    /// `None` when the server cannot name it.
    async fn later_folder(
        &self,
        session: &mut GestureSession,
        label: &str,
    ) -> Result<Option<String>, Stop> {
        let known = self
            .later_made
            .lock()
            .unwrap_or_else(|e| e.into_inner())
            .get(label)
            .cloned();
        if let Some(wire) = known {
            return Ok(Some(wire));
        }
        let Some(name) = session.later_folder(label) else {
            return Ok(None);
        };
        let created = session
            .create(&name)
            .await
            .map_err(|e| self.stop(failure(e, None), false))?;
        if !created.existed {
            tracing::info!("a Plus tard day's folder created");
        }
        self.later_made
            .lock()
            .unwrap_or_else(|e| e.into_inner())
            .insert(label.to_owned(), created.wire.clone());
        Ok(Some(created.wire))
    }

    /// The past days' Plus tard labels hocus-owl created, removed on Gmail
    /// where `STATUS`, just before, says they are empty: a label is not
    /// mail, and no mail is touched. One the server no longer has is
    /// forgotten; one holding mail stays.
    async fn tidy(&self, session: &mut GestureSession, today: &str) -> Result<(), CopyError> {
        let day = today.to_owned();
        let names = self.store(move |s| s.own_later_past(&day)).await?;
        for name in names {
            if let Err(e) = session.own(&name) {
                tracing::warn!(error = %e, "a Plus tard label not of this account's roots");
                continue;
            }
            let gone = match session.delete_later(&name, today).await {
                Ok(Deleted::Deleted) => {
                    tracing::info!("a past, empty Plus tard label removed");
                    true
                }
                Ok(Deleted::Gone) => true,
                Ok(Deleted::NotEmpty) => false,
                Err(e) if matches!(e.kind(), Kind::Misuse(_)) => {
                    tracing::warn!(error = %e, "a Plus tard label left");
                    false
                }
                Err(e) => return Err(CopyError::Imap(e)),
            };
            if gone {
                self.store(move |s| s.forget_own(&name)).await?;
            }
        }
        Ok(())
    }

    async fn create_archive(
        &self,
        session: &mut GestureSession,
        archive: &Archive,
    ) -> Result<(), Stop> {
        let created = session
            .create(&archive.name)
            .await
            .map_err(|e| self.stop(failure(e, None), false))?;
        if !created.existed {
            tracing::info!("the archive folder created");
            let wire = created.wire;
            self.store(move |s| s.created_archive(&wire)).await?;
        }
        Ok(())
    }

    /// The members moved from where they are to `to`: `UID MOVE`, or a copy
    /// checked by `COPYUID`, then `\Deleted` and `UID EXPUNGE` of exactly
    /// those UIDs; the copies kept by their step first (SYNC-04).
    async fn move_op(
        &self,
        session: &mut GestureSession,
        pass: &mut Pass<'_>,
        runs: &mut [Run],
        members: &[usize],
        to: &str,
    ) -> Result<(), Stop> {
        if !pass.server.uidplus {
            refuse_all(runs, members.iter().copied(), NO_UIDPLUS);
            return Ok(());
        }
        let mut by_mailbox: BTreeMap<String, Vec<(usize, Uid)>> = BTreeMap::new();
        for &i in members {
            let Some(run) = run_at(runs, i) else {
                continue;
            };
            // From the inbox first, else the folder it is in (the archive,
            // a Plus tard day's), never where it goes.
            let from = {
                let places = || {
                    run.places
                        .iter()
                        .filter(|p| folder(p) && p.uid.mailbox != to)
                };
                places().find(|p| is_inbox(p)).or_else(|| places().next())
            };
            match from {
                Some(p) => by_mailbox
                    .entry(p.uid.mailbox.clone())
                    .or_default()
                    .push((i, p.uid.clone())),
                // Not where it had to be: the phone moved it (SYNC-05).
                None => run
                    .want
                    .retain(|a, _| !matches!(a, Attribute::Inbox) && !is_later(a)),
            }
        }
        for (mailbox, members) in by_mailbox {
            self.select(session, &mailbox).await?;
            for chunk in members.chunks(CHUNK) {
                // Copies already made and kept (a stop after the copy):
                // only the end of the move is left for those.
                let (copied, fresh): (Members, Members) =
                    chunk.iter().cloned().partition(|&(i, _)| {
                        runs.get(i)
                            .and_then(|run| run.copied.as_ref())
                            .is_some_and(|c| c.mailbox == to)
                    });
                if !fresh.is_empty() {
                    self.move_chunk(session, pass, runs, &fresh, to).await?;
                }
                if !copied.is_empty() {
                    self.end_move(session, pass, runs, &copied).await?;
                }
            }
        }
        Ok(())
    }

    async fn move_chunk(
        &self,
        session: &mut GestureSession,
        pass: &mut Pass<'_>,
        runs: &mut [Run],
        chunk: &[(usize, Uid)],
        to: &str,
    ) -> Result<(), Stop> {
        let server = pass.server;
        let uids: Vec<u32> = chunk.iter().map(|(_, u)| u.uid.get()).collect();
        let moved = if server.moves {
            session.uid_move(&uids, to).await
        } else {
            session.uid_copy(&uids, to).await
        };
        let moved = match moved {
            Ok(moved) => moved,
            Err(e) => {
                return match failure(e, session.said()) {
                    Failure::Refused(words) => {
                        refuse_all(runs, chunk.iter().map(|&(i, _)| i), &words);
                        Ok(())
                    }
                    other => Err(self.stop(other, true)),
                };
            }
        };
        let pairs: HashMap<u32, (u32, u32)> = moved
            .copied
            .map(|c| {
                c.uids
                    .iter()
                    .map(|(from, to)| (*from, (c.uid_validity, *to)))
                    .collect()
            })
            .unwrap_or_default();
        let dest = |from: u32| -> Option<Uid> {
            let (validity, uid) = pairs.get(&from)?;
            Some(Uid {
                mailbox: to.to_owned(),
                validity: UidValidity(std::num::NonZeroU32::new(*validity)?),
                uid: std::num::NonZeroU32::new(*uid)?,
            })
        };
        if server.moves {
            for (i, from) in chunk {
                let Some(run) = run_at(runs, *i) else {
                    continue;
                };
                run.applied = true;
                run.answer.moved = Some((from.clone(), dest(from.uid.get())));
                run.sent_to = Some(from.clone());
            }
            self.step_done(pass.id, &mut pass.step, Vec::new()).await?;
            return Ok(());
        }
        // Without MOVE: only what `COPYUID` names as copied is removed
        // from its source, never more (SYNC-04).
        let mut copied = Vec::new();
        let mut kept = Vec::new();
        for (i, from) in chunk {
            let Some(run) = run_at(runs, *i) else {
                continue;
            };
            match dest(from.uid.get()) {
                Some(d) => {
                    run.copied = Some(d.clone());
                    kept.push((run.message, d));
                    copied.push((*i, from.clone()));
                }
                None => {
                    run.result = Some(TargetResult::Refused(NO_COPYUID.to_owned()));
                }
            }
        }
        self.step_done(pass.id, &mut pass.step, kept).await?;
        if !copied.is_empty() {
            self.end_move(session, pass, runs, &copied).await?;
        }
        Ok(())
    }

    /// The end of a move without MOVE, its copies checked: `\Deleted` and
    /// `UID EXPUNGE` of exactly the sources.
    async fn end_move(
        &self,
        session: &mut GestureSession,
        pass: &mut Pass<'_>,
        runs: &mut [Run],
        chunk: &[(usize, Uid)],
    ) -> Result<(), Stop> {
        let uids: Vec<u32> = chunk.iter().map(|(_, u)| u.uid.get()).collect();
        if let Err(e) = session.uid_expunge(&uids).await {
            return match failure(e, session.said()) {
                Failure::Refused(words) => {
                    refuse_all(runs, chunk.iter().map(|&(i, _)| i), &words);
                    Ok(())
                }
                other => Err(self.stop(other, true)),
            };
        }
        for (i, from) in chunk {
            let Some(run) = run_at(runs, *i) else {
                continue;
            };
            run.applied = true;
            run.answer.moved = Some((from.clone(), run.copied.clone()));
            run.sent_to = Some(from.clone());
        }
        self.step_done(pass.id, &mut pass.step, Vec::new()).await?;
        Ok(())
    }
}

/// Where a plain server's message goes for what is still to send: a Plus
/// tard day's folder; the inbox; out of the inbox, or out of Plus tard
/// without going back to the inbox (an undo from Tout le courrier), the
/// archive. `None`: it stays where it is.
#[derive(Debug, Clone, PartialEq, Eq, PartialOrd, Ord)]
enum Dest {
    Inbox,
    Archive,
    /// By the day's label (`Plus tard/2026-12-03`).
    Later(String),
}

fn destination(want: &BTreeMap<Attribute, bool>) -> Option<Dest> {
    let later = want.iter().find_map(|(a, value)| match a {
        Attribute::Label(name) if *value && later_day(name).is_some() => Some(name.clone()),
        _ => None,
    });
    if let Some(label) = later {
        return Some(Dest::Later(label));
    }
    match want.get(&Attribute::Inbox) {
        Some(true) => Some(Dest::Inbox),
        Some(false) => Some(Dest::Archive),
        None if want.iter().any(|(a, value)| !*value && is_later(a)) => Some(Dest::Archive),
        None => None,
    }
}

/// What a record wants of a target: each attribute it changes, set.
fn intent(before: &BTreeMap<Attribute, bool>) -> BTreeMap<Attribute, bool> {
    before.iter().map(|(a, was)| (a.clone(), !*was)).collect()
}

fn is_later(attribute: &Attribute) -> bool {
    matches!(attribute, Attribute::Label(name) if later_day(name).is_some())
}

/// A return's target whose Plus tard labels are all gone from the server:
/// the phone dealt with it, and nothing comes back (section 8).
fn later_gone(before: &BTreeMap<Attribute, bool>, now: &Now) -> bool {
    let labels: Vec<&Attribute> = before
        .iter()
        .filter(|(a, was)| **was && is_later(a))
        .map(|(a, _)| a)
        .collect();
    !labels.is_empty() && labels.iter().all(|a| !now.get(a))
}

/// A plain server's folder as the journal names it: a Plus tard day's by
/// its label, whatever the server's delimiter.
fn folder_name(mailbox: &str) -> String {
    later_label(mailbox).unwrap_or_else(|| mailbox.to_owned())
}

/// A folder a plain server's gesture moves mail in and out of: INBOX, the
/// archive, any of the user's; never the Trash, Junk, Sent or Drafts.
fn folder(place: &Place) -> bool {
    matches!(place.special_use.as_deref(), None | Some("\\Archive"))
}

fn is_inbox(place: &Place) -> bool {
    place.special_use.is_none() && place.uid.mailbox.eq_ignore_ascii_case("INBOX")
}

/// Where an attribute of a message is changed: Gmail's All Mail; on a
/// plain server, its place in the inbox for its read flag when it has one,
/// else its first place that is not a special mailbox.
fn place_for(run: &Run, server: &Server) -> Option<Uid> {
    if server.gmail {
        return gmail_place(run).map(|p| p.uid.clone());
    }
    run.places
        .iter()
        .find(|p| is_inbox(p))
        .or_else(|| run.places.iter().find(|p| folder(p)))
        .or_else(|| run.places.first())
        .map(|p| p.uid.clone())
}

/// Where a Gmail message is read and flagged: All Mail; a spam, which is
/// not there, in Spam (only Lu and Non lu reach one: spam.md, section 3).
fn gmail_place(run: &Run) -> Option<&Place> {
    let at = |special_use: &str| {
        run.places
            .iter()
            .find(|p| p.special_use.as_deref() == Some(special_use))
    };
    at(ALL).or_else(|| at(JUNK))
}

/// What a Gmail attribute set to `value` sends.
fn gmail_delta(attribute: &Attribute, value: bool) -> Delta {
    match (attribute, value) {
        (Attribute::Seen, true) => Delta::AddFlags(vec![Flag::Seen]),
        (Attribute::Seen, false) => Delta::RemoveFlags(vec![Flag::Seen]),
        (Attribute::Inbox, true) => Delta::AddLabels(vec![Label::Inbox]),
        (Attribute::Inbox, false) => Delta::RemoveLabels(vec![Label::Inbox]),
        (Attribute::Label(name), true) => Delta::AddLabels(vec![Label::Named(name.clone())]),
        (Attribute::Label(name), false) => Delta::RemoveLabels(vec![Label::Named(name.clone())]),
        // Never reached: the Trash and Spam are moves ([`trash`]).
        (Attribute::Trash | Attribute::Junk, _) => Delta::AddLabels(Vec::new()),
    }
}

/// What a plain server's flag set to `value` sends: `\Seen`, or the mark's
/// `$Important` (RFC 8457).
fn plain_delta(attribute: &Attribute, value: bool) -> Delta {
    let flag = match attribute {
        Attribute::Label(_) => Flag::Important,
        _ => Flag::Seen,
    };
    if value {
        Delta::AddFlags(vec![flag])
    } else {
        Delta::RemoveFlags(vec![flag])
    }
}

/// The attribute a delta changes, and the value it gives.
fn attribute_of(delta: &Delta) -> Option<(Attribute, bool)> {
    let flag = |f: &Flag| match f {
        Flag::Seen => Attribute::Seen,
        Flag::Important => Attribute::Label("$Important".to_owned()),
        // Never a gesture's: only a draft's version kept carries it.
        Flag::Flagged => Attribute::Label("\\Flagged".to_owned()),
    };
    let label = |l: &Label| match l {
        Label::Inbox => Attribute::Inbox,
        Label::Named(name) => Attribute::Label(name.clone()),
    };
    match delta {
        Delta::AddFlags(f) => f.first().map(|f| (flag(f), true)),
        Delta::RemoveFlags(f) => f.first().map(|f| (flag(f), false)),
        Delta::AddLabels(l) => l.first().map(|l| (label(l), true)),
        Delta::RemoveLabels(l) => l.first().map(|l| (label(l), false)),
    }
}

/// The run a member names. Its index comes from the same runs, so it is
/// always there: one missing would be a bug, said once here, its member
/// skipped rather than the record's other targets.
fn run_at(runs: &mut [Run], i: usize) -> Option<&mut Run> {
    let len = runs.len();
    let run = runs.get_mut(i);
    if run.is_none() {
        tracing::warn!(index = i, runs = len, "a member names no run: skipped");
    }
    run
}

/// Each of `members` refused, the server's words (or ours) given.
fn refuse_all(runs: &mut [Run], members: impl IntoIterator<Item = usize>, words: &str) {
    for i in members {
        if let Some(run) = run_at(runs, i) {
            run.result = Some(TargetResult::Refused(words.to_owned()));
        }
    }
}

/// A `STORE`'s untagged answers, as the server's word on each member.
fn take_answers(runs: &mut [Run], chunk: &[(usize, Uid)], fetched: &[Fetched]) {
    for f in fetched {
        let Some((run, at)) = chunk
            .iter()
            .find(|(_, at)| at.uid.get() == f.uid)
            .and_then(|(i, at)| Some((run_at(runs, *i)?, at)))
        else {
            continue;
        };
        if f.flags.is_some() {
            run.answer.flags.clone_from(&f.flags);
        }
        if f.gm_labels.is_some() {
            run.answer.labels.clone_from(&f.gm_labels);
        }
        if let Some(modseq) = f.modseq {
            run.modseq = Some(modseq);
            run.answer.modseq = Some((at.clone(), modseq));
        }
    }
}

fn now_of(f: &Fetched, gmail: bool, at: &Uid) -> Now {
    let flags = f.flags.clone().unwrap_or_default();
    let mut now = Now {
        seen: flags.iter().any(|x| x == "\\Seen"),
        flags: f.flags.clone(),
        labels: f.gm_labels.clone(),
        modseq: f.modseq,
        read_at: Some(at.clone()),
        at: vec![at.clone()],
        ..Now::default()
    };
    if gmail {
        for label in f.gm_labels.iter().flatten() {
            if label == "\\Inbox" {
                now.inbox = true;
            } else {
                now.names.insert(label.clone());
            }
        }
    } else {
        now.names
            .extend(flags.iter().filter(|x| !x.starts_with('\\')).cloned());
    }
    now
}

/// Gmail: each target read in All Mail by its UID there; one found nowhere
/// is gone from the server (SYNC-05).
async fn read_gmail(
    session: &mut GestureSession,
    runs: &[Run],
) -> Result<HashMap<LocalId, Now>, Failure> {
    let mut by_mailbox: BTreeMap<String, Vec<(LocalId, Uid)>> = BTreeMap::new();
    for run in runs.iter().filter(|r| r.result.is_none()) {
        if let Some(p) = gmail_place(run) {
            by_mailbox
                .entry(p.uid.mailbox.clone())
                .or_default()
                .push((run.message, p.uid.clone()));
        }
    }
    let items = [Item::Flags, Item::GmLabels, Item::ModSeq];
    let mut out = HashMap::new();
    for (mailbox, members) in by_mailbox {
        fetch_in(session, &mailbox, &members, &items, true, &mut out).await?;
    }
    Ok(out)
}

/// A plain server: each target read at each of its places, and at the copy
/// a move without MOVE made; in the inbox when found at its INBOX place.
async fn read_plain(
    session: &mut GestureSession,
    runs: &[Run],
) -> Result<HashMap<LocalId, Now>, Failure> {
    let mut by_mailbox: BTreeMap<String, Vec<(LocalId, Uid)>> = BTreeMap::new();
    for run in runs.iter().filter(|r| r.result.is_none()) {
        let copied = run.copied.iter().map(|uid| (uid.clone(), None));
        let places = run
            .places
            .iter()
            .map(|p| (p.uid.clone(), p.special_use.clone()));
        for (uid, special_use) in places.chain(copied) {
            // Spam's mail is read there: only Lu and Non lu reach one.
            if !matches!(special_use.as_deref(), None | Some("\\Archive" | JUNK)) {
                continue;
            }
            by_mailbox
                .entry(uid.mailbox.clone())
                .or_default()
                .push((run.message, uid));
        }
    }
    let items = [Item::Flags, Item::ModSeq];
    let mut out = HashMap::new();
    for (mailbox, members) in by_mailbox {
        fetch_in(session, &mailbox, &members, &items, false, &mut out).await?;
    }
    Ok(out)
}

/// A plain server's mail found at none of its places, which a move of its
/// record may have taken (its answer lost: SYNC-14): looked for where the
/// move goes, by its Message-ID, found there once or not at all.
async fn find_moved(
    session: &mut GestureSession,
    server: &Server,
    runs: &[Run],
    now: &mut HashMap<LocalId, Now>,
) -> Result<(), Failure> {
    let mut by_mailbox: BTreeMap<String, Vec<(LocalId, &str)>> = BTreeMap::new();
    for run in runs
        .iter()
        .filter(|r| r.result.is_none() && !now.contains_key(&r.message))
    {
        let Some(id) = &run.message_id else {
            continue;
        };
        let to = match destination(&intent(&run.before)) {
            Some(Dest::Inbox) => "INBOX".to_owned(),
            Some(Dest::Archive) => match &server.archive {
                Some(archive) if archive.listed => archive.wire.clone(),
                _ => continue,
            },
            // A day's folder: its name on the wire is its name, Plus
            // tard's roots being ASCII.
            Some(Dest::Later(label)) => match session.later_folder(&label) {
                Some(folder) => folder,
                None => continue,
            },
            None => continue,
        };
        by_mailbox
            .entry(to)
            .or_default()
            .push((run.message, id.as_str()));
    }
    for (mailbox, members) in by_mailbox {
        let selected = session
            .select(&mailbox)
            .await
            .map_err(|e| failure(e, None))?;
        let Some(validity) = selected
            .examined
            .uid_validity
            .and_then(std::num::NonZeroU32::new)
        else {
            continue;
        };
        for (message, id) in members {
            if id.contains(['"', '\\']) || !id.is_ascii() {
                continue;
            }
            let found = session
                .read()
                .uid_search(&format!("HEADER Message-ID \"{id}\""))
                .await
                .map_err(|e| failure(e, None))?;
            let [uid] = found[..] else { continue };
            let set = uid.to_string();
            let items = askable(session, &[Item::Flags, Item::ModSeq]);
            let fetched = session
                .read()
                .uid_fetch(&set, &items, None)
                .await
                .map_err(|e| failure(e, None))?;
            let Some(f) = fetched.into_iter().find(|f| f.uid == uid) else {
                continue;
            };
            let Some(uid) = std::num::NonZeroU32::new(uid) else {
                continue;
            };
            let at = Uid {
                mailbox: mailbox.clone(),
                validity: UidValidity(validity),
                uid,
            };
            let mut found = now_of(&f, false, &at);
            found.inbox = mailbox.eq_ignore_ascii_case("INBOX");
            if !found.inbox {
                found.names.insert(folder_name(&mailbox));
            }
            now.insert(message, found);
        }
    }
    Ok(())
}

/// Reads `members` in `mailbox`, merged into `out`: a message found at
/// several places is read, in the inbox if one of them is INBOX, and its
/// folders' names joined to its keywords.
async fn fetch_in(
    session: &mut GestureSession,
    mailbox: &str,
    members: &[(LocalId, Uid)],
    items: &[Item],
    gmail: bool,
    out: &mut HashMap<LocalId, Now>,
) -> Result<(), Failure> {
    session
        .select(mailbox)
        .await
        .map_err(|e| failure(e, None))?;
    let items = askable(session, items);
    for chunk in members.chunks(CHUNK) {
        let uids: Vec<u32> = chunk.iter().map(|(_, u)| u.uid.get()).collect();
        let set = uid_set(&uids).map_err(Failure::Bug)?;
        let fetched = session
            .read()
            .uid_fetch(&set, &items, None)
            .await
            .map_err(|e| failure(e, None))?;
        for (message, at) in chunk {
            let Some(f) = fetched.iter().find(|f| f.uid == at.uid.get()) else {
                continue;
            };
            let now = now_of(f, gmail, at);
            let inbox = !gmail && at.mailbox.eq_ignore_ascii_case("INBOX");
            match out.get_mut(message) {
                None => {
                    let mut now = now;
                    if !gmail {
                        now.inbox = inbox;
                        if !inbox {
                            now.names.insert(folder_name(&at.mailbox));
                        }
                    }
                    out.insert(*message, now);
                }
                Some(seen) => {
                    seen.at.push(at.clone());
                    if inbox {
                        seen.inbox = true;
                        seen.seen = now.seen;
                        seen.flags = now.flags;
                        seen.modseq = now.modseq;
                        seen.read_at = now.read_at;
                    } else {
                        seen.names.insert(folder_name(&at.mailbox));
                    }
                }
            }
        }
    }
    Ok(())
}

/// `items` as the server can give them: MODSEQ only with CONDSTORE.
fn askable(session: &mut GestureSession, items: &[Item]) -> Vec<Item> {
    let condstore = session.read().condstore();
    items
        .iter()
        .filter(|i| condstore || **i != Item::ModSeq)
        .cloned()
        .collect()
}
