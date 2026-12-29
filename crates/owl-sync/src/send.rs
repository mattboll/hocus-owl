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
//!
//! The other records go through [`reading`] (the server read first),
//! then [`flags`] (`UID STORE` of flags and Gmail's labels) or, on a
//! plain server, [`moves`]; [`later`] holds Plus tard's folders and labels.

use std::collections::{BTreeMap, BTreeSet, HashMap};
use std::sync::{Arc, Mutex};

use owl_imap::{Archive, GestureSession, Kind};
use owl_store::{
    Answer, Answered, Attribute, Outcome, Place, Record, RecordId, RecordState, StoreError,
    TargetResult, TargetState,
};
use owl_types::{GestureKind, LocalId, Origin, OutboxId, Uid};
use tokio::sync::watch;

use crate::copy::CopyError;
use crate::storage::Storage;

mod copies;
mod drafts;
pub use drafts::{Watched, check_draft_base};
mod flags;
mod later;
mod moves;
mod reading;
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
}

/// A folder a plain server's gesture moves mail in and out of: INBOX, the
/// archive, any of the user's; never the Trash, Junk, Sent or Drafts.
fn folder(place: &Place) -> bool {
    matches!(place.special_use.as_deref(), None | Some("\\Archive"))
}

fn is_inbox(place: &Place) -> bool {
    place.special_use.is_none() && place.uid.mailbox.eq_ignore_ascii_case("INBOX")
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
