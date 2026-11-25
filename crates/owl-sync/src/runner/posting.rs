//! The outbox's sender (writing.md section 6), one per account, beside
//! *work* and *watch*: never on their connections for SMTP, which has its
//! own session for each message, but on *work*'s to look in All Mail.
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
//! - *Settling* (Gmail, which files the copy itself: SYNC-11): `accepted`
//!   and `checking` looked for in All Mail by Message-ID every
//!   `check_every`, and found by the catch-up too; `unknown` is `checking`
//!   at once, and `not_found` after `check_for` without it. Never sent
//!   again by itself (SYNC-20).
//!
//! At its start, an entry left `submitting` (a stop cut its session) is
//! `unknown`.

use std::collections::HashMap;
use std::time::{Duration, Instant};

use owl_secrets::{Credentials, SignIn};
use owl_types::{OutboxId, OutboxState, SentCopy};
use tokio::sync::watch;

use super::timing::{Backoff, sleep_until_instant, until_true};
use super::{Runner, Shared};
use crate::clock::Clock;
use crate::copy::CopyError;
use crate::post::{Looked, Submitted, move_to, submit};
use crate::storage::{Gone, Storage};

/// A deferred entry's next try, and since when it has been deferred.
struct Deferral {
    since: Instant,
    next: Instant,
    backoff: Backoff,
}

/// An entry looked for in All Mail.
struct Looking {
    since: Instant,
    next: Instant,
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
            match submitted {
                Submitted::NotSignedIn(e) if matches!(e.kind(), owl_smtp::Kind::SignIn { .. }) => {
                    tracing::info!(entry = id.0, error = %e, "the submission server refused the sign-in");
                    refused = Some((credentials, e));
                }
                Submitted::NotSignedIn(e) if e.is_bug() => {
                    tracing::error!(entry = id.0, error = %e, "a submission hocus-owl would not make");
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
                        tracing::error!(entry = id.0, error = %e, "a line hocus-owl would not send");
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

    /// Whether an entry is being submitted, signed in: the writer does
    /// its jobs in order, so a move to `submitting` asked before this is
    /// seen.
    async fn submitting_now(&self) -> bool {
        match self.storage.run(|s| s.outbox()).await {
            Ok(Ok(entries)) => entries.iter().any(|e| e.state == OutboxState::Submitting),
            _ => false,
        }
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

    /// One round of *settling*: every entry whose look is due is looked for.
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
        let mut until: Option<Instant> = None;
        let mut soon = |at: Instant| until = Some(until.map_or(at, |u| u.min(at)));
        for entry in entries {
            let id = entry.id;
            let mut state = entry.state;
            if state == OutboxState::Unknown {
                // Gmail keeps what it was given: looked for, never resent.
                if !move_to(&self.storage, id, OutboxState::Checking, None).await? {
                    continue;
                }
                state = OutboxState::Checking;
            }
            if !matches!(state, OutboxState::Accepted | OutboxState::Checking) {
                continue;
            }
            if entry.sent_message.is_some() {
                // The catch-up stored its copy.
                self.found(id).await?;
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
                Looked::Found => {
                    looking.remove(&id);
                    self.found(id).await?;
                }
                Looked::Missing
                    if state == OutboxState::Checking && now >= look.since + sched.check_for =>
                {
                    tracing::info!(entry = id.0, "not found in All Mail: the user chooses");
                    looking.remove(&id);
                    move_to(&self.storage, id, OutboxState::NotFound, None).await?;
                }
                Looked::Missing | Looked::Failed => soon(look.next),
            }
        }
        Ok(until)
    }

    /// Its copy is in All Mail: sent.
    async fn found(&self, id: OutboxId) -> Result<(), CopyError> {
        if move_to(&self.storage, id, OutboxState::Sent, None).await? {
            tracing::info!(entry = id.0, "sent: its copy is in All Mail");
            self.storage
                .run(move |s| s.set_sent_copy(id, SentCopy::Found))
                .await?
                .map_err(|e| match e {
                    owl_store::DraftError::Store(e) => CopyError::Store(e),
                    _ => CopyError::Unusable("an outbox entry's copy"),
                })?;
        }
        Ok(())
    }
}
