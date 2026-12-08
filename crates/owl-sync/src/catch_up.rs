//! A catch-up (copy.md section 7), on the *work* connection: in each
//! mailbox it takes, the mail above the stored UIDNEXT fetched whole at
//! once, flags and labels changed since the stored HIGHESTMODSEQ
//! (`CHANGEDSINCE`, a label set elsewhere bumps it: spike 6, SYNC-31,
//! SYNC-32), and what left the server: `VANISHED` where QRESYNC is on, else
//! a UID enumeration when EXISTS is not what the store expects. Every flag
//! and label is read again when asked (at start, after a break), which is
//! a complete enumeration too. The changes are committed with the
//! checkpoint that covers them (SYNC-33).
//!
//! Nothing is ever deleted here (SYNC-01, CONT-31): a message gone from
//! All Mail (elsewhere, its mailbox) by a trusted signal (an enumeration
//! ended by a tagged OK, `VANISHED`) becomes `deleted_on_server`, kept and
//! searchable; gone from a label, it loses the label; a cut enumeration
//! changes nothing. While Gmail may hide mail (All Mail hidden, a folder
//! size limit), nothing is taken as gone.
//!
//! One exception, narrow and named (triage.md section 12, "Safety", case
//! 2): mail the user himself put in the Trash here, which a complete
//! enumeration of the Trash then finds gone (Gmail purges it after 30
//! days), is looked for in every mailbox the copy takes and, found nowhere,
//! erased from the copy; so is mail he reported as spam here, gone from
//! Spam (spam.md, section 7). Any other absence stays `deleted_on_server`.

use std::collections::BTreeSet;
use std::num::NonZeroU32;
use std::sync::Mutex;

use owl_imap::{Fetched, Item, ReadSession, Role};
use owl_store::{
    CaughtUp, Changed, Checkpoint, EraseError, NewMessage, Queued, TransferKind, Walk,
};
use owl_types::{GmMsgId, LocalId, Uid, UidValidity};

use crate::clock::Clock;
use crate::copy::{
    COMMAND_BYTES, Copy, HEADER_BYTES, How, Outcome, Place, Result, Settings, batch_bytes,
    paused_or, plan, put_error,
};
use crate::message::{self, HEADER_FIELDS};
use crate::storage::Storage;
use crate::survey::{FOLDER_LIMITS, Warning};

/// New mail comes whole up to this share of the budget, then by its
/// headers until the window allows (copy.md section 6: 2,300 MB of 2,000).
const NEW_MAIL_SHARE: (u64, u64) = (23, 20);
/// A body fetch of new mail asks at most this many messages.
const NEW_MAIL_BATCH: usize = 200;
/// What a message's flags and labels line is reserved at.
const FLAGS_BYTES: u64 = 160;
/// And a UID in an enumeration.
const UID_BYTES: u64 = 12;

/// Which mailboxes a catch-up takes (copy.md section 7, "When").
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Which {
    /// IDLE woke: INBOX, and on Gmail All Mail, where its mail is.
    Inbox,
    /// The regular one: on Gmail All Mail and INBOX (every 3 minutes);
    /// elsewhere the STATUS sweep, examining only the mailboxes whose
    /// counters moved (every 5 minutes).
    Regular,
    /// Gmail's Trash, Junk and Drafts (every 10 minutes).
    Others,
    /// Every mailbox: at start, after a break, and for an account on
    /// demand.
    All,
}

/// What a catch-up did.
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq)]
pub struct Caught {
    /// New messages stored, whole or by their headers.
    pub new: u64,
    /// Messages whose flags, labels or state changed.
    pub changed: u64,
    /// Places gone from the server.
    pub gone: u64,
    /// New mail left by its headers (the budget's share for it is spent):
    /// the copy's queue takes it.
    pub left_headers: bool,
    /// A mailbox the copy has not walked yet (new, or re-mapped with UIDs
    /// left unmatched): the copy takes it.
    pub unwalked: bool,
    /// The Trash (or Spam) was enumerated whole, ended by a tagged OK, and
    /// what left it is trusted gone.
    pub trash_read: bool,
    /// Messages the user trashed here that the server purged, erased
    /// (section 12, "Safety", case 2).
    pub erased: u64,
}

