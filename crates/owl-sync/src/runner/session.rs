//! *Work*'s session: one connection, turn after turn, each turn the one
//! thing most due (what the user wants whole now, a catch-up, the copy's
//! next batch), else a rest until something is; until the session ends.

use std::ops::ControlFlow;
use std::sync::atomic::Ordering;
use std::time::{Duration, Instant};

use owl_imap::{Heard, Idled};
use owl_secrets::SignIn;
use owl_store::{CopyPhase, SyncState};
use tokio::sync::mpsc::error::TryRecvError;
use tokio::sync::{mpsc, watch};
use tokio::time::sleep_until;

use super::timing::{Pace, interrupted, link_lost, sleep_until_utc, until_true};
use super::{Conn, Control, CopyWait, End, Runner, Shared, State, Work};
use crate::catch_up::{CatchUp, Which};
use crate::clock::Clock;
use crate::copy::{Copy, CopyError, Outcome};
use crate::open::Opened;
use crate::storage::{Gone, Storage};

/// What one session keeps from turn to turn.
struct Live<'r, S, C> {
    session: Conn,
    renew_at: Option<Instant>,
    expires_at: Option<Instant>,
    gmail: bool,
    /// The server has IDLE.
    idle: bool,
    catch: CatchUp<'r, S, C>,
    suspends: watch::Receiver<u64>,
    /// The resumes counted before its connection was opened: one more, and
    /// its sockets may be dead, a resume heard while it signed in included.
    resumed: u64,
    stop: watch::Receiver<bool>,
    /// *Watch* finding the link dead ends a command that hears nothing.
    lost: watch::Receiver<Option<Instant>>,
    heard: Heard,
    silence: Duration,
    /// When the connection last answered.
    last_used: Instant,
    woken_at: Option<Instant>,
    /// The UIDNEXT a paused rest last woke for: once, so mail All Mail
    /// never gives cannot keep it from idling.
    woke_for: Option<u32>,
    /// A turn of this session went through: until then the server may
    /// still refuse the account, and *watch* waits, so one backoff paces
    /// the account's tries (SYNC-52).
    proven: bool,
}

/// Where a turn leads.
enum Next {
    /// To the next turn.
    Turn,
    /// The session's end, its connection closed: never a LOGOUT, as its
    /// sockets may be dead.
    Close(End),
    /// The session's end, after a LOGOUT.
    LogOut(End),
    /// On demand, nothing more to do: a LOGOUT, then the account rests,
    /// showing this, until the next catch-up.
    Rest(State),
    /// The session's error: [`Runner::failed`] says what the account does.
    Failed(CopyError),
}

/// The connection broke under a command, or the machine slept: closed,
/// and everything read again at the next catch-up.
fn broken(w: &mut Work) -> Next {
    w.full = true;
    Next::Close(End::Again)
}

impl<S: Storage, C: Clock, I: SignIn + Send + Sync> Runner<S, C, I> {
    /// One *work* session, until it ends.
    pub(super) async fn session(
        &self,
        sh: &Shared<'_>,
        controls: &mut mpsc::UnboundedReceiver<Control>,
        w: &mut Work,
        opened: Opened<Conn>,
        resumed: u64,
    ) -> End {
        let Opened {
            mut session,
            renew_at,
            expires_at,
        } = opened;
        let mut suspends = sh.suspends.subscribe();
        suspends.borrow_and_update();
        let read = session.read();
        let (gmail, idle, heard, silence) = (
            read.is_gmail(),
            read.has("IDLE"),
            read.heard(),
            read.timeouts().done,
        );
        w.no_idle = !idle;
        if let Conn::Gestures(..) = session {
            // Records left from before go first on a connection that sends.
            w.send_due = true;
        }
        let mut live = Live {
            gmail,
            idle,
            heard,
            silence,
            session,
            renew_at,
            expires_at,
            catch: CatchUp::new(&self.storage, &self.clock, self.copy_settings()),
            suspends,
            resumed,
            stop: sh.stop.subscribe(),
            lost: sh.link_lost.subscribe(),
            last_used: Instant::now(),
            woken_at: None,
            woke_for: None,
            proven: false,
        };
        loop {
            match self.turn(sh, controls, w, &mut live).await {
                Next::Turn => live.proven = true,
                Next::Close(end) => return end,
                Next::LogOut(end) => {
                    let _ = live.session.logout().await;
                    return end;
                }
                Next::Rest(state) => {
                    let _ = live.session.logout().await;
                    w.planned = true;
                    sh.set(state);
                    return End::Again;
                }
                Next::Failed(e) => return self.failed(sh, w, e, live.expires_at, live.session),
            }
        }
    }

