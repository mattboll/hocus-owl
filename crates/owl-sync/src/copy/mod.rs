//! The first copy (copy.md section 6), read-only: the headers of
//! everything, then the last 30 days whole, then the rest newest first,
//! under the account's budget per rolling 24 hours, counted from the
//! store's durable ledger: a row reserving a command's bytes is committed
//! before it is sent, then settled to what came (spike 8's rule).
//!
//! A run goes as far as it may and says why it stopped ([`Outcome`]); the
//! account's runner waits, reconnects and runs it again. Each run starts
//! from what the store keeps: blobs a kill left adopted, every mailbox's
//! headers walked down from its checkpoint, then the queue of messages not
//! yet whole. So a kill costs the messages in flight, and a message whose
//! bytes reached the disk is never fetched again (S30).
//!
//! The plan of mailboxes is in `plan`, phase 1 in `headers`, phases 2 and
//! 3 in `bodies`.

use owl_imap::ReadSession;
use owl_store::{CopyPhase, Listed, PutError, Store, StoreError, StoreState};

use crate::clock::Clock;
use crate::ledger::Ledger;
use crate::message;
use crate::storage::{Gone, Storage};
use crate::survey::{RECENT_DAYS, Warning};

mod bodies;
mod headers;
mod plan;

pub(crate) use bodies::batch_bytes;
pub(crate) use plan::{How, Place, plan, special_use};

/// Phase 1 asks UIDs in ranges of this many, newest first.
const UID_RANGE: u32 = 2_000;
/// A body fetch asks at most this many messages, and [`BATCH_BYTES`].
const BATCH_MESSAGES: usize = 200;
const BATCH_BYTES: u64 = 20_000_000;
/// What a message's header fields and FETCH line are reserved at: over
/// their usual 1 KB, so the ledger overcounts rather than under.
pub(crate) const HEADER_BYTES: u64 = 2_048;
/// A FETCH line around a body, and a command's own lines.
pub(crate) const LINE_BYTES: u64 = 256;
pub(crate) const COMMAND_BYTES: u64 = 1_024;
/// Bodies stored while the next arrives: a kill loses at most these.
const IN_FLIGHT: usize = 1;
/// What a server leaves out when its EXAMINE has no UIDVALIDITY.
const NO_UIDVALIDITY: &str = "EXAMINE gave no UIDVALIDITY";

/// The account's copy settings.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Settings {
    /// Bytes per rolling 24 hours (`daily-budget-mb`).
    pub budget: u64,
    /// Who the mail is for, and its server: each message's facts.
    pub account: owl_facts::Account,
}

/// Why a run of the copy stopped.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum Outcome {
    /// Surveyed, waiting for the user's go (`start_copy`).
    WaitingToStart,
    /// The user paused it: it stays so across restarts.
    Paused,
    /// The budget is spent: nothing before `resumes_at` (UTC seconds).
    Limited { resumes_at: i64 },
    /// The store paused: the disk is full or refused a write.
    DiskFull,
    /// Everything the server shows is here, but a warning stands: Gmail
    /// may hide mail from IMAP, so the copy is never called complete.
    Incomplete(Vec<Warning>),
    /// The whole account is here.
    Done,
    /// Stopped at a batch's end for its runner (a catch-up due, a token to
    /// renew): run it again to go on.
    Yielded,
}

/// What ended a run before its outcome.
#[derive(Debug)]
pub enum CopyError {
    /// The server or the connection: the runner's error classes say what
    /// to do (Gmail's limits included).
    Imap(owl_imap::Error),
    /// The server's answer leaves out what IMAP requires of it: what.
    Unusable(&'static str),
    Store(StoreError),
    /// The outbox's submission server: a line its guard refused (a bug of
    /// ours), or the account's sign-in refused.
    Smtp(owl_smtp::Error),
    /// The store's thread has stopped.
    Gone,
}

impl std::fmt::Display for CopyError {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        match self {
            CopyError::Imap(e) => write!(f, "the server: {e}"),
            CopyError::Unusable(what) => write!(f, "the server's answer is not usable: {what}"),
            CopyError::Store(e) => write!(f, "the store: {e}"),
            CopyError::Smtp(e) => write!(f, "the submission server: {e}"),
            CopyError::Gone => f.write_str("the store's thread has stopped"),
        }
    }
}

impl std::error::Error for CopyError {}

