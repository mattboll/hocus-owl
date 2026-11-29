//! The outbox's sender (writing.md section 6), one per account, beside
//! *work* and *watch*: never on their connections for SMTP, which has its
//! own session for each message, but on *work*'s to look where the server
//! files what it sends.
//!
//! Two loops, each reading the outbox when the post rings or something it
//! waits for comes due, on the monotonic clock:
//!
//! - *Leaving*: `held` for the undo delay counted from when this run first
//!   saw it (held again after a restart); then `queued`, sent alone, one
//!   message after another, never one waiting on another's backoff
//!   (SYNC-23); `deferred` sent again after its own backoff, `rejected`
//!   after 24 hours. Without a connection or a sign-in, `queued` waits on
//!   the account's backoff.
//! - *Settling*: where the server files the copy itself (Gmail, a plain
//!   server seen doing it: SYNC-11), `accepted` and `checking` looked for
//!   by Message-ID (in All Mail, in a plain server's Sent) every
//!   `check_every`, and found by the catch-up too; `unknown` is `checking`
//!   at once, and `not_found` after `check_for` without it. Where the
//!   account appends its own copy (`ClientSaves`), the gestures' sender
//!   appends it once `accepted` (`send/copies.rs`); one the server refused
//!   goes again after its backoff (SYNC-22); and `unknown` asks the user
//!   at once: nothing there can tell whether it left. Never sent again by
//!   itself (SYNC-20).
//!
//! At its start, an entry left `submitting` (a stop cut its session) is
//! `unknown`. A server that answers without what sending needs (TLS,
//! `AUTH PLAIN`, a certificate that verifies) is the account's
//! [`SendTrouble`], said until a session opens; its entries wait.

use std::collections::HashMap;
use std::time::{Duration, Instant};

use owl_secrets::{Credentials, SignIn};
use owl_store::OutboxEntry;
use owl_types::DraftId;
use owl_types::{OutboxId, OutboxState, SendTrouble};
use tokio::sync::watch;

use super::timing::{Backoff, sleep_until_instant, until_true};
use super::{Runner, Shared};
use crate::clock::Clock;
use crate::copy::CopyError;
use crate::post::{Looked, Submitted, move_to, submit};
use crate::send::Watched;
use crate::storage::{Gone, Storage};

/// A deferred entry's next try, and since when it has been deferred.
struct Deferral {
    since: Instant,
    next: Instant,
    backoff: Backoff,
}

/// An entry looked for where its server files its copy.
struct Looking {
    since: Instant,
    next: Instant,
}

/// A copy in Envoyés the server refused: not appended again before
/// `next`, the account's backoff between its tries (SYNC-22).
pub(super) struct CopyWait {
    next: Instant,
    backoff: Backoff,
}

/// What *leaving* keeps between its rounds.
struct Leaving {
    held: HashMap<OutboxId, Instant>,
    deferred: HashMap<OutboxId, Deferral>,
    /// No connection or no sign-in: no `queued` entry before this.
    account_until: Option<Instant>,
    account: Backoff,
}

impl<S: Storage, C: Clock, I: SignIn + Send + Sync> Runner<S, C, I> {
    /// The outbox's sender, until the runner stops; nothing without a
    /// submission server.
    pub(super) async fn posting(&self, sh: &Shared<'_>) {
        if self.submit_to.is_none() {
            return;
        }
        // No submission of this account is in flight now.
        match self.storage.run(|s| s.resume_sends()).await {
            Ok(Ok(_)) => {}
            Ok(Err(e)) => tracing::error!(error = %e, "turning cut sends uncertain"),
            Err(Gone) => return,
        }
        tokio::join!(self.leaving(sh), self.settling(sh));
    }

    /// Waits for the post, `until`, or the stop; whether it stopped.
    async fn rest_post(
        &self,
        stop: &mut watch::Receiver<bool>,
        rung: &mut watch::Receiver<u64>,
        until: Option<Instant>,
    ) -> bool {
        tokio::select! {
            changed = rung.changed() => changed.is_err(),
            () = sleep_until_instant(until) => false,
            () = until_true(stop) => true,
        }
    }

    /// When the next round is due after this one (`None` inside: at the
    /// next ring only): after `retry_error` when it failed; none at all
    /// once the store's thread is gone.
    fn after(
        &self,
        round: Result<Option<Instant>, CopyError>,
        doing: &str,
    ) -> Option<Option<Instant>> {
        match round {
            Ok(until) => Some(until),
            Err(CopyError::Gone) => None,
            Err(e) => {
                tracing::error!(error = %e, doing, "the outbox's sender");
                Some(Some(Instant::now() + self.schedule().retry_error))
            }
        }
    }

