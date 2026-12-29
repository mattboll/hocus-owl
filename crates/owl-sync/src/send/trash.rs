//! The Trash (triage.md section 11): `trash` and `untrash`, the user's own,
//! as moves to and from `\Trash`: never `\Deleted` on Gmail, never an
//! `EXPUNGE` of the Trash, never `CLOSE`.
//!
//! On Gmail each message leaves `\All` by `UID MOVE` to `\Trash`, which
//! takes `\Inbox` away; Gmail keeps its other labels there (spike 6), and
//! the record keeps them all the same (SYNC-03). Out of the Trash it goes
//! to INBOX when it was in the inbox, else to `\All`; its place in All
//! Mail is read there, with its `X-GM-MSGID` (which may not survive the
//! round trip: the sync pitfalls' open question 3), and the labels it
//! lacks go back as deltas on that UID. On a plain server it goes to
//! `\Trash` from where it is, and back to where the Trash took it from;
//! without MOVE, a copy checked by `COPYUID`, then `\Deleted` and
//! `UID EXPUNGE` of exactly its source (SYNC-04).
//!
//! Spam's two gestures (spam.md, section 4) take the same path, with
//! `\Junk` in the Trash's place: `spam` moves into it from `\All` (from
//! where each is on a plain server), `not_spam` out of it to INBOX, and
//! their undos back; a server without MOVE and UIDPLUS has no Spam here.
//!
//! Each move's destination is kept by its step: a record cut before its
//! answer finds its messages where they went, and never moves them twice
//! (SYNC-14); one the store cannot place is looked for by its identity,
//! `X-GM-MSGID` or the Message-ID.

use std::collections::{BTreeMap, HashMap};
use std::num::NonZeroU32;

use owl_imap::{Fetched, GestureSession, Item, uid_set};
use owl_store::{Attribute, Place, Record, TargetResult};
use owl_types::{GestureKind, GmMsgId, LocalId, Uid, UidValidity};

use super::reading::{askable, fetch_in, now_of};
use super::{
    ALL, CHUNK, Failure, NO_COPYUID, NO_UIDPLUS, Now, Pass, Run, Sender, Server, Stop, failure,
    refuse_all, run_at,
};
use crate::storage::Storage;

/// Where a target is to leave from, as found.
#[derive(Debug, Clone)]
enum Leave {
    /// Nothing to move: found where it goes, or decided already.
    Nothing,
    /// From this place.
    Move(Uid),
    /// A move without MOVE copied it already: only its source to remove.
    End(Uid),
}

/// What a Trash or Spam record needs of the server besides its targets.
struct Sides<'a> {
    /// Into the box, or out of it.
    into: bool,
    /// What the session tells of the server (Gmail, MOVE).
    server: &'a Server,
    /// `\Trash` or `\Junk`, on the wire.
    bin: &'a str,
    /// Being in it: [`Attribute::Trash`] or [`Attribute::Junk`].
    attribute: Attribute,
    /// Out of it on a plain server: back where the user's own gesture of
    /// that kind took it from; else to INBOX.
    source: Option<GestureKind>,
    /// Gmail's All Mail.
    all: Option<&'a str>,
}

impl Sides<'_> {
    /// A place a target leaves from: All Mail on Gmail, the folder it is in
    /// elsewhere, when it goes into the box; the box when it leaves it.
    fn leaves(&self, place: &Place) -> bool {
        if !self.into {
            return place.uid.mailbox == self.bin;
        }
        if self.server.gmail {
            place.special_use.as_deref() == Some(ALL)
        } else {
            matches!(
                place.special_use.as_deref(),
                None | Some("\\Archive" | "\\Sent")
            )
        }
    }

    fn items(&self) -> Vec<Item> {
        if self.server.gmail {
            vec![Item::Flags, Item::GmLabels, Item::ModSeq]
        } else {
            vec![Item::Flags, Item::ModSeq]
        }
    }
}