    /// One turn: the session ends, or the most due thing is done, or it
    /// rests.
    async fn turn(
        &self,
        sh: &Shared<'_>,
        controls: &mut mpsc::UnboundedReceiver<Control>,
        w: &mut Work,
        live: &mut Live<'_, S, C>,
    ) -> Next {
        // What the user said meanwhile: turns that never rest (the copy's
        // batches, the catch-ups between them) would else keep a stop
        // waiting until the whole copy is done (#169).
        loop {
            let control = match controls.try_recv() {
                Ok(control) => control,
                Err(TryRecvError::Empty) => break,
                Err(TryRecvError::Disconnected) => Control::Stop,
            };
            if self.control(control, w) {
                return Next::LogOut(End::Stop);
            }
        }
        let sched = *self.schedule();
        let now = Instant::now();
        let state = match self.storage.run(|s| s.sync_state()).await {
            Ok(Ok(state)) => state,
            Ok(Err(e)) => {
                tracing::error!(error = %e, "reading the copy's state");
                w.reconnect_at = Some(now + sched.retry_error);
                return Next::LogOut(End::Again);
            }
            Err(Gone) => return Next::Close(End::Gone),
        };
        if state.phase == CopyPhase::NotStarted {
            return Next::LogOut(End::Again);
        }
        if sh.crowded.swap(false, Ordering::SeqCst) {
            w.crowded_until = Some(now + sched.crowded_for);
        }
        let crowded = w.crowded_until.is_some_and(|t| t > now);
        // A paused or on-demand account holds one connection at most.
        // A session ending says nothing of watching: the next one does.
        if let Some(end) = self.ending(sh, w, live, now) {
            return end;
        }
        // *Watch* is turned on once this session went through a turn (the
        // server may still refuse the account: one backoff paces its tries,
        // SYNC-52), off whenever it is not wanted.
        let wanted = !self.on_demand() && !state.paused && !crowded && live.idle;
        let watching = wanted && (live.proven || *sh.watching.borrow());
        sh.watching
            .send_if_modified(|on| std::mem::replace(on, watching) != watching);
        if sh.woken.swap(false, Ordering::SeqCst) {
            live.woken_at.get_or_insert(now);
        }

        // Gestures first: one connection, this one sends them (section 3).
        if !watching && w.outbox_due() {
            return self.send_now(sh, w, live).await;
        }
        if self.wanted.is_waiting() {
            return self.serve_wanted(w, live).await;
        }
        if self.lookups.is_waiting() {
            return self.serve_lookups(w, live).await;
        }
        let pace = Pace {
            sched: &sched,
            gmail: live.gmail,
            on_demand: self.on_demand(),
            crowded,
            woken_at: live.woken_at,
        };
        let which = w.due.pick(now, &pace, w.full);
        if let Some(which) = which {
            return self.catch_up(w, live, which).await;
        }
        let copy_ready = match w.copy_wait {
            CopyWait::None => true,
            CopyWait::Budget(at) | CopyWait::Disk(at) => self.clock.now() >= at,
        };
        if w.copy_more && !state.paused && copy_ready {
            return self.copy_batch(sh, controls, w, live, crowded).await;
        }
        if self.on_demand() {
            // Nothing more to do: the connection is closed until the
            // next catch-up.
            return Next::Rest(self.resting(w, state.paused));
        }
        self.rest(sh, controls, w, live, &state, now).await
    }

