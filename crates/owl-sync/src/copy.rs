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

use std::collections::{BTreeMap, HashMap, HashSet, VecDeque};
use std::num::NonZeroU32;

use owl_imap::{Fetched, Item, Mailbox, ReadSession, Role};
use owl_store::{
    CopyPhase, Fetch, Listed, NewMessage, PutError, Queued, Store, StoreError, StoreState,
    TransferId, TransferKind, Walk,
};
use owl_types::{GmMsgId, LocalId, Uid, UidValidity};

use crate::clock::Clock;
use crate::message::{self, HEADER_FIELDS};
use crate::storage::{Gone, Storage};
use crate::survey::{FOLDER_LIMITS, RECENT_DAYS, Warning};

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
    /// The store's thread has stopped.
    Gone,
}

impl std::fmt::Display for CopyError {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        match self {
            CopyError::Imap(e) => write!(f, "the server: {e}"),
            CopyError::Unusable(what) => write!(f, "the server's answer is not usable: {what}"),
            CopyError::Store(e) => write!(f, "the store: {e}"),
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

/// What the copy does with a mailbox (copy.md section 2).
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(crate) enum How {
    /// Its messages, headers then whole.
    Whole,
    /// Junk: headers only.
    Headers,
    /// Gmail's INBOX and Drafts: their UIDs only, the messages being in
    /// `\All`.
    Located,
}

#[derive(Debug, Clone)]
pub(crate) struct Place {
    pub(crate) wire: String,
    pub(crate) role: Option<Role>,
    pub(crate) how: How,
}

/// The mailboxes to copy, in phase 1's order, and what stands in the way
/// of a complete copy. Known by their special use, never by name.
pub(crate) fn plan(mailboxes: &[Mailbox], gmail: bool) -> (Vec<Place>, Vec<Warning>) {
    let selectable = || mailboxes.iter().filter(|m| m.selectable);
    let has_all = selectable().any(|m| m.role == Some(Role::All));
    let mut warnings = Vec::new();
    let mut places: Vec<Place> = if gmail && has_all {
        selectable()
            .filter_map(|m| {
                let how = match m.role {
                    Some(Role::All | Role::Trash) => How::Whole,
                    Some(Role::Junk) => How::Headers,
                    Some(Role::Inbox | Role::Drafts) => How::Located,
                    _ => return None,
                };
                Some(Place {
                    wire: m.wire.clone(),
                    role: m.role,
                    how,
                })
            })
            .collect()
    } else {
        if gmail {
            // Copied from every mailbox that shows, the same message once
            // by its Gmail id; never called complete.
            warnings.push(Warning::AllMailHidden);
        }
        selectable()
            .map(|m| Place {
                wire: m.wire.clone(),
                role: m.role,
                how: if m.role == Some(Role::Junk) {
                    How::Headers
                } else {
                    How::Whole
                },
            })
            .collect()
    };
    let rank = |p: &Place| match p.role {
        Some(Role::All) => 0,
        Some(Role::Inbox) if p.how != How::Located => 1,
        None => 2,
        Some(Role::Trash) => 4,
        Some(Role::Junk) => 5,
        Some(Role::Drafts) if p.how != How::Located => 6,
        Some(Role::Inbox | Role::Drafts) => 7,
        Some(_) => 3,
    };
    places.sort_by_key(rank);
    (places, warnings)
}

pub(crate) fn special_use(role: Option<Role>) -> Option<&'static str> {
    Some(match role? {
        Role::Inbox => return None,
        Role::All => "\\All",
        Role::Archive => "\\Archive",
        Role::Drafts => "\\Drafts",
        Role::Flagged => "\\Flagged",
        Role::Important => "\\Important",
        Role::Junk => "\\Junk",
        Role::Sent => "\\Sent",
        Role::Trash => "\\Trash",
    })
}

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