impl<S: Storage> Sender<'_, S> {
    /// A `trash` or `untrash` record's targets: found, moved, and on Gmail
    /// their labels put back.
    pub(super) async fn trash(
        &self,
        session: &mut GestureSession,
        server: &Server,
        record: &Record,
        runs: &mut [Run],
        deciding: bool,
    ) -> Result<(), Stop> {
        let refuse = |runs: &mut [Run], words: String| {
            for run in runs.iter_mut().filter(|r| r.result.is_none()) {
                run.result = Some(TargetResult::Refused(words.clone()));
            }
        };
        let spam = matches!(record.kind, GestureKind::Spam | GestureKind::NotSpam);
        let bin = if spam {
            server.junk.as_deref()
        } else {
            server.trash.as_deref()
        };
        let Some(bin) = bin else {
            refuse(
                runs,
                if spam {
                    format!(
                        "{} has no Spam Hocus Owl can move mail to and from: nothing is reported \
                         as spam there",
                        server.service
                    )
                } else {
                    format!(
                        "{} has no Trash: Hocus Owl puts nothing in a Trash there, and deletes \
                         nothing",
                        server.service
                    )
                },
            );
            return Ok(());
        };
        if !server.uidplus {
            refuse(runs, NO_UIDPLUS.to_owned());
            return Ok(());
        }
        if server.gmail && server.all.is_none() {
            refuse(
                runs,
                "Gmail does not show All Mail to IMAP: Hocus Owl cannot move this safely"
                    .to_owned(),
            );
            return Ok(());
        }
        let sides = Sides {
            into: matches!(record.kind, GestureKind::Trash | GestureKind::Spam),
            server,
            bin,
            attribute: if spam {
                Attribute::Junk
            } else {
                Attribute::Trash
            },
            // "Pas un spam" goes to the inbox; its undo's undo, back where
            // the report took it from, as "Remettre" does.
            source: match record.kind {
                GestureKind::Untrash => Some(GestureKind::Trash),
                GestureKind::NotSpam if record.undoes.is_some() => Some(GestureKind::Spam),
                _ => None,
            },
            all: server.all.as_deref(),
        };
        let mut pass = Pass {
            server,
            id: record.id,
            undo: record.undoes.is_some(),
            step: 0,
        };
        let gm: HashMap<LocalId, Option<GmMsgId>> = record
            .targets
            .iter()
            .map(|t| (t.message, t.gm_msgid))
            .collect();
        let to = self.destinations(session, &sides, runs).await?;
        let leave = self
            .locate(session, &sides, runs, &to, &gm, deciding)
            .await
            .map_err(|f| self.stop(f, false))?;

        let mut moves: BTreeMap<(String, String), Vec<(usize, Uid)>> = BTreeMap::new();
        let mut ends: BTreeMap<String, Vec<(usize, Uid)>> = BTreeMap::new();
        for (i, (leave, (run, dest))) in leave.into_iter().zip(runs.iter().zip(&to)).enumerate() {
            if run.result.is_some() {
                continue;
            }
            match leave {
                Leave::Move(from) => moves
                    .entry((from.mailbox.clone(), dest.clone()))
                    .or_default()
                    .push((i, from)),
                Leave::End(from) => ends
                    .entry(from.mailbox.clone())
                    .or_default()
                    .push((i, from)),
                Leave::Nothing => {}
            }
        }
        let mut moved = Vec::new();
        for ((from, dest), members) in moves {
            self.select(session, &from).await?;
            for chunk in members.chunks(CHUNK) {
                self.trash_move(session, &sides, &mut pass, runs, chunk, &dest)
                    .await?;
                moved.extend(chunk.iter().map(|(i, _)| *i));
            }
        }
        for (from, members) in ends {
            self.select(session, &from).await?;
            for chunk in members.chunks(CHUNK) {
                self.end_move(session, &mut pass, runs, chunk).await?;
            }
        }
        if !sides.server.gmail || sides.into {
            return Ok(());
        }
        // Out of Gmail's Trash: its place in All Mail, then its labels back.
        let members: Vec<(usize, Option<Uid>, Option<GmMsgId>)> = moved
            .into_iter()
            .filter_map(|i| {
                let run = runs
                    .get(i)
                    .filter(|run| run.result.is_none() && run.applied)?;
                let at = run.answer.moved.as_ref().and_then(|(_, to)| to.clone());
                Some((i, at, gm.get(&run.message).copied().flatten()))
            })
            .collect();
        let all = sides.all.unwrap_or_default();
        let found = if members.is_empty() {
            HashMap::new()
        } else {
            self.in_all_mail(session, all, &members)
                .await
                .map_err(|f| self.stop(f, true))?
        };
        for (i, _, was) in &members {
            let Some(run) = run_at(runs, *i) else {
                continue;
            };
            match found.get(i) {
                Some((at, fetched)) => {
                    self.settled_in_all_mail(run, &sides, at, fetched, *was)
                        .await?;
                }
                None => {
                    run.result = Some(TargetResult::Refused(
                        "Gmail did not say where it put this message back: its labels were \
                         not put back"
                            .to_owned(),
                    ));
                }
            }
        }
        self.gmail(session, &mut pass, runs).await
    }

    /// Where each target goes: the box; out of it, on Gmail INBOX when it
    /// was in the inbox, else All Mail; on a plain server where the user's
    /// gesture took it from, else INBOX.
    async fn destinations(
        &self,
        session: &GestureSession,
        sides: &Sides<'_>,
        runs: &[Run],
    ) -> Result<Vec<String>, Stop> {
        let inbox = |run: &Run| run.before.get(&Attribute::Inbox) == Some(&false);
        if sides.into {
            return Ok(vec![sides.bin.to_owned(); runs.len()]);
        }
        if sides.server.gmail {
            let all = sides.all.unwrap_or_default();
            return Ok(runs
                .iter()
                .map(|run| if inbox(run) { "INBOX" } else { all }.to_owned())
                .collect());
        }
        let Some(kind) = sides.source else {
            return Ok(vec!["INBOX".to_owned(); runs.len()]);
        };
        let messages: Vec<LocalId> = runs.iter().map(|r| r.message).collect();
        let sources = self
            .store(move |s| {
                messages
                    .iter()
                    .map(|m| s.trash_source(*m, kind))
                    .collect::<Result<Vec<_>, _>>()
            })
            .await?;
        Ok(sources
            .into_iter()
            .map(|from| match from {
                Some(from) if from.mailbox != sides.bin && session.returns_to(&from.mailbox) => {
                    from.mailbox
                }
                _ => "INBOX".to_owned(),
            })
            .collect())
    }

    /// Reads each target where it is to leave from and where its record's
    /// step put it, else finds it by its identity: what is still to change
    /// (`want`), and where it leaves from. One found nowhere is moot; one
    /// found where it goes is done (an undo deciding: the phone's).
    async fn locate(
        &self,
        session: &mut GestureSession,
        sides: &Sides<'_>,
        runs: &mut [Run],
        to: &[String],
        gm: &HashMap<LocalId, Option<GmMsgId>>,
        deciding: bool,
    ) -> Result<Vec<Leave>, Failure> {
        *self.selected() = None;
        let items = sides.items();
        let gmail = sides.server.gmail;
        // Where the store has them.
        let mut by_mailbox: BTreeMap<String, Vec<(LocalId, Uid)>> = BTreeMap::new();
        for run in runs.iter().filter(|r| r.result.is_none()) {
            for place in run.places.iter().filter(|p| sides.leaves(p)) {
                by_mailbox
                    .entry(place.uid.mailbox.clone())
                    .or_default()
                    .push((run.message, place.uid.clone()));
            }
        }
        let mut here: HashMap<LocalId, Now> = HashMap::new();
        for (mailbox, members) in by_mailbox {
            fetch_in(session, &mailbox, &members, &items, gmail, &mut here).await?;
        }
        // Not where the store has them: found by their identity on that
        // side, when the store knows no place there.
        let leave_side = if sides.into {
            sides.all
        } else {
            Some(sides.bin)
        };
        for run in runs.iter().filter(|r| r.result.is_none()) {
            if here.contains_key(&run.message) || run.places.iter().any(|p| sides.leaves(p)) {
                continue;
            }
            let Some(mailbox) = leave_side else { continue };
            let Some(criteria) = identity(gmail, gm.get(&run.message).copied().flatten(), run)
            else {
                continue;
            };
            if let Some((_, now)) = find_one(session, mailbox, &criteria, &items, gmail).await? {
                here.insert(run.message, now);
            }
        }
        // Where a step of this record put them, else found by identity
        // where they go.
        let mut there: HashMap<LocalId, (Uid, Now)> = HashMap::new();
        let mut gmail_back: Vec<(usize, Option<Uid>, Option<GmMsgId>)> = Vec::new();
        for (i, (run, dest)) in runs.iter().zip(to).enumerate() {
            if run.result.is_some() {
                continue;
            }
            let copied = run.copied.clone().filter(|c| {
                c.mailbox == *dest
                    || (gmail && !sides.into && Some(c.mailbox.as_str()) == sides.all)
            });
            let was = gm.get(&run.message).copied().flatten();
            if gmail && !sides.into {
                // Read in All Mail, wherever the move put it.
                if copied.is_some() || !here.contains_key(&run.message) {
                    gmail_back.push((i, copied, was));
                }
                continue;
            }
            if let Some(at) = copied {
                let mut found = HashMap::new();
                fetch_in(
                    session,
                    &at.mailbox,
                    &[(run.message, at.clone())],
                    &items,
                    gmail,
                    &mut found,
                )
                .await?;
                if let Some(now) = found.remove(&run.message) {
                    there.insert(run.message, (at, now));
                    continue;
                }
            }
            if here.contains_key(&run.message) {
                continue;
            }
            let Some(criteria) = identity(gmail, was, run) else {
                continue;
            };
            if let Some(found) = find_one(session, dest, &criteria, &items, gmail).await? {
                there.insert(run.message, found);
            }
        }
        if !gmail_back.is_empty() {
            let all = sides.all.unwrap_or_default();
            let found = self.in_all_mail(session, all, &gmail_back).await?;
            for (i, _, _) in &gmail_back {
                if let (Some((at, fetched)), Some(run)) = (found.get(i), runs.get(*i)) {
                    there.insert(run.message, (at.clone(), now_of(fetched, true, at)));
                }
            }
        }

        let mut leave = vec![Leave::Nothing; runs.len()];
        for ((run, leave), dest) in runs.iter_mut().zip(leave.iter_mut()).zip(to) {
            if run.result.is_some() {
                continue;
            }
            let at_here = here.remove(&run.message);
            let at_there = there.remove(&run.message);
            let leaving = |now: &Now| {
                now.at
                    .iter()
                    .find(|u| (u.mailbox == sides.bin) != sides.into && u.mailbox != *dest)
                    .cloned()
            };
            let (mut now, went) = match (at_here, at_there) {
                (Some(now), None) => {
                    if let Some(from) = leaving(&now) {
                        *leave = Leave::Move(from);
                    }
                    (now, None)
                }
                // Copied by a move without MOVE, its source still there.
                (Some(now), Some((copy, _))) if !sides.server.moves && !gmail => {
                    if let Some(from) = leaving(&now) {
                        run.copied = Some(copy);
                        *leave = Leave::End(from);
                    }
                    (now, None)
                }
                (_, Some((at, now))) => (now, Some(at)),
                (None, None) => {
                    run.result = Some(TargetResult::Moot);
                    continue;
                }
            };
            // Where it is now says whether it is in the box.
            let inside = if went.is_some() {
                sides.into
            } else {
                !sides.into
            };
            match sides.attribute {
                Attribute::Junk => now.junk = inside,
                _ => now.trash = inside,
            }
            run.want = run
                .before
                .iter()
                .filter(|(attribute, was)| now.get(attribute) == **was)
                .map(|(attribute, was)| (attribute.clone(), !*was))
                .collect();
            run.modseq = now.modseq;
            if let Some(at) = went {
                // Gone where it goes (this record before a cut, or the
                // phone): the store learns its place.
                let from = run
                    .places
                    .iter()
                    .find(|p| sides.leaves(p))
                    .map(|p| p.uid.clone());
                if let Some(from) = from {
                    run.answer.moved = Some((from.clone(), Some(at.clone())));
                    run.sent_to = Some(from);
                }
                if gmail && !sides.into {
                    run.places = vec![Place {
                        uid: at,
                        special_use: Some(ALL.to_owned()),
                    }];
                    run.answer.labels.clone_from(&now.labels);
                }
            }
            run.answer.flags.clone_from(&now.flags);
            run.want.remove(&sides.attribute);
            if !matches!(leave, Leave::Nothing) {
                // The move does what it sets: the Trash, and on Gmail a
                // place in the inbox taken away and the labels, which the
                // store stops showing though Gmail keeps them (spike 6).
                run.want.insert(sides.attribute.clone(), sides.into);
            } else if run.want.is_empty() || !gmail || sides.into {
                // Nothing to move: only labels out of Gmail's Trash are
                // left to send (below); else it is done.
                run.want.clear();
                run.result = Some(if deciding {
                    TargetResult::Moot
                } else {
                    TargetResult::Done
                });
            }
        }
        Ok(leave)
    }

    /// One chunk moved from the mailbox selected to `to`: `UID MOVE`, or a
    /// copy checked by `COPYUID` then the end of the move. The destination
    /// kept by the step either way, so a cut before the answer is checked
    /// there.
    async fn trash_move(
        &self,
        session: &mut GestureSession,
        sides: &Sides<'_>,
        pass: &mut Pass<'_>,
        runs: &mut [Run],
        chunk: &[(usize, Uid)],
        to: &str,
    ) -> Result<(), Stop> {
        let uids: Vec<u32> = chunk.iter().map(|(_, u)| u.uid.get()).collect();
        let moved = if sides.server.moves {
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
                validity: UidValidity(NonZeroU32::new(*validity)?),
                uid: NonZeroU32::new(*uid)?,
            })
        };
        let mut kept = Vec::new();
        let mut copied = Vec::new();
        for (i, from) in chunk {
            let Some(run) = run_at(runs, *i) else {
                continue;
            };
            let d = dest(from.uid.get());
            if let Some(d) = &d {
                kept.push((run.message, d.clone()));
            }
            if sides.server.moves {
                run.applied = true;
                run.answer.moved = Some((from.clone(), d));
                run.sent_to = Some(from.clone());
                run.want.clear();
                // Gmail's labels as they are now are the catch-up's to read:
                // the move changed them (`\Inbox` at least).
                run.answer.labels = None;
            } else if let Some(d) = d {
                run.copied = Some(d);
                copied.push((*i, from.clone()));
            } else {
                run.result = Some(TargetResult::Refused(NO_COPYUID.to_owned()));
            }
        }
        self.step_done(pass.id, &mut pass.step, kept).await?;
        if !copied.is_empty() {
            self.end_move(session, pass, runs, &copied).await?;
            for (i, _) in &copied {
                if let Some(run) = run_at(runs, *i) {
                    run.want.clear();
                }
            }
        }
        Ok(())
    }

    /// Gmail: a message out of the Trash, at its All Mail place: the store
    /// learns it, and its Gmail id if it changed; what is left to send is
    /// read from there.
    async fn settled_in_all_mail(
        &self,
        run: &mut Run,
        sides: &Sides<'_>,
        at: &Uid,
        fetched: &Fetched,
        was: Option<GmMsgId>,
    ) -> Result<(), Stop> {
        if let Some(now_id) = fetched.gm_msgid.map(GmMsgId)
            && was.is_some_and(|was| was != now_id)
        {
            let message = run.message;
            let taken = self.store(move |s| s.renumbered(message, now_id)).await?;
            tracing::info!(
                message = message.0,
                taken,
                "a message's Gmail id changed through the Trash"
            );
        }
        let now = now_of(fetched, true, at);
        run.places = vec![Place {
            uid: at.clone(),
            special_use: Some(ALL.to_owned()),
        }];
        if let Some((from, _)) = &run.answer.moved {
            run.answer.moved = Some((from.clone(), Some(at.clone())));
        }
        run.answer.flags.clone_from(&now.flags);
        run.answer.labels.clone_from(&now.labels);
        run.modseq = now.modseq;
        run.want = run
            .before
            .iter()
            .filter(|(attribute, was)| {
                **attribute != sides.attribute && now.get(attribute) == **was
            })
            .map(|(attribute, was)| (attribute.clone(), !*was))
            .collect();
        Ok(())
    }

    /// Gmail: each member's place in All Mail, read there. `at` is where a
    /// move out of the Trash put it (INBOX, whose Gmail id is read, or All
    /// Mail itself); without one, it is found by its Gmail id.
    async fn in_all_mail(
        &self,
        session: &mut GestureSession,
        all: &str,
        members: &[(usize, Option<Uid>, Option<GmMsgId>)],
    ) -> Result<HashMap<usize, (Uid, Fetched)>, Failure> {
        *self.selected() = None;
        let mut uids: HashMap<usize, u32> = HashMap::new();
        let mut ids: HashMap<usize, u64> = HashMap::new();
        let mut elsewhere: BTreeMap<String, Vec<(usize, u32)>> = BTreeMap::new();
        for (i, at, was) in members {
            match at {
                Some(at) if at.mailbox == all => {
                    uids.insert(*i, at.uid.get());
                }
                Some(at) => elsewhere
                    .entry(at.mailbox.clone())
                    .or_default()
                    .push((*i, at.uid.get())),
                None => {
                    if let Some(was) = was {
                        ids.insert(*i, was.0);
                    }
                }
            }
        }
        for (mailbox, list) in elsewhere {
            session
                .select(&mailbox)
                .await
                .map_err(|e| failure(e, None))?;
            for chunk in list.chunks(CHUNK) {
                let set: Vec<u32> = chunk.iter().map(|(_, u)| *u).collect();
                let set = uid_set(&set).map_err(Failure::Bug)?;
                let fetched = session
                    .read()
                    .uid_fetch(&set, &[Item::GmMsgId], None)
                    .await
                    .map_err(|e| failure(e, None))?;
                for (i, uid) in chunk {
                    let id = fetched
                        .iter()
                        .find(|f| f.uid == *uid)
                        .and_then(|f| f.gm_msgid);
                    if let Some(id) = id {
                        ids.insert(*i, id);
                    }
                }
            }
        }
        let selected = session.select(all).await.map_err(|e| failure(e, None))?;
        let Some(validity) = selected
            .examined
            .uid_validity
            .and_then(NonZeroU32::new)
            .map(UidValidity)
        else {
            return Ok(HashMap::new());
        };
        for (i, id) in &ids {
            if uids.contains_key(i) {
                continue;
            }
            let found = session
                .read()
                .uid_search(&format!("X-GM-MSGID {id}"))
                .await
                .map_err(|e| failure(e, None))?;
            if let [uid] = found[..] {
                uids.insert(*i, uid);
            }
        }
        let list: Vec<(usize, u32)> = uids.into_iter().collect();
        let mut out = HashMap::new();
        for chunk in list.chunks(CHUNK) {
            let set: Vec<u32> = chunk.iter().map(|(_, u)| *u).collect();
            let set = uid_set(&set).map_err(Failure::Bug)?;
            let fetched = session
                .read()
                .uid_fetch(
                    &set,
                    &[Item::Flags, Item::GmLabels, Item::ModSeq, Item::GmMsgId],
                    None,
                )
                .await
                .map_err(|e| failure(e, None))?;
            for (i, uid) in chunk {
                let (Some(f), Some(nz)) = (
                    fetched.iter().find(|f| f.uid == *uid),
                    NonZeroU32::new(*uid),
                ) else {
                    continue;
                };
                let at = Uid {
                    mailbox: all.to_owned(),
                    validity,
                    uid: nz,
                };
                out.insert(*i, (at, f.clone()));
            }
        }
        Ok(out)
    }
}