impl From<owl_imap::Error> for CopyError {
    fn from(e: owl_imap::Error) -> Self {
        CopyError::Imap(e)
    }
}

impl From<StoreError> for CopyError {
    fn from(e: StoreError) -> Self {
        CopyError::Store(e)
    }
}

impl From<Gone> for CopyError {
    fn from(_: Gone) -> Self {
        CopyError::Gone
    }
}

pub(crate) type Result<T> = std::result::Result<T, CopyError>;

/// A step that may end the run early.
pub(crate) type Step = Result<Option<Outcome>>;

/// Whether a running copy should stop at its next batch's end.
pub type YieldWhen<'a> = &'a (dyn Fn() -> bool + Send + Sync);

/// One account's copy, over the store behind `storage`.
pub struct Copy<'a, S, C> {
    pub(crate) storage: &'a S,
    pub(crate) clock: &'a C,
    settings: Settings,
    yield_when: Option<YieldWhen<'a>>,
}

impl<S, C> std::fmt::Debug for Copy<'_, S, C> {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_struct("Copy")
            .field("settings", &self.settings)
            .finish_non_exhaustive()
    }
}

impl<'a, S: Storage, C: Clock> Copy<'a, S, C> {
    pub fn new(storage: &'a S, clock: &'a C, settings: Settings) -> Self {
        Copy {
            storage,
            clock,
            settings,
            yield_when: None,
        }
    }

    /// The copy stops with [`Outcome::Yielded`] at the end of a batch where
    /// `yield_when` says so: catch-ups pass before the next batch (copy.md
    /// section 7).
    pub fn yielding(mut self, yield_when: YieldWhen<'a>) -> Self {
        self.yield_when = Some(yield_when);
        self
    }

    fn yields(&self) -> bool {
        self.yield_when.is_some_and(|f| f())
    }

    /// Copies over `session` as far as the budget, the user and the disk
    /// allow.
    /// Boxed: its future is `Send` for every lifetime, which the compiler
    /// cannot see through the store's and the clock's traits
    /// (rust-lang/rust#102211).
    pub fn run<'s>(
        &'s self,
        session: &'s mut ReadSession,
    ) -> std::pin::Pin<Box<dyn std::future::Future<Output = Result<Outcome>> + Send + 's>> {
        Box::pin(self.run_inner(session))
    }

    async fn run_inner(&self, session: &mut ReadSession) -> Result<Outcome> {
        let state = self
            .storage
            .run(|s| {
                s.resume_if_space();
                s.sync_state().map(|state| (state, s.state()))
            })
            .await??;
        let (state, store) = state;
        if state.phase == CopyPhase::NotStarted {
            return Ok(Outcome::WaitingToStart);
        }
        if state.paused {
            return Ok(Outcome::Paused);
        }
        if let StoreState::Paused(_) = store {
            return Ok(Outcome::DiskFull);
        }
        if let Some(outcome) = self.adopt().await? {
            return Ok(outcome);
        }

        let gmail = session.is_gmail();
        let mailboxes = session.list().await?;
        let (places, mut warnings) = plan(&mailboxes, gmail);
        let listed: Vec<(String, Option<&'static str>, bool)> = mailboxes
            .iter()
            .filter(|m| m.selectable)
            .map(|m| {
                let how = places.iter().find(|p| p.wire == m.wire).map(|p| p.how);
                (
                    m.wire.clone(),
                    special_use(m.role),
                    matches!(how, Some(How::Whole | How::Headers)),
                )
            })
            .collect();
        self.storage
            .run(move |s| {
                let listed: Vec<Listed<'_>> = listed
                    .iter()
                    .map(|(name, special_use, synced)| Listed {
                        name,
                        special_use: *special_use,
                        synced: *synced,
                    })
                    .collect();
                s.mailboxes_listed(&listed)
            })
            .await??;

        for place in places.iter().filter(|p| p.how != How::Located) {
            if let Some(outcome) = self.walk(session, place, gmail, &mut warnings).await? {
                return Ok(outcome);
            }
        }
        for place in places.iter().filter(|p| p.how == How::Located) {
            if let Some(outcome) = self.locate(session, place).await? {
                return Ok(outcome);
            }
        }
        self.set_phase(state.phase.max_with(CopyPhase::Recent), &warnings)
            .await?;

        let since = self.clock.now() - RECENT_DAYS * 24 * 60 * 60;
        if let Some(outcome) = self.bodies(session, Some(since), gmail).await? {
            return Ok(outcome);
        }
        self.set_phase(state.phase.max_with(CopyPhase::Rest), &warnings)
            .await?;
        if let Some(outcome) = self.bodies(session, None, gmail).await? {
            return Ok(outcome);
        }
        if !warnings.is_empty() {
            return Ok(Outcome::Incomplete(warnings));
        }
        self.set_phase(CopyPhase::Done, &warnings).await?;
        Ok(Outcome::Done)
    }

    /// Blobs a kill left after their fetch log's row: their messages made
    /// whole from them, without a fetch.
    async fn adopt(&self) -> Step {
        let account = self.settings.account.clone();
        let adopted = self
            .storage
            .run(move |s| -> std::result::Result<u64, PutError> {
                let mut adopted = 0;
                for a in s.adoptable()? {
                    let whole = message::whole(&a.raw, a.internal_date, a.fetch, &account);
                    let done = s.complete(a.message, &whole);
                    paused_or(s, done)?;
                    adopted += 1;
                }
                Ok(adopted)
            })
            .await?;
        match adopted {
            Ok(0) => Ok(None),
            Ok(n) => {
                tracing::info!(adopted = n, "blobs a stop left, adopted");
                Ok(None)
            }
            Err(e) => put_error(e),
        }
    }

    /// The store's ledger, which every command that downloads is charged
    /// to.
    pub(crate) fn ledger(&self) -> Ledger<'a, S, C> {
        Ledger::new(self.storage, self.clock)
    }

    /// Bytes the rolling window still allows.
    async fn free(&self) -> Result<u64> {
        self.ledger().free(self.settings.budget).await
    }

    pub(crate) fn settings(&self) -> &Settings {
        &self.settings
    }

    async fn limited(&self, need: u64) -> Result<Outcome> {
        let resumes_at = self.ledger().frees_at(need, self.settings.budget).await?;
        Ok(Outcome::Limited { resumes_at })
    }

    async fn paused(&self) -> Result<bool> {
        Ok(self.storage.run(|s| s.sync_state()).await??.paused)
    }

    async fn set_phase(&self, phase: CopyPhase, warnings: &[Warning]) -> Result<()> {
        let names: Vec<&str> = warnings.iter().map(|w| w.name()).collect();
        let warnings = serde_json::to_string(&names).ok();
        self.storage
            .run(move |s| {
                let mut state = s.sync_state()?;
                state.phase = phase;
                state.warnings = warnings;
                s.set_sync_state(&state)
            })
            .await??;
        Ok(())
    }
}

