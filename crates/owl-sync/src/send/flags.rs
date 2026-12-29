//! Flags and Gmail's labels, changed by `UID STORE` where each message is
//! (on Gmail, everything in All Mail), adds before removes, an undo with
//! `UNCHANGEDSINCE` decided again once on `[MODIFIED]` (SYNC-40).

use std::collections::BTreeMap;

use owl_imap::{Delta, Fetched, Flag, GestureSession, Item, Label, uid_set};
use owl_store::Attribute;
use owl_types::Uid;

use super::reading::{askable, now_of};
use super::{
    CHUNK, Failure, Pass, Run, Sender, Server, Stop, failure, folder, gmail_place, is_inbox,
    refuse_all, run_at,
};
use crate::storage::Storage;

impl<S: Storage> Sender<'_, S> {
    pub(super) async fn gmail(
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
    pub(super) async fn store_op(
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
pub(super) fn plain_delta(attribute: &Attribute, value: bool) -> Delta {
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