    /// Phase 1 in one mailbox: its headers by UID ranges, newest first,
    /// from its checkpoint down.
    async fn walk(
        &self,
        session: &mut ReadSession,
        place: &Place,
        gmail: bool,
        warnings: &mut Vec<Warning>,
    ) -> Step {
        let examined = session.examine(&place.wire).await?;
        let Some(validity) = examined.uid_validity.and_then(NonZeroU32::new) else {
            tracing::warn!("a mailbox without UIDVALIDITY: left out");
            return Ok(None);
        };
        let validity = UidValidity(validity);
        if gmail
            && place.role == Some(Role::All)
            && FOLDER_LIMITS.contains(&examined.exists)
            && !warnings.contains(&Warning::FolderLimit)
        {
            warnings.push(Warning::FolderLimit);
        }
        self.checked_validity(session, place, validity, gmail)
            .await?;
        let wire = place.wire.clone();
        let recorded = self
            .storage
            .run(move |s| s.headers_floor(&wire, validity))
            .await??;
        let mut floor = match recorded {
            Some(floor) => floor.get(),
            None => match examined.uid_next {
                Some(next) => next,
                None => session.uid_search("ALL").await?.last().map_or(1, |u| u + 1),
            },
        };
        // An empty mailbox is walked at once: keeping up knows it was.
        if examined.exists == 0 && (floor > 1 || recorded.is_none()) {
            floor = 1;
            self.put_headers(Vec::new(), place, validity, 1).await?;
        }
        let mut items = vec![Item::Flags, Item::InternalDate, Item::Size];
        if gmail {
            items.extend([Item::GmMsgId, Item::GmThrId, Item::GmLabels]);
        }
        items.push(Item::HeaderFields(
            HEADER_FIELDS.iter().map(|f| (*f).to_owned()).collect(),
        ));
        while floor > 1 {
            if self.paused().await? {
                return Ok(Some(Outcome::Paused));
            }
            if self.yields() {
                return Ok(Some(Outcome::Yielded));
            }
            let hi = floor - 1;
            let mut lo = hi.saturating_sub(UID_RANGE - 1).max(1);
            let count = |lo: u32| u64::from((hi - lo + 1).min(examined.exists.max(1)));
            let mut need = count(lo) * HEADER_BYTES + COMMAND_BYTES;
            let free = self.free().await?;
            if need > free {
                // Fewer UIDs, to use what the window still allows.
                let fit = free.saturating_sub(COMMAND_BYTES) / HEADER_BYTES;
                if fit == 0 {
                    return Ok(Some(self.limited(need).await?));
                }
                lo = hi - (fit.min(u64::from(hi)) as u32) + 1;
                need = count(lo) * HEADER_BYTES + COMMAND_BYTES;
            }
            let fetched = self
                .fetch_counted(
                    session,
                    TransferKind::Headers,
                    need,
                    &format!("{lo}:{hi}"),
                    &items,
                )
                .await?;
            if let Some(outcome) = self.put_headers(fetched, place, validity, lo).await? {
                return Ok(Some(outcome));
            }
            floor = lo;
        }
        Ok(None)
    }

    /// Stores a batch of headers with the mailbox's checkpoint `floor`.
    async fn put_headers(
        &self,
        fetched: Vec<Fetched>,
        place: &Place,
        validity: UidValidity,
        floor: u32,
    ) -> Step {
        let wire = place.wire.clone();
        let account = self.settings.account.clone();
        let put = self
            .storage
            .run(move |s| {
                let batch: Vec<NewMessage<'static>> = fetched
                    .iter()
                    .filter_map(|f| {
                        let uid = NonZeroU32::new(f.uid)?;
                        let at = Uid {
                            mailbox: wire.clone(),
                            validity,
                            uid,
                        };
                        Some(message::headers(f, at, &account))
                    })
                    .collect();
                let floor = NonZeroU32::new(floor).map(|uid| Uid {
                    mailbox: wire.clone(),
                    validity,
                    uid,
                });
                let done = s.put_headers(&batch, floor.as_ref()).map(|_| ());
                // Off Gmail, the new messages' conversations; one left
                // undone waits for the next batch.
                if done.is_ok()
                    && let Err(e) = crate::threads::thread_new(s)
                {
                    tracing::warn!(error = %e, "putting new messages in conversations");
                }
                paused_or(s, done)
            })
            .await?;
        match put {
            Ok(()) => Ok(None),
            Err(e) => put_error(e),
        }
    }

    /// Gmail's INBOX or Drafts: where the messages of `\All` are found
    /// there.
    async fn locate(&self, session: &mut ReadSession, place: &Place) -> Step {
        let examined = session.examine(&place.wire).await?;
        let Some(validity) = examined.uid_validity.and_then(NonZeroU32::new) else {
            return Ok(None);
        };
        let validity = UidValidity(validity);
        let wire = place.wire.clone();
        let stored = self
            .storage
            .run(move |s| s.mailbox_validity(&wire, validity))
            .await??;
        if stored != validity {
            // Its places are found again below, under the new one.
            let wire = place.wire.clone();
            self.storage
                .run(move |s| s.remap(&wire, validity, &[], Walk::Again))
                .await??;
        }
        if examined.exists == 0 {
            return Ok(None);
        }
        let need = u64::from(examined.exists) * 64 + COMMAND_BYTES;
        if need > self.free().await? {
            return Ok(Some(self.limited(need).await?));
        }
        let fetched = self
            .fetch_counted(
                session,
                TransferKind::Headers,
                need,
                "1:*",
                &[Item::GmMsgId],
            )
            .await?;
        let wire = place.wire.clone();
        self.storage
            .run(move |s| {
                let places: Vec<(GmMsgId, Uid)> = fetched
                    .iter()
                    .filter_map(|f| {
                        Some((
                            GmMsgId(f.gm_msgid?),
                            Uid {
                                mailbox: wire.clone(),
                                validity,
                                uid: NonZeroU32::new(f.uid)?,
                            },
                        ))
                    })
                    .collect();
                s.locate(&places)
            })
            .await??;
        Ok(None)
    }