    /// The records waiting, sent on this connection when it is the
    /// account's only one; a reading connection, the account holding it
    /// alone now, is opened again as a gesture session when one waits.
    async fn send_now(&self, sh: &Shared<'_>, w: &mut Work, live: &mut Live<'_, S, C>) -> Next {
        if let Conn::Gestures(_, owned) = &live.session
            && self.owned_since(owned)
        {
            // Named otherwise since it opened: opened again first.
            w.planned = true;
            return Next::LogOut(End::Again);
        }
        let Conn::Gestures(session, owned) = &mut live.session else {
            let waiting = self
                .storage
                .run(|s| Ok::<_, owl_store::StoreError>((s.to_send()?, s.outbox()?)))
                .await;
            w.send_due = false;
            return match waiting {
                Ok(Ok((records, entries))) if !records.is_empty() || self.copies_due(&entries) => {
                    tracing::info!("records or copies wait: connecting again to send them");
                    w.planned = true;
                    Next::LogOut(End::Again)
                }
                Ok(Ok(_)) => Next::Turn,
                Ok(Err(e)) => Next::Failed(CopyError::Store(e)),
                Err(Gone) => Next::Close(End::Gone),
            };
        };
        w.send_due = false;
        let sent = tokio::select! {
            sent = self.send_over(sh, session, owned) => Some(sent),
            () = interrupted(&mut live.suspends, &mut live.stop) => None,
            () = link_lost(&mut live.lost, live.last_used, &live.heard, live.silence) => None,
        };
        match sent {
            None => {
                // Cut short: what was in flight is checked next time.
                if let Ok(Err(e)) = self.storage.run(|s| s.sending_cut()).await {
                    tracing::error!(error = %e, "keeping the records in flight to check");
                }
                w.send_due = true;
                broken(w)
            }
            Some(Err(e)) => {
                w.send_due = true;
                Next::Failed(e)
            }
            Some(Ok(crate::send::Sent::Stale)) => {
                // Named anew: opened again, and the rest sent there.
                w.send_due = true;
                w.planned = true;
                Next::LogOut(End::Again)
            }
            Some(Ok(_)) => {
                live.last_used = Instant::now();
                Next::Turn
            }
        }
    }

    /// Whether the session ends before anything else: the runner stops,
    /// the machine slept, *watch* found the link dead or could not send,
    /// the token is about to end.
    fn ending(
        &self,
        sh: &Shared<'_>,
        w: &mut Work,
        live: &Live<'_, S, C>,
        now: Instant,
    ) -> Option<Next> {
        if sh.stopping() {
            return Some(Next::LogOut(End::Stop));
        }
        // The process ends: closed, never a LOGOUT, which a frozen link
        // would make it wait for.
        if self.drained() {
            return Some(Next::Close(End::Stop));
        }
        if let Some(e) = sh.failed.lock().unwrap_or_else(|e| e.into_inner()).take() {
            return Some(Next::Failed(e));
        }
        if *sh.suspends.borrow() != live.resumed {
            // The sockets may be dead: closed, never a LOGOUT.
            return Some(broken(w));
        }
        if sh.link_lost_since(live.last_used) {
            // Both connections share the network: this one, silent
            // since, is closed too, never a LOGOUT, and the account
            // says whether the server can still be reached.
            tracing::info!("the watch connection found the link dead: reconnecting");
            return Some(broken(w));
        }
        if live.renew_at.is_some_and(|r| now >= r) {
            tracing::info!("renewing the work connection before its token ends");
            w.planned = true;
            return Some(Next::LogOut(End::Again));
        }
        None
    }