    /// *Leaving*, until the stop. A submission signed in (its entry
    /// `submitting`) finishes first (daily-use.md, sections 3.3 and 3.5;
    /// the background process bounds the wait): anything else in flight
    /// is cut, and an entry a kill left `submitting` is `unknown` at the
    /// next start.
    async fn leaving(&self, sh: &Shared<'_>) {
        let mut rung = self.post.listen();
        let mut stop = sh.stop.subscribe();
        let mut book = Leaving {
            held: HashMap::new(),
            deferred: HashMap::new(),
            account_until: None,
            account: Backoff::new(self.schedule()),
        };
        loop {
            rung.mark_unchanged();
            let round = {
                let leave = self.leave(sh, &mut book);
                tokio::pin!(leave);
                tokio::select! {
                    round = &mut leave => round,
                    () = until_true(&mut stop) => {
                        if !self.submitting_now().await {
                            return;
                        }
                        tracing::info!("stopping: the submission in flight finishes first");
                        // It begins no other: `leave` looks before each.
                        let _ = leave.await;
                        return;
                    }
                }
            };
            let Some(until) = self.after(round, "sending") else {
                return;
            };
            if self.rest_post(&mut stop, &mut rung, until).await {
                return;
            }
        }
    }

    /// One round of *leaving*: every entry that is due goes.
    async fn leave(
        &self,
        sh: &Shared<'_>,
        book: &mut Leaving,
    ) -> Result<Option<Instant>, CopyError> {
        let sched = *self.schedule();
        let entries = self.storage.run(|s| s.outbox()).await??;
        book.held.retain(|id, _| {
            entries
                .iter()
                .any(|e| e.id == *id && e.state == OutboxState::Held)
        });
        book.deferred.retain(|id, _| {
            entries.iter().any(|e| {
                e.id == *id && matches!(e.state, OutboxState::Deferred | OutboxState::Queued)
            })
        });
        let mut until: Option<Instant> = None;
        let mut soon = |at: Instant| until = Some(until.map_or(at, |u| u.min(at)));
        for entry in entries {
            // Stopping, or draining: nothing more moves, no new submission.
            if sh.stopping() || self.drained() {
                return Ok(until);
            }
            let now = Instant::now();
            let id = entry.id;
            let queued = match entry.state {
                OutboxState::Held => {
                    let since = *book.held.entry(id).or_insert(now);
                    if now < since + sched.hold {
                        soon(since + sched.hold);
                        continue;
                    }
                    book.held.remove(&id);
                    move_to(&self.storage, id, OutboxState::Queued, None).await?
                }
                OutboxState::Deferred => {
                    let deferral = book.deferred.entry(id).or_insert_with(|| {
                        let mut backoff = Backoff::new(&sched);
                        Deferral {
                            since: now,
                            next: now + backoff.next(Duration::ZERO),
                            backoff,
                        }
                    });
                    if now >= deferral.since + sched.deferred_for {
                        tracing::warn!(entry = id.0, "deferred for too long: rejected");
                        let words = entry
                            .words
                            .clone()
                            .unwrap_or_else(|| "The server could not be reached.".to_owned());
                        let words = format!("Not taken within a day: {words}");
                        book.deferred.remove(&id);
                        move_to(&self.storage, id, OutboxState::Rejected, Some(&words)).await?;
                        continue;
                    }
                    if now < deferral.next {
                        soon(deferral.next.min(deferral.since + sched.deferred_for));
                        continue;
                    }
                    move_to(
                        &self.storage,
                        id,
                        OutboxState::Queued,
                        entry.words.as_deref(),
                    )
                    .await?
                }
                OutboxState::Queued => true,
                _ => false,
            };
            if !queued {
                continue;
            }
            if let Some(at) = book.account_until.filter(|at| *at > now) {
                soon(at);
                continue;
            }
            self.go(sh, book, id).await?;
            // What it moved to is read again at once.
            soon(Instant::now());
        }
        Ok(until)
    }