/// The user's pause or resume, kept across restarts.
pub async fn set_paused<S: Storage>(storage: &S, paused: bool) -> Result<()> {
    storage
        .run(move |s| {
            let mut state = s.sync_state()?;
            state.paused = paused;
            s.set_sync_state(&state)
        })
        .await??;
    Ok(())
}

trait PhaseOrder {
    /// The later of the two: a run never moves the phase back.
    fn max_with(self, other: CopyPhase) -> CopyPhase;
}

impl PhaseOrder for CopyPhase {
    fn max_with(self, other: CopyPhase) -> CopyPhase {
        let rank = |p: CopyPhase| match p {
            CopyPhase::NotStarted => 0,
            CopyPhase::Headers => 1,
            CopyPhase::Recent => 2,
            CopyPhase::Rest => 3,
            CopyPhase::Done => 4,
        };
        if rank(other) > rank(self) {
            other
        } else {
            self
        }
    }
}

/// A store's refusal: a pause of the disk ends the run, the rest is an
/// error.
pub(crate) fn put_error(e: PutError) -> Step {
    match e {
        PutError::Paused(_) => Ok(Some(Outcome::DiskFull)),
        PutError::Store(e) => Err(CopyError::Store(e)),
        PutError::NoSuchMessage(id) => {
            tracing::warn!(message = id.0, "a message to complete is gone");
            Ok(None)
        }
    }
}

/// A write the disk refused pauses the store: that is the run's end, not
/// an error.
pub(crate) fn paused_or<T>(
    s: &Store,
    result: std::result::Result<T, PutError>,
) -> std::result::Result<T, PutError> {
    match (result, s.state()) {
        (Err(PutError::Store(_)), StoreState::Paused(pause)) => Err(PutError::Paused(pause)),
        (result, _) => result,
    }
}
