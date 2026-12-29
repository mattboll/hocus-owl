//! A plain server's places: flags where each message is, and leaving or
//! coming back to the inbox as a move (`UID MOVE`, or a copy checked by
//! `COPYUID` then `\Deleted` and `UID EXPUNGE` of exactly those UIDs:
//! SYNC-04) to the archive folder, made when missing, or to a Plus tard
//! day's folder.

use std::collections::{BTreeMap, HashMap};

use owl_imap::{Archive, GestureSession};
use owl_store::{Attribute, TargetResult};
use owl_types::{Uid, UidValidity, later_day};

use super::flags::plain_delta;
use super::later::is_later;
use super::{
    CHUNK, Failure, Members, NO_COPYUID, NO_UIDPLUS, Pass, Run, Sender, Stop, failure, folder,
    is_inbox, refuse_all, run_at,
};
use crate::storage::Storage;

impl<S: Storage> Sender<'_, S> {
    pub(super) async fn plain(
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
    pub(super) async fn end_move(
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
pub(super) enum Dest {
    Inbox,
    Archive,
    /// By the day's label (`Plus tard/2026-12-03`).
    Later(String),
}

pub(super) fn destination(want: &BTreeMap<Attribute, bool>) -> Option<Dest> {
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