    /// The messages the user wants whole now, before anything else.
    async fn serve_wanted(&self, w: &mut Work, live: &mut Live<'_, S, C>) -> Next {
        let copy = Copy::new(&self.storage, &self.clock, self.copy_settings());
        let served = tokio::select! {
            served = self.wanted.serve(&copy, live.session.read(), live.gmail) => Some(served),
            () = interrupted(&mut live.suspends, &mut live.stop) => None,
            () = link_lost(&mut live.lost, live.last_used, &live.heard, live.silence) => None,
            () = self.draining_now() => return Next::Close(End::Stop),
        };
        match served {
            None => broken(w),
            Some(Err(e)) => Next::Failed(e),
            Some(Ok(())) => {
                live.last_used = Instant::now();
                Next::Turn
            }
        }
    }

    /// The sent messages looked for where the server files them.
    async fn serve_lookups(&self, w: &mut Work, live: &mut Live<'_, S, C>) -> Next {
        let served = tokio::select! {
            served = self.lookups.serve(&self.storage, live.session.read()) => Some(served),
            () = interrupted(&mut live.suspends, &mut live.stop) => None,
            () = link_lost(&mut live.lost, live.last_used, &live.heard, live.silence) => None,
            () = self.draining_now() => return Next::Close(End::Stop),
        };
        match served {
            None => broken(w),
            Some(Err(e)) => Next::Failed(e),
            Some(Ok(())) => {
                live.last_used = Instant::now();
                Next::Turn
            }
        }
    }

    /// The catch-up `which`, due now.
    async fn catch_up(&self, w: &mut Work, live: &mut Live<'_, S, C>, which: Which) -> Next {
        let sched = *self.schedule();
        let full = w.full;
        let ran = tokio::select! {
            ran = live.catch.run(live.session.read(), which, full) => Some(ran),
            () = interrupted(&mut live.suspends, &mut live.stop) => None,
            () = link_lost(&mut live.lost, live.last_used, &live.heard, live.silence) => None,
        };
        let caught = match ran {
            None => return broken(w),
            Some(Err(e)) => return Next::Failed(e),
            Some(Ok(caught)) => caught,
        };
        tracing::debug!(?which, ?caught, "catch-up done");
        if which == Which::All {
            w.full = false;
        }
        if caught.left_headers || caught.unwalked {
            w.copy_more = true;
        }
        if which != Which::Others {
            live.woken_at = None;
        }
        w.due
            .done(which, Instant::now(), &sched, live.gmail, self.on_demand());
        w.limit.passed();
        w.backoff.reset();
        live.last_used = Instant::now();
        if caught.new > 0 || caught.changed > 0 || caught.gone > 0 || caught.erased > 0 {
            tracing::info!(
                new = caught.new,
                changed = caught.changed,
                gone = caught.gone,
                erased = caught.erased,
                "caught up"
            );
        }
        Next::Turn
    }