impl Caught {
    fn add(&mut self, other: Caught) {
        self.new += other.new;
        self.changed += other.changed;
        self.gone += other.gone;
        self.left_headers |= other.left_headers;
        self.unwalked |= other.unwalked;
        self.trash_read |= other.trash_read;
        self.erased += other.erased;
    }
}

/// Catch-ups over one account's store. One per session: it keeps the
/// mailboxes LIST gave, read again for every catch-up but IDLE's.
pub struct CatchUp<'a, S, C> {
    copy: Copy<'a, S, C>,
    plan: Mutex<Option<(Vec<Place>, Vec<Warning>)>>,
}

impl<S, C> std::fmt::Debug for CatchUp<'_, S, C> {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_struct("CatchUp").finish_non_exhaustive()
    }
}

impl<'a, S: Storage, C: Clock> CatchUp<'a, S, C> {
    /// Over the store behind `storage`, new mail charged to the budget of
    /// `settings`.
    pub fn new(storage: &'a S, clock: &'a C, settings: Settings) -> Self {
        CatchUp {
            copy: Copy::new(storage, clock, settings),
            plan: Mutex::new(None),
        }
    }

    /// One catch-up of `which` over `session`; `full` reads every flag and
    /// label again.
    /// Boxed, as the copy's run (rust-lang/rust#102211).
    pub fn run<'s>(
        &'s self,
        session: &'s mut ReadSession,
        which: Which,
        full: bool,
    ) -> std::pin::Pin<Box<dyn std::future::Future<Output = Result<Caught>> + Send + 's>> {
        Box::pin(self.run_inner(session, which, full))
    }

    async fn run_inner(
        &self,
        session: &mut ReadSession,
        which: Which,
        full: bool,
    ) -> Result<Caught> {
        let gmail = session.is_gmail();
        let (places, warnings) = self.places(session, which, gmail).await?;
        let hiding = gmail && !warnings.is_empty();
        let mut caught = Caught::default();
        for place in &places {
            if !takes(which, place, gmail) {
                continue;
            }
            if which == Which::Regular && !gmail && !full && !self.moved(session, place).await? {
                continue;
            }
            let one = self.mailbox(session, place, gmail, full, hiding).await?;
            caught.add(one);
        }
        if caught.trash_read && !hiding {
            caught.erased = self.erase_purged(session, &places, gmail).await?;
        }
        session.unselect().await?;
        Ok(caught)
    }

    /// Section 12, "Safety", case 2: each message the user trashed here,
    /// its trash done, that the server no longer shows (`deleted_on_server`
    /// after a complete enumeration of the Trash) is looked for, by its
    /// Gmail id or its Message-ID, in every mailbox the copy takes; found
    /// nowhere, each search ended by a tagged OK, it is erased. One that
    /// cannot be looked for is kept. How many were erased.
    async fn erase_purged(
        &self,
        session: &mut ReadSession,
        places: &[Place],
        gmail: bool,
    ) -> Result<u64> {
        let candidates = self.copy.storage.run(|s| s.trashed_and_gone()).await??;
        let mut looked: Vec<(LocalId, String)> = candidates
            .into_iter()
            .filter_map(|c| {
                let criteria = match (gmail, c.gm_msgid, c.message_id) {
                    (true, Some(id), _) => format!("X-GM-MSGID {}", id.0),
                    (false, _, Some(id)) if !id.contains(['"', '\\']) && id.is_ascii() => {
                        format!("HEADER Message-ID \"{id}\"")
                    }
                    _ => {
                        tracing::info!(
                            message = c.message.0,
                            "trashed here and purged, but it cannot be looked for: kept"
                        );
                        return None;
                    }
                };
                Some((c.message, criteria))
            })
            .collect();
        for place in places.iter().filter(|p| p.how != How::Located) {
            if looked.is_empty() {
                break;
            }
            session.examine(&place.wire).await?;
            let mut nowhere = Vec::with_capacity(looked.len());
            for (message, criteria) in looked {
                if session.uid_search(&criteria).await?.is_empty() {
                    nowhere.push((message, criteria));
                } else {
                    tracing::info!(
                        message = message.0,
                        "trashed here and gone from the Trash, but on the server still: kept"
                    );
                }
            }
            looked = nowhere;
        }
        let mut erased = 0;
        for (message, _) in looked {
            match self.copy.storage.run(move |s| s.erase(message)).await? {
                Ok(_) => erased += 1,
                Err(EraseError::Kept(why)) => {
                    tracing::info!(message = message.0, why = %why, "not erased");
                }
                Err(EraseError::Store(e)) => return Err(e.into()),
            }
        }
        Ok(erased)
    }

    /// The mailboxes to take, in the copy's order (All Mail before INBOX,
    /// whose places are its messages').
    async fn places(
        &self,
        session: &mut ReadSession,
        which: Which,
        gmail: bool,
    ) -> Result<(Vec<Place>, Vec<Warning>)> {
        if which == Which::Inbox
            && let Some(plan) = self.plan.lock().unwrap_or_else(|e| e.into_inner()).clone()
        {
            return Ok(plan);
        }
        let mailboxes = session.list().await?;
        let planned = plan(&mailboxes, gmail);
        *self.plan.lock().unwrap_or_else(|e| e.into_inner()) = Some(planned.clone());
        Ok(planned)
    }

    /// Whether a mailbox's counters moved since its last catch-up, by
    /// `STATUS`: the sweep of a plain server.
    async fn moved(&self, session: &mut ReadSession, place: &Place) -> Result<bool> {
        let status = session.status(&place.wire).await?;
        let wire = place.wire.clone();
        let Some(cp) = self
            .copy
            .storage
            .run(move |s| s.checkpoint(&wire))
            .await??
        else {
            return Ok(true);
        };
        Ok(status.uid_validity != cp.validity.map(|v| v.0.get())
            || status.uid_next != cp.uid_next
            || status.messages != cp.exists_seen
            || (status.highest_modseq.is_some() && status.highest_modseq != cp.highest_modseq))
    }

    async fn mailbox(
        &self,
        session: &mut ReadSession,
        place: &Place,
        gmail: bool,
        full: bool,
        hiding: bool,
    ) -> Result<Caught> {
        let mut caught = Caught::default();
        // Before anything is read: an answer the sender writes after it may
        // be newer than this catch-up's read (#99).
        let began = self.copy.storage.run(|s| s.last_seq()).await??;
        let examined = session.examine(&place.wire).await?;
        let Some(validity) = examined
            .uid_validity
            .and_then(NonZeroU32::new)
            .map(UidValidity)
        else {
            return Ok(caught);
        };
        let Some(mut cp) = self.checkpoint(&place.wire).await? else {
            caught.unwalked = place.how != How::Located;
            return Ok(caught);
        };
        let mut full = full;
        if cp.validity != Some(validity) {
            match (cp.validity, place.how) {
                (None, How::Located) => {
                    // Listed, not located yet: the copy stopped before it
                    // (paused, killed). Its UIDVALIDITY is recorded as the
                    // copy's locating does, and its places found below.
                    let wire = place.wire.clone();
                    self.copy
                        .storage
                        .run(move |s| s.mailbox_validity(&wire, validity))
                        .await??;
                }
                (None, _) => {
                    caught.unwalked = true;
                    return Ok(caught);
                }
                (Some(_), How::Located) => {
                    let wire = place.wire.clone();
                    self.copy
                        .storage
                        .run(move |s| s.remap(&wire, validity, &[], Walk::Again))
                        .await??;
                }
                (Some(_), _) => {
                    self.copy
                        .checked_validity(session, place, validity, gmail)
                        .await?;
                }
            }
            full = true;
            cp = self.checkpoint(&place.wire).await?.unwrap_or_default();
        }
        // Gmail's labels' folders are never where mail is: only All Mail,
        // Trash and Junk (SYNC-03); while mail may be hidden, nothing is
        // taken as gone.
        let trust_gone = !hiding
            && !(gmail
                && place.role == Some(Role::All)
                && FOLDER_LIMITS.contains(&examined.exists));
        let ctx = Mailbox {
            place,
            validity,
            examined,
            gmail,
            condstore: session.condstore(),
            full,
            trust_gone,
            began,
        };
        match place.how {
            How::Located => self.located(session, &ctx, cp).await,
            How::Whole | How::Headers => self.whole(session, &ctx, cp).await,
        }
    }

    async fn checkpoint(&self, wire: &str) -> Result<Option<Checkpoint>> {
        let wire = wire.to_owned();
        Ok(self
            .copy
            .storage
            .run(move |s| s.checkpoint(&wire))
            .await??)
    }

    async fn places_of(&self, wire: &str) -> Result<Vec<u32>> {
        let wire = wire.to_owned();
        Ok(self.copy.storage.run(move |s| s.places(&wire)).await??)
    }

    /// A mailbox whose messages are copied: All Mail, Trash, Junk (by its
    /// headers), or every mailbox of a plain server.
    async fn whole(
        &self,
        session: &mut ReadSession,
        m: &Mailbox<'_>,
        cp: Checkpoint,
    ) -> Result<Caught> {
        let mut caught = Caught::default();
        let wire = &m.place.wire;
        let places = self.places_of(wire).await?;
        // Phase 1 walks down from the UIDNEXT it found: above the highest
        // UID it stored is mail that came since.
        let baseline = match (cp.uid_next, cp.headers_floor) {
            (Some(next), _) => next,
            (None, Some(_)) => places.last().map_or(1, |u| u + 1),
            (None, None) => {
                caught.unwalked = true;
                return Ok(caught);
            }
        };
        let mut changed: Vec<Changed> = Vec::new();
        let mut uid_next = m.examined.uid_next;

        // Flags and labels; what left. Read before what came (#189): a
        // message that gets a new UID in this mailbox meanwhile (moved out
        // and back; on the bench's All Mail, a label's move) is then found
        // at one place at least, never gone from both reads, which would
        // take it for deleted on the server.
        let mut gone: Vec<u32> = Vec::new();
        let mut full_read_at = None;
        let mut enumerated = false;
        let old: Vec<u32> = places.iter().copied().filter(|u| *u < baseline).collect();
        if baseline > 1 && !old.is_empty() {
            let mut items = vec![Item::Flags];
            if m.gmail {
                items.push(Item::GmLabels);
            }
            if m.condstore {
                items.push(Item::ModSeq);
            }
            let set = format!("1:{}", baseline - 1);
            let condstore =
                m.condstore && cp.highest_modseq.is_some() && m.examined.highest_modseq.is_some();
            if m.full || !condstore {
                let need = old.len() as u64 * FLAGS_BYTES + COMMAND_BYTES;
                let fetched = self
                    .copy
                    .ledger()
                    .fetch(session, TransferKind::KeepingUp, need, &set, &items)
                    .await?;
                let seen: BTreeSet<u32> = fetched.iter().map(|f| f.uid).collect();
                gone.extend(old.iter().filter(|u| !seen.contains(u)));
                changed.extend(fetched.into_iter().map(|f| Changed {
                    uid: f.uid,
                    flags: f.flags,
                    labels: f.gm_labels,
                    modseq: f.modseq,
                }));
                full_read_at = Some(self.copy.clock.now());
                enumerated = true;
            } else if cp.highest_modseq != m.examined.highest_modseq {
                let modseq = cp.highest_modseq.unwrap_or(0);
                let ledger = self.copy.ledger();
                let need = old.len() as u64 * FLAGS_BYTES / 8 + COMMAND_BYTES;
                let id = ledger.reserve(TransferKind::KeepingUp, need).await?;
                let before = session.received();
                let result = session.uid_fetch_changes(&set, &items, modseq).await;
                ledger.settle(id, session.received() - before).await?;
                let (fetched, vanished) = result?;
                gone.extend(vanished.iter().filter(|u| **u < baseline));
                changed.extend(fetched.into_iter().map(|f| Changed {
                    uid: f.uid,
                    flags: f.flags,
                    labels: f.gm_labels,
                    modseq: f.modseq,
                }));
            }
        }

        // New mail, at once and before the copy's queue; before the
        // enumeration, which counts it among the store's places.
        let readable = m.examined.exists > 0;
        // What left before new mail was read: found there if it came back.
        let mut followed = BTreeSet::new();
        if readable && m.examined.uid_next.is_none_or(|n| n > baseline) {
            self.new_mail(
                session,
                m,
                baseline,
                &mut caught,
                &mut changed,
                &mut uid_next,
            )
            .await?;
            followed = gone.iter().copied().collect();
        }

        if !enumerated {
            let (more, listed) = self.enumerated(session, m, &gone).await?;
            gone.extend(more);
            enumerated = listed;
        }
        // What leaves the Trash, or Spam, may be erased (section 12,
        // "Safety", case 2; spam.md, section 7): only on a complete
        // enumeration, so `VANISHED` there is checked by one, and a full
        // catch-up enumerates it even when the store has nothing there (what
        // an earlier one left to erase is looked at again).
        let trash = matches!(m.place.role, Some(Role::Trash | Role::Junk));
        if trash && !enumerated && (m.full || !gone.is_empty()) {
            // The store's places before the server's: one the sender adds
            // meanwhile is not taken as gone.
            let stored = self.places_of(wire).await?;
            // An empty Trash, as `EXAMINE` ended by its tagged OK said: known
            // whole without a search.
            let seen = if m.examined.exists == 0 {
                BTreeSet::new()
            } else {
                self.every_uid(session, m.examined.exists).await?
            };
            gone = stored.into_iter().filter(|u| !seen.contains(u)).collect();
            enumerated = true;
        }

        // Something left that the read of new mail did not follow (#189):
        // it may be there again under a UID past what was read, the session
        // having heard of the move only since. Read from there, so that it
        // is found at one place at least.
        if readable && m.trust_gone && gone.iter().any(|u| !followed.contains(u)) {
            let from = uid_next.unwrap_or(baseline);
            self.new_mail(session, m, from, &mut caught, &mut changed, &mut uid_next)
                .await?;
        }

        if !m.trust_gone {
            gone.clear();
        }
        let applied = self
            .caught_up(m, changed, gone, uid_next, full_read_at)
            .await?;
        caught.changed += applied.changed;
        caught.gone += applied.gone;
        caught.trash_read = trash && enumerated && m.trust_gone;
        Ok(caught)
    }

    /// New mail from UID `from` on, at once and before the copy's queue:
    /// stored by its headers, its changes for `caught_up`, `uid_next` past
    /// it.
    async fn new_mail(
        &self,
        session: &mut ReadSession,
        m: &Mailbox<'_>,
        from: u32,
        caught: &mut Caught,
        changed: &mut Vec<Changed>,
        uid_next: &mut Option<u32>,
    ) -> Result<()> {
        let mut items = vec![Item::Flags, Item::InternalDate, Item::Size];
        if m.gmail {
            items.extend([Item::GmMsgId, Item::GmThrId, Item::GmLabels]);
        }
        if m.condstore {
            items.push(Item::ModSeq);
        }
        items.push(Item::HeaderFields(
            HEADER_FIELDS.iter().map(|f| (*f).to_owned()).collect(),
        ));
        let expected = m
            .examined
            .uid_next
            .map_or(m.examined.exists, |n| n.saturating_sub(from))
            .clamp(1, m.examined.exists.max(1));
        let mut fetched = self
            .copy
            .ledger()
            .fetch(
                session,
                TransferKind::NewMail,
                u64::from(expected) * HEADER_BYTES + COMMAND_BYTES,
                &format!("{from}:*"),
                &items,
            )
            .await?;
        // `N:*` names the last message even when N is past it.
        fetched.retain(|f| f.uid >= from);
        if let Some(last) = fetched.iter().map(|f| f.uid).max() {
            *uid_next = Some(uid_next.map_or(last + 1, |n| n.max(last + 1)));
        }
        match self.put_new(&fetched, m).await? {
            Some((ids, stored)) => {
                caught.new += stored;
                changed.extend(fetched.iter().map(|f| Changed {
                    uid: f.uid,
                    flags: f.flags.clone(),
                    labels: f.gm_labels.clone(),
                    modseq: f.modseq,
                }));
                if m.place.how == How::Whole && !ids.is_empty() {
                    caught.left_headers |= self.bodies(session, m, &fetched, ids).await?;
                }
            }
            // The store is paused (disk full): nothing new is stored, so
            // the checkpoint stays where this read started and the next
            // catch-up, once space is back, asks for it again.
            None => *uid_next = Some(from),
        }
        Ok(())
    }

    /// When EXISTS is not what the store expects, a UID enumeration finds
    /// what left (no ESEARCH: the library's parser cannot read its
    /// answers). The places gone, beyond `known`, and whether the mailbox
    /// was enumerated.
    async fn enumerated(
        &self,
        session: &mut ReadSession,
        m: &Mailbox<'_>,
        known: &[u32],
    ) -> Result<(Vec<u32>, bool)> {
        let places = self.places_of(&m.place.wire).await?;
        let below_next = |u: &&u32| m.examined.uid_next.is_none_or(|n| **u < n);
        let expected = places
            .iter()
            .filter(below_next)
            .filter(|u| !known.contains(u))
            .count();
        if expected == m.examined.exists as usize {
            return Ok((Vec::new(), false));
        }
        let seen = self.every_uid(session, m.examined.exists).await?;
        let gone = places
            .into_iter()
            .filter(|u| !seen.contains(u) && !known.contains(u))
            .collect();
        Ok((gone, true))
    }

    /// Gmail's INBOX and Drafts: where All Mail's messages are found there.
    async fn located(
        &self,
        session: &mut ReadSession,
        m: &Mailbox<'_>,
        cp: Checkpoint,
    ) -> Result<Caught> {
        let mut caught = Caught::default();
        let wire = m.place.wire.clone();
        let places = self.places_of(&wire).await?;
        let baseline = cp
            .uid_next
            .unwrap_or_else(|| places.last().map_or(1, |u| u + 1));
        let mut uid_next = m.examined.uid_next;
        if m.examined.exists > 0 && m.examined.uid_next.is_none_or(|n| n > baseline) {
            let expected = m
                .examined
                .uid_next
                .map_or(m.examined.exists, |n| n - baseline)
                .clamp(1, m.examined.exists.max(1));
            let mut fetched = self
                .copy
                .ledger()
                .fetch(
                    session,
                    TransferKind::KeepingUp,
                    u64::from(expected) * 64 + COMMAND_BYTES,
                    &format!("{baseline}:*"),
                    &[Item::GmMsgId],
                )
                .await?;
            fetched.retain(|f| f.uid >= baseline);
            let validity = m.validity;
            let pairs: Vec<(GmMsgId, Uid)> = fetched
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
            let ids: Vec<GmMsgId> = pairs.iter().map(|(gm, _)| *gm).collect();
            let began = m.began;
            let (known, held) = self
                .copy
                .storage
                .run(move |s| {
                    let known = s.by_gm_msgid(&ids)?;
                    let held = s.locate(&pairs, Some(began))?;
                    Ok::<_, owl_store::StoreError>((known, held))
                })
                .await??;
            // A message All Mail has not given yet is located next time; so
            // is one the sender settled since this read began.
            let first_unknown = fetched
                .iter()
                .zip(&known)
                .filter(|(f, k)| {
                    k.is_none() || f.gm_msgid.is_some_and(|gm| held.contains(&GmMsgId(gm)))
                })
                .map(|(f, _)| f.uid)
                .min();
            let last = fetched.iter().map(|f| f.uid).max();
            uid_next = match (first_unknown, last) {
                (Some(first), _) => Some(first),
                (None, Some(last)) => Some(uid_next.map_or(last + 1, |n| n.max(last + 1))),
                (None, None) => uid_next,
            };
            caught.new += known.iter().flatten().count() as u64;
        }
        let mut gone = Vec::new();
        if m.full {
            let stored = self.places_of(&wire).await?;
            let seen = self.every_uid(session, m.examined.exists).await?;
            gone = stored.into_iter().filter(|u| !seen.contains(u)).collect();
        } else {
            gone.extend(self.enumerated(session, m, &[]).await?.0);
        }
        if !m.trust_gone {
            gone.clear();
        }
        let applied = self.caught_up(m, Vec::new(), gone, uid_next, None).await?;
        caught.gone += applied.gone;
        Ok(caught)
    }

    /// New messages by their headers: stored, or their new place added to
    /// the message already here (Gmail's ids, SYNC-10), and put in
    /// conversations. The ids of those still header-only, and how many
    /// rows were new; `None` when the store is paused and stored nothing.
    async fn put_new(
        &self,
        fetched: &[Fetched],
        m: &Mailbox<'_>,
    ) -> Result<Option<(Vec<LocalId>, u64)>> {
        let wire = m.place.wire.clone();
        let validity = m.validity;
        let fetched = fetched.to_vec();
        let account = self.copy.settings().account.clone();
        let put = self
            .copy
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
                let put = s.put_arrived(&batch);
                let puts = paused_or(s, put)?;
                if let Err(e) = crate::threads::thread_new(s) {
                    tracing::warn!(error = %e, "putting new messages in conversations");
                }
                let stored = puts
                    .iter()
                    .filter(|p| matches!(p, owl_store::Put::Stored(_)))
                    .count() as u64;
                let ids: Vec<LocalId> = puts.iter().map(|p| p.id()).collect();
                let headers = s.header_only(&ids)?;
                Ok::<_, owl_store::PutError>((headers, stored))
            })
            .await?;
        match put {
            Ok(done) => Ok(Some(done)),
            Err(e) => match put_error(e)? {
                Some(Outcome::DiskFull) => Ok(None),
                _ => Ok(Some((Vec::new(), 0))),
            },
        }
    }

    /// New mail's bodies, at once, while the budget's share for new mail
    /// allows. Whether some were left by their headers.
    async fn bodies(
        &self,
        session: &mut ReadSession,
        m: &Mailbox<'_>,
        fetched: &[Fetched],
        ids: Vec<LocalId>,
    ) -> Result<bool> {
        // The same message at two of the new UIDs is fetched once.
        let mut queue: Vec<Queued> = Vec::new();
        let by_uid: std::collections::HashMap<u32, &Fetched> =
            fetched.iter().map(|f| (f.uid, f)).collect();
        let ids_by_uid = self.ids_at(m, fetched).await?;
        for (uid, id) in ids_by_uid {
            if !ids.contains(&id) || queue.iter().any(|q| q.id == id) {
                continue;
            }
            let Some(f) = by_uid.get(&uid) else { continue };
            let Some(nz) = NonZeroU32::new(uid) else {
                continue;
            };
            queue.push(Queued {
                id,
                at: Uid {
                    mailbox: m.place.wire.clone(),
                    validity: m.validity,
                    uid: nz,
                },
                size: u64::from(f.size.unwrap_or(0)),
                internal_date: f.internal_date.map_or(0, |d| d.unix),
            });
        }
        // Newest first, as the copy.
        queue.sort_by_key(|q| std::cmp::Reverse((q.internal_date, q.id.0)));
        let settings = self.copy.settings();
        let ceiling = settings.budget / NEW_MAIL_SHARE.1 * NEW_MAIL_SHARE.0;
        let mut left = false;
        while !queue.is_empty() {
            let free = self.copy.ledger().free(ceiling).await?;
            let mut batch: Vec<Queued> = Vec::new();
            while let Some(next) = queue.first() {
                let mut with = batch.clone();
                with.push(next.clone());
                if batch.len() >= NEW_MAIL_BATCH || batch_bytes(&with) > free {
                    break;
                }
                batch = with;
                queue.remove(0);
            }
            if batch.is_empty() {
                tracing::info!(
                    messages = queue.len(),
                    "new mail over the budget's share: kept by its headers"
                );
                left = true;
                break;
            }
            match self
                .copy
                .fetch_group(session, batch, m.gmail, TransferKind::NewMail)
                .await?
            {
                None | Some(Outcome::Yielded) => {}
                // The disk refused: the rest waits, by its headers.
                Some(_) => {
                    left = true;
                    break;
                }
            }
        }
        Ok(left)
    }

    /// The stored message at each of `fetched`'s UIDs.
    async fn ids_at(&self, m: &Mailbox<'_>, fetched: &[Fetched]) -> Result<Vec<(u32, LocalId)>> {
        let wire = m.place.wire.clone();
        let uids: Vec<u32> = fetched.iter().map(|f| f.uid).collect();
        let placed = self.copy.storage.run(move |s| s.placed(&wire)).await??;
        let wanted: BTreeSet<u32> = uids.into_iter().collect();
        Ok(placed
            .into_iter()
            .filter(|p| wanted.contains(&p.uid))
            .map(|p| (p.uid, p.id))
            .collect())
    }

    async fn caught_up(
        &self,
        m: &Mailbox<'_>,
        changed: Vec<Changed>,
        gone: Vec<u32>,
        uid_next: Option<u32>,
        full_read_at: Option<i64>,
    ) -> Result<owl_store::Applied> {
        let wire = m.place.wire.clone();
        let validity = m.validity;
        let examined = m.examined;
        let began = m.began;
        let applied = self
            .copy
            .storage
            .run(move |s| {
                s.caught_up(&CaughtUp {
                    mailbox: &wire,
                    validity,
                    changed: &changed,
                    gone: &gone,
                    highest_modseq: examined.highest_modseq,
                    uid_next,
                    exists: Some(examined.exists),
                    full_read_at,
                    began: Some(began),
                })
            })
            .await??;
        if applied.changed > 0 || applied.gone > 0 {
            tracing::info!(
                changed = applied.changed,
                gone = applied.gone,
                "caught up with the server"
            );
        }
        if applied.older > 0 {
            tracing::info!(
                messages = applied.older,
                "a read older than the store's state, not written"
            );
        }
        Ok(applied)
    }

    /// `UID SEARCH ALL`, charged to the ledger: every UID of the examined
    /// mailbox, by an answer ended with a tagged OK.
    async fn every_uid(&self, session: &mut ReadSession, exists: u32) -> Result<BTreeSet<u32>> {
        let ledger = self.copy.ledger();
        let need = u64::from(exists) * UID_BYTES + COMMAND_BYTES;
        let id = ledger.reserve(TransferKind::KeepingUp, need).await?;
        let before = session.received();
        let result = session.uid_search("ALL").await;
        ledger.settle(id, session.received() - before).await?;
        Ok(result?.into_iter().collect())
    }
}

/// One mailbox being caught up.
struct Mailbox<'p> {
    place: &'p Place,
    validity: UidValidity,
    examined: owl_imap::Examined,
    gmail: bool,
    /// MODSEQs can be asked.
    condstore: bool,
    full: bool,
    trust_gone: bool,
    /// The change feed's last seq before the mailbox was read.
    began: i64,
}

/// Whether a catch-up of `which` takes `place`.
fn takes(which: Which, place: &Place, gmail: bool) -> bool {
    let inbox = place.role == Some(Role::Inbox);
    match which {
        Which::All => true,
        Which::Inbox if gmail => inbox || place.role == Some(Role::All),
        Which::Inbox => inbox,
        Which::Regular if gmail => inbox || place.role == Some(Role::All),
        Which::Regular => true,
        Which::Others => {
            gmail && matches!(place.role, Some(Role::Trash | Role::Junk | Role::Drafts))
        }
    }
}