    /// The entry `id`, `queued`, given to the submission server.
    async fn go(&self, sh: &Shared<'_>, book: &mut Leaving, id: OutboxId) -> Result<(), CopyError> {
        let sched = *self.schedule();
        let Some(server) = &self.submit_to else {
            return Ok(());
        };
        let Some(entry) = self.storage.run(move |s| s.outbox_entry(id)).await?? else {
            return Ok(());
        };
        if entry.state != OutboxState::Queued {
            return Ok(());
        }
        // Only an ended entry's bytes are ever pruned: a queued one has them.
        let Some(blob) = entry.blob.clone() else {
            tracing::error!(entry = id.0, "a queued outbox entry without its bytes");
            book.account_until = Some(Instant::now() + sched.retry_error);
            return Ok(());
        };
        let Some(bytes) = self.storage.run(move |s| s.draft_blob(&blob)).await?? else {
            // Missing or altered: never something else than what the user
            // sent. The store's check says it; the entry waits.
            tracing::error!(
                entry = id.0,
                "an outbox entry's bytes are missing or altered"
            );
            book.account_until = Some(Instant::now() + sched.retry_error);
            return Ok(());
        };
        // Its draft's base read first (SYNC-13): changed elsewhere since,
        // nothing is given; the draft's next upload says how.
        match self.base_read(entry.draft).await? {
            Watched::There => {}
            Watched::Changed => {
                match self.storage.run(move |s| s.send_stopped(id)).await? {
                    Ok(_) => {}
                    // Cancelled meanwhile: nothing more to stop.
                    Err(e) => tracing::info!(entry = id.0, error = %e, "a send not stopped"),
                }
                return Ok(());
            }
            Watched::Failed => {
                tracing::info!(entry = id.0, "its draft's base not read: the entry waits");
                book.account_until = Some(Instant::now() + book.account.next(Duration::ZERO));
                return Ok(());
            }
        }
        let wire = self.opener.lock().await.wire().clone();
        // One new token after a refusal, never a loop (SYNC-70).
        let mut refused = None;
        for _ in 0..2 {
            let credentials = self.opener.lock().await.credentials().await;
            let credentials = match credentials {
                Ok(credentials) => credentials,
                Err(_) => {
                    tracing::info!(entry = id.0, "no sign-in to submit with: the entry waits");
                    book.account_until = Some(Instant::now() + book.account.next(Duration::ZERO));
                    return Ok(());
                }
            };
            let smtp = match &credentials {
                Credentials::OAuth2 { user, token, .. } => owl_smtp::Credentials::XOAuth2 {
                    user,
                    token: token.expose(),
                },
                Credentials::AppPassword { user, password } => owl_smtp::Credentials::Plain {
                    user,
                    password: password.expose(),
                },
            };
            let submitted = submit(&self.storage, server, &smtp, &wire, &entry, &bytes).await?;
            self.tell_trouble(&submitted);
            match submitted {
                Submitted::NotSignedIn(e) if matches!(e.kind(), owl_smtp::Kind::SignIn { .. }) => {
                    tracing::info!(entry = id.0, error = %e, "the submission server refused the sign-in");
                    refused = Some((credentials, e));
                }
                Submitted::NotSignedIn(e) if e.is_bug() => {
                    tracing::error!(entry = id.0, error = %e, "a submission Hocus Owl would not make");
                    self.smtp_failed(sh, e);
                    book.account_until = Some(Instant::now() + sched.retry_error);
                    return Ok(());
                }
                Submitted::NotSignedIn(e) => {
                    tracing::warn!(entry = id.0, error = %e, "no submission session: the entry waits");
                    book.account_until = Some(Instant::now() + book.account.next(Duration::ZERO));
                    return Ok(());
                }
                Submitted::NotNow => return Ok(()),
                Submitted::Moved { to, bug } => {
                    book.account.reset();
                    book.account_until = None;
                    if let Some(e) = bug {
                        tracing::error!(entry = id.0, error = %e, "a line Hocus Owl would not send");
                        self.smtp_failed(sh, e);
                    }
                    if to == OutboxState::Deferred {
                        // Again, after its own backoff; a first deferral's
                        // is set by the next round.
                        if let Some(deferral) = book.deferred.get_mut(&id) {
                            deferral.next = Instant::now() + deferral.backoff.next(Duration::ZERO);
                        }
                    } else {
                        book.deferred.remove(&id);
                    }
                    if matches!(to, OutboxState::Accepted | OutboxState::Unknown) {
                        // *Settling* takes it from here.
                        self.post.ring();
                    }
                    if to == OutboxState::Accepted && entry.sent_copy.owed() {
                        // The gestures' sender appends its copy.
                        self.outbox.ring();
                    }
                    return Ok(());
                }
            }
        }
        if let Some((credentials, e)) = refused {
            self.opener.lock().await.submission_refused(&credentials);
            tracing::info!(
                entry = id.0,
                "the account needs signing in again: the entry waits"
            );
            // *Work* opens again, and the account says it needs signing in.
            self.smtp_failed(sh, e);
            book.account_until = Some(Instant::now() + book.account.next(Duration::ZERO));
        }
        Ok(())
    }