    /// The mailbox's UIDVALIDITY as the store knows it; a new one re-maps
    /// its places (SYNC-02): never a wipe, no body fetched again. On Gmail
    /// by `X-GM-MSGID`; elsewhere by Message-ID, confirmed by size and
    /// INTERNALDATE, ambiguous matches refused. Unmatched UIDs get their
    /// headers again, then their bodies, which go back to a stored
    /// message when their bytes are its.
    pub(crate) async fn checked_validity(
        &self,
        session: &mut ReadSession,
        place: &Place,
        validity: UidValidity,
        gmail: bool,
    ) -> Result<()> {
        let wire = place.wire.clone();
        let stored = self
            .storage
            .run(move |s| s.mailbox_validity(&wire, validity))
            .await??;
        if stored == validity {
            return Ok(());
        }
        tracing::warn!(
            old = stored.0.get(),
            new = validity.0.get(),
            "a mailbox's UIDVALIDITY changed: re-mapping"
        );
        let items = if gmail {
            vec![Item::GmMsgId]
        } else {
            vec![
                Item::Size,
                Item::InternalDate,
                Item::HeaderFields(vec!["Message-ID".to_owned()]),
            ]
        };
        // Charged to the ledger like the headers, reserved generously.
        let need = 4 * HEADER_BYTES * 64 + COMMAND_BYTES;
        let fetched = self
            .fetch_counted(session, TransferKind::Headers, need, "1:*", &items)
            .await?;
        let wire = place.wire.clone();
        let (matched, unmatched) = self
            .storage
            .run(
                move |s| -> std::result::Result<(usize, usize), StoreError> {
                    let matched = if gmail {
                        match_by_gmail(s, &fetched)?
                    } else {
                        match_by_content(&s.placed(&wire)?, &fetched)
                    };
                    let unmatched = fetched.len() - matched.len();
                    // The checkpoint with the places: a store paused for
                    // its disk takes both (#78).
                    let walk = if unmatched == 0 {
                        Walk::Done
                    } else {
                        Walk::Again
                    };
                    s.remap(&wire, validity, &matched, walk)?;
                    Ok((matched.len(), unmatched))
                },
            )
            .await??;
        tracing::info!(matched, unmatched, "re-mapped");
        Ok(())
    }

    /// Phases 2 and 3: messages not yet whole, newest first, those since
    /// `since` only when given, in batches the budget allows.
    async fn bodies(&self, session: &mut ReadSession, since: Option<i64>, gmail: bool) -> Step {
        loop {
            if self.paused().await? {
                return Ok(Some(Outcome::Paused));
            }
            if self.yields() {
                return Ok(Some(Outcome::Yielded));
            }
            let free = self.free().await?;
            let room = free.saturating_sub(COMMAND_BYTES + LINE_BYTES);
            let max_bytes = BATCH_BYTES.min(room).max(1);
            let queue = self
                .storage
                .run(move |s| s.queue(since, BATCH_MESSAGES, max_bytes))
                .await??;
            if queue.is_empty() {
                return Ok(None);
            }
            let mut queue = queue;
            // The queue counts sizes only; each message's lines too must fit.
            while queue.len() > 1 && batch_bytes(&queue) > free {
                queue.pop();
            }
            let need = batch_bytes(&queue);
            if need > free {
                return Ok(Some(self.limited(need).await?));
            }
            // By mailbox, in the queue's order.
            let mut groups: Vec<Vec<Queued>> = Vec::new();
            for q in queue {
                match groups.last_mut() {
                    Some(group) if group[0].at.mailbox == q.at.mailbox => group.push(q),
                    _ => groups.push(vec![q]),
                }
            }
            for group in groups {
                let examined = session.examine(&group[0].at.mailbox).await?;
                // Without it, the queue would be read again as it is, for
                // ever (#77).
                let Some(validity) = examined.uid_validity.and_then(NonZeroU32::new) else {
                    return Err(CopyError::Unusable(NO_UIDVALIDITY));
                };
                if validity != group[0].at.validity.0 {
                    let place = Place {
                        wire: group[0].at.mailbox.clone(),
                        role: None,
                        how: How::Whole,
                    };
                    self.checked_validity(session, &place, UidValidity(validity), gmail)
                        .await?;
                    // The queue is read again under what the store now
                    // knows.
                    break;
                }
                if let Some(outcome) = self
                    .fetch_group(session, group, gmail, TransferKind::Bodies)
                    .await?
                {
                    return Ok(Some(outcome));
                }
            }
        }
    }