    /// The copy's next batch, until it yields to what comes due.
    async fn copy_batch(
        &self,
        sh: &Shared<'_>,
        controls: &mpsc::UnboundedReceiver<Control>,
        w: &mut Work,
        live: &mut Live<'_, S, C>,
        crowded: bool,
    ) -> Next {
        let sched = *self.schedule();
        w.copy_wait = CopyWait::None;
        sh.set(State::Copying);
        let next_due = w.due.next(&Pace {
            sched: &sched,
            gmail: live.gmail,
            on_demand: self.on_demand(),
            crowded,
            woken_at: live.woken_at,
        });
        let (renew_at, resumed) = (live.renew_at, live.resumed);
        // A control waiting (a stop, a catch-up asked) is read by the next
        // turn, after this batch.
        let yield_when = || {
            !controls.is_empty()
                || sh.woken.load(Ordering::SeqCst)
                || self.wanted.is_waiting()
                || self.lookups.is_waiting()
                || Instant::now() >= next_due
                || renew_at.is_some_and(|r| Instant::now() >= r)
                || *sh.stop.borrow()
                || self.drained()
                || *sh.suspends.borrow() != resumed
        };
        let copy =
            Copy::new(&self.storage, &self.clock, self.copy_settings()).yielding(&yield_when);
        let ran = tokio::select! {
            ran = copy.run(live.session.read()) => Some(ran),
            () = interrupted(&mut live.suspends, &mut live.stop) => None,
            () = link_lost(&mut live.lost, live.last_used, &live.heard, live.silence) => None,
        };
        let Some(ran) = ran else {
            return broken(w);
        };
        live.last_used = Instant::now();
        if ran.is_ok() {
            w.backoff.reset();
        }
        match ran {
            Ok(Outcome::Yielded) => {}
            Ok(Outcome::Done | Outcome::Incomplete(_)) => {
                tracing::info!("the copy has nothing more to fetch");
                w.copy_more = false;
            }
            Ok(Outcome::Paused | Outcome::WaitingToStart) => w.copy_more = false,
            Ok(Outcome::Limited { resumes_at }) => {
                w.copy_wait = CopyWait::Budget(resumes_at);
            }
            Ok(Outcome::DiskFull) => {
                w.copy_wait = CopyWait::Disk(self.clock.now() + sched.disk_retry.as_secs() as i64);
            }
            Err(e) => return Next::Failed(e),
        }
        Next::Turn
    }

    /// At rest, until something is due, a control comes, or *watch* (or,
    /// paused, this connection's own IDLE) hears of new mail; then a
    /// heartbeat when the connection has been quiet.
    async fn rest(
        &self,
        sh: &Shared<'_>,
        controls: &mut mpsc::UnboundedReceiver<Control>,
        w: &mut Work,
        live: &mut Live<'_, S, C>,
        state: &SyncState,
        now: Instant,
    ) -> Next {
        let sched = *self.schedule();
        let crowded = w.crowded_until.is_some_and(|t| t > now);
        sh.set(self.resting(w, state.paused));
        let mut deadline = w.due.next(&Pace {
            sched: &sched,
            gmail: live.gmail,
            on_demand: false,
            crowded,
            woken_at: live.woken_at,
        });
        deadline = deadline.min(live.last_used + sched.heartbeat);
        if let Some(r) = live.renew_at {
            deadline = deadline.min(r);
        }
        let copy_at = match w.copy_wait {
            CopyWait::Budget(at) | CopyWait::Disk(at) if w.copy_more && !state.paused => Some(at),
            _ => None,
        };
        let control = if state.paused && live.idle && !crowded {
            match self.idle_paused(sh, controls, w, live, deadline, now).await {
                ControlFlow::Continue(control) => control,
                ControlFlow::Break(next) => return next,
            }
        } else {
            let mut control = None;
            let alone = !*sh.watching.borrow();
            let mut drain = self.drain.clone();
            tokio::select! {
                c = controls.recv() => control = Some(c.unwrap_or(Control::Stop)),
                // The next turn's look ends the session.
                () = until_true(&mut drain) => {}
                () = sh.wake.notified() => {}
                () = self.wanted.asked() => {}
                () = self.lookups.asked() => {}
                () = sleep_until(deadline.into()) => {}
                () = sleep_until_utc(&self.clock, copy_at) => {}
                () = interrupted(&mut live.suspends, &mut live.stop) => {}
                Ok(()) = w.outbox.changed(), if alone => w.send_due = true,
            }
            control
        };
        if let Some(control) = control
            && self.control(control, w)
        {
            return Next::LogOut(End::Stop);
        }
        if self.drained() {
            return Next::Close(End::Stop);
        }
        self.heartbeat(live).await
    }