    /// Whether `draft`'s base is still in Drafts, read on *work*'s session:
    /// `There` too when the draft is not on the server.
    async fn base_read(&self, draft: DraftId) -> Result<Watched, CopyError> {
        let on_server = self
            .storage
            .run(move |s| -> Result<bool, owl_store::StoreError> {
                Ok(s.server_drafts()? == Some(true)
                    && s.draft(draft)?.is_some_and(|d| d.base.is_some()))
            })
            .await??;
        if !on_server {
            return Ok(Watched::There);
        }
        let asked = self.lookups.ask_base(draft, true);
        Ok(tokio::time::timeout(self.schedule().check_every, asked)
            .await
            .ok()
            .and_then(Result::ok)
            .unwrap_or(Watched::Failed))
    }

    /// The open drafts' bases read in Drafts every `drafts_every`, on
    /// *work*'s session, until the runner stops: the phone's version taken
    /// while the composer is open, without waiting for an upload (writing.md
    /// section 4). Nothing where drafts stay here.
    pub(super) async fn watching_drafts(&self, sh: &Shared<'_>) {
        let mut stop = sh.stop.subscribe();
        loop {
            let every = self.schedule().drafts_every;
            tokio::select! {
                () = tokio::time::sleep(every) => {}
                () = until_true(&mut stop) => return,
            }
            let drafts = match self.storage.run(|s| s.drafts_to_watch()).await {
                Ok(Ok(drafts)) => drafts,
                Ok(Err(e)) => {
                    tracing::error!(error = %e, "finding the drafts to watch");
                    continue;
                }
                Err(Gone) => return,
            };
            for draft in drafts {
                if sh.stopping() {
                    return;
                }
                let asked = self.lookups.ask_base(draft, false);
                let _ = tokio::time::timeout(every, asked).await;
            }
        }
    }

    /// Whether an entry is being submitted, signed in: the writer does
    /// its jobs in order, so a move to `submitting` asked before this is
    /// seen.
    async fn submitting_now(&self) -> bool {
        match self.storage.run(|s| s.outbox()).await {
            Ok(Ok(entries)) => entries.iter().any(|e| e.state == OutboxState::Submitting),
            _ => false,
        }
    }

    /// What a session tried says of the server, told when it changes: its
    /// trouble when it answered without what sending needs; none once a
    /// session signed in. A server not reached says nothing new.
    fn tell_trouble(&self, submitted: &Submitted) {
        let trouble = match submitted {
            Submitted::NotSignedIn(e) => match e.trouble() {
                Some(trouble) => Some(trouble),
                None if matches!(e.kind(), owl_smtp::Kind::SignIn { .. }) => None,
                // Offline, cut, silent: as it was.
                None => return,
            },
            Submitted::NotNow | Submitted::Moved { .. } => None,
        };
        self.trouble.send_if_modified(|now| {
            let changed = *now != trouble;
            if changed {
                tracing::info!(
                    trouble = trouble.map(SendTrouble::as_str),
                    "the submission server"
                );
                *now = trouble;
            }
            changed
        });
    }

    /// An SMTP error the account shows: a bug of ours (the account in
    /// `error`, as an IMAP guard's refusal puts it), or a sign-in refused.
    fn smtp_failed(&self, sh: &Shared<'_>, error: owl_smtp::Error) {
        *sh.failed.lock().unwrap_or_else(|e| e.into_inner()) = Some(CopyError::Smtp(error));
        sh.wake();
    }

    /// *Settling*, until the stop.
    async fn settling(&self, sh: &Shared<'_>) {
        let mut rung = self.post.listen();
        let mut stop = sh.stop.subscribe();
        let mut looking: HashMap<OutboxId, Looking> = HashMap::new();
        loop {
            rung.mark_unchanged();
            let round = tokio::select! {
                round = self.settle(&mut looking) => round,
                () = until_true(&mut stop) => return,
            };
            let Some(until) = self.after(round, "checking what was sent") else {
                return;
            };
            if self.rest_post(&mut stop, &mut rung, until).await {
                return;
            }
        }
    }