/// How a target is searched for: its Gmail id, or its Message-ID when it
/// is safe to quote.
fn identity(gmail: bool, gm: Option<GmMsgId>, run: &Run) -> Option<String> {
    if gmail {
        return gm.map(|id| format!("X-GM-MSGID {}", id.0));
    }
    let id = run.message_id.as_deref()?;
    (!id.contains(['"', '\\']) && id.is_ascii()).then(|| format!("HEADER Message-ID \"{id}\""))
}

/// The one message `criteria` finds in `mailbox`, read; `None` when none
/// is, or several.
async fn find_one(
    session: &mut GestureSession,
    mailbox: &str,
    criteria: &str,
    items: &[Item],
    gmail: bool,
) -> Result<Option<(Uid, Now)>, Failure> {
    let selected = session
        .select(mailbox)
        .await
        .map_err(|e| failure(e, None))?;
    let Some(validity) = selected
        .examined
        .uid_validity
        .and_then(NonZeroU32::new)
        .map(UidValidity)
    else {
        return Ok(None);
    };
    let found = session
        .read()
        .uid_search(criteria)
        .await
        .map_err(|e| failure(e, None))?;
    let [uid] = found[..] else {
        return Ok(None);
    };
    let items = askable(session, items);
    let fetched = session
        .read()
        .uid_fetch(&uid.to_string(), &items, None)
        .await
        .map_err(|e| failure(e, None))?;
    let (Some(f), Some(nz)) = (
        fetched.into_iter().find(|f| f.uid == uid),
        NonZeroU32::new(uid),
    ) else {
        return Ok(None);
    };
    let at = Uid {
        mailbox: mailbox.to_owned(),
        validity,
        uid: nz,
    };
    let mut now = now_of(&f, gmail, &at);
    if !gmail {
        now.inbox = mailbox.eq_ignore_ascii_case("INBOX");
        if !now.inbox {
            now.names.insert(mailbox.to_owned());
        }
    }
    Ok(Some((at, now)))
}