    /// One body fetch in the examined mailbox: each message stored as it
    /// arrives, a few at most waiting for the disk.
    pub(crate) async fn fetch_group(
        &self,
        session: &mut ReadSession,
        group: Vec<Queued>,
        gmail: bool,
        kind: TransferKind,
    ) -> Step {
        let need = batch_bytes(&group);
        let set = group
            .iter()
            .map(|q| q.at.uid.to_string())
            .collect::<Vec<_>>()
            .join(",");
        let day = chrono::DateTime::from_timestamp(self.clock.now(), 0)
            .map(|d| d.format("%Y-%m-%d").to_string())
            .unwrap_or_default();
        let mut by_uid: HashMap<u32, Queued> =
            group.into_iter().map(|q| (q.at.uid.get(), q)).collect();
        let at = self.clock.now();
        let id = self
            .storage
            .run(move |s| s.reserve_bytes(kind, need, at))
            .await??;
        let before = session.received();
        let mut outcome = None;
        let mut seen = HashSet::new();
        let read = async {
            let mut fetching = session
                .uid_fetch_start(&set, &[Item::Message], None)
                .await?;
            let mut pending = VecDeque::new();
            while let Some(fetched) = fetching.next().await? {
                let (Some(q), Some(raw)) = (by_uid.get(&fetched.uid), fetched.message) else {
                    continue;
                };
                seen.insert(fetched.uid);
                let fetch = Fetch {
                    mailbox: q.at.mailbox.clone(),
                    uidvalidity: q.at.validity.0.get(),
                    uid: q.at.uid.get(),
                    day: day.clone(),
                };
                let (message, date) = (q.id, q.internal_date);
                let account = self.settings.account.clone();
                pending.push_back(
                    self.storage
                        .run(move |s| complete(s, message, &raw, date, fetch, gmail, &account)),
                );
                while pending.len() > IN_FLIGHT {
                    let Some(done) = pending.pop_front() else {
                        break;
                    };
                    if let Some(stop) = stored(done.await)? {
                        outcome = Some(stop);
                        return Ok::<_, CopyError>(false);
                    }
                }
            }
            drop(fetching);
            while let Some(done) = pending.pop_front() {
                if let Some(stop) = stored(done.await)? {
                    outcome = Some(stop);
                    return Ok(false);
                }
            }
            Ok(true)
        }
        .await;
        let received = session.received() - before;
        self.storage
            .run(move |s| s.settle_bytes(id, received))
            .await??;
        let whole = read?;
        if !whole {
            return Ok(outcome);
        }
        // Asked and not given, by a fetch the server ended with OK: gone
        // from that place, kept here (SYNC-01).
        by_uid.retain(|uid, _| !seen.contains(uid));
        if !by_uid.is_empty() {
            let gone: Vec<Uid> = by_uid.into_values().map(|q| q.at).collect();
            tracing::info!(
                places = gone.len(),
                "messages gone from the server's mailbox"
            );
            self.storage
                .run(move |s| gone.iter().try_for_each(|at| s.mark_gone(at).map(|_| ())))
                .await??;
        }
        Ok(None)
    }

    /// A `UID FETCH` charged to the ledger: `need` reserved and committed
    /// before it is sent, then settled to the bytes that came, whatever its
    /// end.
    pub(crate) async fn fetch_counted(
        &self,
        session: &mut ReadSession,
        kind: TransferKind,
        need: u64,
        set: &str,
        items: &[Item],
    ) -> Result<Vec<Fetched>> {
        let at = self.clock.now();
        let id: TransferId = self
            .storage
            .run(move |s| s.reserve_bytes(kind, need, at))
            .await??;
        let before = session.received();
        let result = session.uid_fetch(set, items, None).await;
        let received = session.received() - before;
        self.storage
            .run(move |s| s.settle_bytes(id, received))
            .await??;
        Ok(result?)
    }