    /// One round of *settling*: every entry whose look is due is looked for;
    /// a copy refused is handed to the gestures' sender again when its
    /// time comes.
    async fn settle(
        &self,
        looking: &mut HashMap<OutboxId, Looking>,
    ) -> Result<Option<Instant>, CopyError> {
        let sched = *self.schedule();
        let entries = self.storage.run(|s| s.outbox()).await??;
        looking.retain(|id, _| {
            entries.iter().any(|e| {
                e.id == *id && matches!(e.state, OutboxState::Accepted | OutboxState::Checking)
            })
        });
        self.copy_waits()
            .retain(|id, _| entries.iter().any(|e| e.id == *id && e.sent_copy.owed()));
        let mut until: Option<Instant> = None;
        let mut soon = |at: Instant| until = Some(until.map_or(at, |u| u.min(at)));
        for entry in entries {
            let id = entry.id;
            let mut state = entry.state;
            if entry.sent_copy.owed() {
                // The account appends its own copy: an `unknown` cannot be
                // looked for, and the user is asked at once; an `accepted`
                // one's copy is the gestures' sender's.
                if state == OutboxState::Accepted
                    && let Some(at) = self.copy_waiting(id)
                {
                    soon(at);
                }
                continue;
            }
            if state == OutboxState::Unknown {
                // The server keeps what it was given: looked for, never
                // resent.
                if !move_to(&self.storage, id, OutboxState::Checking, None).await? {
                    continue;
                }
                state = OutboxState::Checking;
            }
            if !matches!(state, OutboxState::Accepted | OutboxState::Checking) {
                continue;
            }
            if entry.sent_message.is_some() {
                // The catch-up stored its copy: its From is read there.
                self.found(id, None).await?;
                continue;
            }
            let now = Instant::now();
            let look = looking.entry(id).or_insert(Looking {
                since: now,
                next: now,
            });
            if now < look.next {
                soon(look.next);
                continue;
            }
            let asked = self.lookups.ask(&entry.message_id);
            let looked = tokio::time::timeout(sched.check_every, asked)
                .await
                .ok()
                .and_then(Result::ok)
                .unwrap_or(Looked::Failed);
            let now = Instant::now();
            look.next = now + sched.check_every;
            match looked {
                Looked::Found(from) => {
                    looking.remove(&id);
                    self.found(id, from).await?;
                }
                Looked::Missing
                    if state == OutboxState::Checking && now >= look.since + sched.check_for =>
                {
                    tracing::info!(
                        entry = id.0,
                        "not found where it is filed: the user chooses"
                    );
                    looking.remove(&id);
                    move_to(&self.storage, id, OutboxState::NotFound, None).await?;
                }
                Looked::Missing | Looked::Failed => soon(look.next),
            }
        }
        Ok(until)
    }

    /// Its copy is where the server files it: sent, with the `From:` that
    /// copy carries when the look read it.
    async fn found(&self, id: OutboxId, from: Option<String>) -> Result<(), CopyError> {
        match self
            .storage
            .run(move |s| s.outbox_found(id, from.as_deref()))
            .await?
        {
            Ok(_) => {
                tracing::info!(entry = id.0, "sent: its copy is where the server files it");
                Ok(())
            }
            Err(owl_store::DraftError::Store(e)) => Err(CopyError::Store(e)),
            Err(e) => {
                tracing::info!(entry = id.0, error = %e, "the entry moved meanwhile");
                Ok(())
            }
        }
    }

    pub(super) fn copy_waits(&self) -> std::sync::MutexGuard<'_, HashMap<OutboxId, CopyWait>> {
        self.copy_waits.lock().unwrap_or_else(|e| e.into_inner())
    }

    /// Whether the copy of `id` may be appended now: not before its time
    /// once the server refused it.
    pub(super) fn copy_due(&self, id: OutboxId) -> bool {
        self.copy_waits()
            .get(&id)
            .is_none_or(|wait| Instant::now() >= wait.next)
    }

    /// Whether one of `entries`, accepted, owes its copy in Envoyés and may
    /// append it now: the gestures' sender has work.
    pub(super) fn copies_due(&self, entries: &[OutboxEntry]) -> bool {
        entries
            .iter()
            .any(|e| e.state == OutboxState::Accepted && e.sent_copy.owed() && self.copy_due(e.id))
    }

    /// The server refused the copy of `id`: not again before the account's
    /// backoff, from 2 s doubling to 5 minutes.
    pub(super) fn copy_refused(&self, id: OutboxId) {
        let sched = *self.schedule();
        let mut waits = self.copy_waits();
        let wait = waits.entry(id).or_insert_with(|| CopyWait {
            next: Instant::now(),
            backoff: Backoff::new(&sched),
        });
        wait.next = Instant::now() + wait.backoff.next(Duration::ZERO);
    }

    /// When the refused copy of `id` may go again; `None` once it may.
    /// Its time come, the gestures' sender is rung for it, once.
    fn copy_waiting(&self, id: OutboxId) -> Option<Instant> {
        let mut waits = self.copy_waits();
        let next = waits.get(&id)?.next;
        if Instant::now() < next {
            return Some(next);
        }
        waits.remove(&id);
        drop(waits);
        self.outbox.ring();
        None
    }
}