    /// Paused, the account holds this one connection (copy.md section 7),
    /// which idles on INBOX itself: new mail and changes still come within
    /// seconds. The control that ended the rest, if one did.
    async fn idle_paused(
        &self,
        sh: &Shared<'_>,
        controls: &mut mpsc::UnboundedReceiver<Control>,
        w: &mut Work,
        live: &mut Live<'_, S, C>,
        deadline: Instant,
        now: Instant,
    ) -> ControlFlow<Next, Option<Control>> {
        let sched = *self.schedule();
        let examined = match live.session.read().examine("INBOX").await {
            Ok(examined) => examined,
            Err(e) => return ControlFlow::Break(Next::Failed(CopyError::Imap(e))),
        };
        if examined.uid_next != live.woke_for && self.inbox_moved(&examined).await {
            // Mail that came since the last catch-up is in this EXAMINE's
            // counts, and IDLE tells only of what comes after it: caught
            // up first (#61).
            live.woke_for = examined.uid_next;
            live.woken_at.get_or_insert(now);
            return ControlFlow::Break(Next::Turn);
        }
        let mut control = None;
        let idled = {
            let leave = async {
                tokio::select! {
                    c = controls.recv() => control = Some(c.unwrap_or(Control::Stop)),
                    () = sh.wake.notified() => {}
                    () = self.wanted.asked() => {}
                    () = self.lookups.asked() => {}
                    () = sleep_until(deadline.into()) => {}
                    () = interrupted(&mut live.suspends, &mut live.stop) => {}
                    Ok(()) = w.outbox.changed() => w.send_due = true,
                }
            };
            tokio::pin!(leave);
            // IDLE taken again after each check of the link, without
            // examining INBOX again, until something is due.
            let idling = async {
                loop {
                    match live
                        .session
                        .read()
                        .idle(sched.idle_renew, leave.as_mut())
                        .await
                    {
                        Ok(idled) => {
                            // A `DONE` answered: the link is alive. Timed
                            // out, `leave` has not ended: it can wait on.
                            live.last_used = Instant::now();
                            if idled != Idled::TimedOut || live.last_used >= deadline {
                                break Ok(idled);
                            }
                        }
                        Err(e) => break Err(e),
                    }
                }
            };
            // A drain waits for no `DONE`: the link may be frozen.
            let mut ending = self.drain.clone();
            tokio::select! {
                idled = idling => idled,
                () = until_true(&mut ending) => return ControlFlow::Break(Next::Close(End::Stop)),
            }
        };
        match idled {
            Ok(Idled::Changed(_)) => sh.woken.store(true, Ordering::SeqCst),
            Ok(_) => {}
            Err(e) => return ControlFlow::Break(Next::Failed(CopyError::Imap(e))),
        }
        ControlFlow::Continue(control)
    }

    /// Resolves once the process asks the runner to end (daily-use.md
    /// section 3.5). What only reads on *work*'s connection (a message
    /// wanted whole, a sent one looked for, a `NOOP`) is cut then, closed,
    /// never a LOGOUT: nothing on the server is left half done, and the
    /// new process asks it again (the window its message, *settling* its
    /// `accepted` entries). Waited for, a frozen link would hold the
    /// upgrade for its answer's timeout (#205).
    async fn draining_now(&self) {
        let mut drain = self.drain.clone();
        until_true(&mut drain).await;
    }

    /// An idle work connection: a dead link is found within the answer's
    /// timeout.
    async fn heartbeat(&self, live: &mut Live<'_, S, C>) -> Next {
        if Instant::now() < live.last_used + self.schedule().heartbeat {
            return Next::Turn;
        }
        let beat = tokio::select! {
            beat = live.session.read().noop() => Some(beat),
            () = interrupted(&mut live.suspends, &mut live.stop) => None,
            () = link_lost(&mut live.lost, live.last_used, &live.heard, live.silence) => None,
            () = self.draining_now() => return Next::Close(End::Stop),
        };
        match beat {
            Some(Ok(_)) => live.last_used = Instant::now(),
            Some(Err(e)) => return Next::Failed(CopyError::Imap(e)),
            None => {}
        }
        Next::Turn
    }
}