    /// Bytes the rolling window still allows.
    async fn free(&self) -> Result<u64> {
        self.free_under(self.settings.budget).await
    }

    /// Bytes the rolling window still allows under `budget`.
    pub(crate) async fn free_under(&self, budget: u64) -> Result<u64> {
        let now = self.clock.now();
        let spent = self.storage.run(move |s| s.spent_bytes(now)).await??;
        Ok(budget.saturating_sub(spent))
    }

    pub(crate) fn settings(&self) -> &Settings {
        &self.settings
    }

    async fn limited(&self, need: u64) -> Result<Outcome> {
        let (now, budget) = (self.clock.now(), self.settings.budget);
        let resumes_at = self
            .storage
            .run(move |s| s.budget_frees_at(now, need, budget))
            .await??;
        // A need above the whole budget goes alone in an empty window.
        Ok(Outcome::Limited {
            resumes_at: resumes_at.max(now + 1),
        })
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

/// What a batch of bodies is reserved at.
pub(crate) fn batch_bytes(batch: &[Queued]) -> u64 {
    batch.iter().map(|q| q.size + LINE_BYTES).sum::<u64>() + COMMAND_BYTES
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

fn stored(done: std::result::Result<std::result::Result<(), PutError>, Gone>) -> Step {
    match done? {
        Ok(()) => Ok(None),
        Err(e) => put_error(e),
    }
}

/// One whole message, on the store's thread, fetched as `fetch` logs. Off
/// Gmail, bytes that are a stored message's left without a place by a
/// re-map go back to it.
fn complete(
    s: &mut Store,
    id: LocalId,
    raw: &[u8],
    internal_date: i64,
    fetch: Fetch,
    gmail: bool,
    account: &owl_facts::Account,
) -> std::result::Result<(), PutError> {
    if !gmail {
        let hash = owl_store::hash_of(raw).to_string();
        if let Some(stored) = s.placeless_with_blob(&hash)?
            && stored != id
        {
            s.merge_headers_into(id, stored)?;
            return Ok(());
        }
    }
    let done = s.complete(id, &message::whole(raw, internal_date, fetch, account));
    paused_or(s, done.map(|_| ()))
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

/// The server's UIDs whose Gmail id is a stored message's.
fn match_by_gmail(
    s: &Store,
    fetched: &[Fetched],
) -> std::result::Result<Vec<(LocalId, NonZeroU32)>, StoreError> {
    let pairs: Vec<(GmMsgId, NonZeroU32)> = fetched
        .iter()
        .filter_map(|f| Some((GmMsgId(f.gm_msgid?), NonZeroU32::new(f.uid)?)))
        .collect();
    let ids = s.by_gm_msgid(&pairs.iter().map(|(gm, _)| *gm).collect::<Vec<_>>())?;
    Ok(pairs
        .into_iter()
        .zip(ids)
        .filter_map(|((_, uid), id)| Some((id?, uid)))
        .collect())
}

/// Off Gmail: a stored place and a server UID match when each is the only
/// one with its Message-ID, and size and INTERNALDATE agree.
fn match_by_content(
    placed: &[owl_store::Placed],
    fetched: &[Fetched],
) -> Vec<(LocalId, NonZeroU32)> {
    let mut stored: BTreeMap<&str, Vec<&owl_store::Placed>> = BTreeMap::new();
    for p in placed {
        if let Some(id) = p.message_id.as_deref().filter(|id| !id.is_empty()) {
            stored.entry(id).or_default().push(p);
        }
    }
    let ids: Vec<Option<String>> = fetched
        .iter()
        .map(
            |f| match owl_mime::parse(f.header.as_deref().unwrap_or_default(), 0) {
                owl_mime::Parsed::Read(m) => m.message_id.filter(|id| !id.is_empty()),
                owl_mime::Parsed::Failed => None,
            },
        )
        .collect();
    let mut on_server: BTreeMap<&str, Vec<&Fetched>> = BTreeMap::new();
    for (f, id) in fetched.iter().zip(&ids) {
        if let Some(id) = id {
            on_server.entry(id).or_default().push(f);
        }
    }
    on_server
        .into_iter()
        .filter_map(|(id, server)| {
            let [f] = server.as_slice() else { return None };
            let [p] = stored.get(id)?.as_slice() else {
                return None;
            };
            let same = u64::from(f.size?) == p.size
                && f.internal_date.map(|d| d.unix) == Some(p.internal_date);
            same.then(|| Some((p.id, NonZeroU32::new(f.uid)?)))?
        })
        .collect()
}
