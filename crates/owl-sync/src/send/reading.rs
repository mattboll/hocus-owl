//! Reading the server before anything is sent (SYNC-05, SYNC-14): each
//! target's state where the store has it, and on a plain server where a
//! move whose answer was lost may have taken it.

use std::collections::{BTreeMap, HashMap};

use owl_imap::{Fetched, GestureSession, Item, uid_set};
use owl_store::{Attribute, TargetResult};
use owl_types::{LocalId, Uid, UidValidity, later_label};

use super::later::later_gone;
use super::moves::{Dest, destination};
use super::{CHUNK, Failure, JUNK, Now, Run, Sender, Server, failure, folder, gmail_place};
use crate::storage::Storage;

impl<S: Storage> Sender<'_, S> {
    /// Reads each target's state on the server, and what is still to send:
    /// as the record wants already, it is done (an undo deciding: left to
    /// the phone); found nowhere, moot.
    pub(super) async fn read(
        &self,
        session: &mut GestureSession,
        server: &Server,
        runs: &mut [Run],
        deciding: bool,
        returning: bool,
    ) -> Result<(), Failure> {
        *self.selected() = None;
        let now = if server.gmail {
            read_gmail(session, runs).await?
        } else {
            let mut now = read_plain(session, runs).await?;
            find_moved(session, server, runs, &mut now).await?;
            now
        };
        for run in runs.iter_mut() {
            let Some(now) = now.get(&run.message) else {
                run.result = Some(TargetResult::Moot);
                continue;
            };
            run.want = run
                .before
                .iter()
                .filter(|(attribute, was)| now.get(attribute) == **was)
                .map(|(attribute, was)| (attribute.clone(), !*was))
                .collect();
            run.modseq = now.modseq;
            run.answer.flags.clone_from(&now.flags);
            run.answer.labels.clone_from(&now.labels);
            run.answer.modseq = now.read_at.clone().zip(now.modseq);
            if !server.gmail
                && destination(&intent(&run.before)).is_some()
                && destination(&run.want).is_none()
            {
                // Moved already (by this record before a cut, or the
                // phone): the place it left is no longer its own.
                let left = run
                    .places
                    .iter()
                    .find(|p| folder(p) && !now.at.contains(&p.uid));
                if let Some(left) = left {
                    let to = now
                        .at
                        .iter()
                        .find(|at| !run.places.iter().any(|p| p.uid == **at))
                        .cloned();
                    run.answer.moved = Some((left.uid.clone(), to));
                }
            }
            if run.want.is_empty() {
                run.result = Some(if deciding {
                    TargetResult::Moot
                } else {
                    TargetResult::Done
                });
            } else if returning && later_gone(&run.before, now) {
                // The phone dealt with it (section 8): nothing comes back.
                run.result = Some(TargetResult::Moot);
            }
        }
        Ok(())
    }
}

/// What a record wants of a target: each attribute it changes, set.
fn intent(before: &BTreeMap<Attribute, bool>) -> BTreeMap<Attribute, bool> {
    before.iter().map(|(a, was)| (a.clone(), !*was)).collect()
}

/// A plain server's folder as the journal names it: a Plus tard day's by
/// its label, whatever the server's delimiter.
fn folder_name(mailbox: &str) -> String {
    later_label(mailbox).unwrap_or_else(|| mailbox.to_owned())
}

pub(super) fn now_of(f: &Fetched, gmail: bool, at: &Uid) -> Now {
    let flags = f.flags.clone().unwrap_or_default();
    let mut now = Now {
        seen: flags.iter().any(|x| x == "\\Seen"),
        flags: f.flags.clone(),
        labels: f.gm_labels.clone(),
        modseq: f.modseq,
        read_at: Some(at.clone()),
        at: vec![at.clone()],
        ..Now::default()
    };
    if gmail {
        for label in f.gm_labels.iter().flatten() {
            if label == "\\Inbox" {
                now.inbox = true;
            } else {
                now.names.insert(label.clone());
            }
        }
    } else {
        now.names
            .extend(flags.iter().filter(|x| !x.starts_with('\\')).cloned());
    }
    now
}

/// Gmail: each target read in All Mail by its UID there; one found nowhere
/// is gone from the server (SYNC-05).
async fn read_gmail(
    session: &mut GestureSession,
    runs: &[Run],
) -> Result<HashMap<LocalId, Now>, Failure> {
    let mut by_mailbox: BTreeMap<String, Vec<(LocalId, Uid)>> = BTreeMap::new();
    for run in runs.iter().filter(|r| r.result.is_none()) {
        if let Some(p) = gmail_place(run) {
            by_mailbox
                .entry(p.uid.mailbox.clone())
                .or_default()
                .push((run.message, p.uid.clone()));
        }
    }
    let items = [Item::Flags, Item::GmLabels, Item::ModSeq];
    let mut out = HashMap::new();
    for (mailbox, members) in by_mailbox {
        fetch_in(session, &mailbox, &members, &items, true, &mut out).await?;
    }
    Ok(out)
}

/// A plain server: each target read at each of its places, and at the copy
/// a move without MOVE made; in the inbox when found at its INBOX place.
async fn read_plain(
    session: &mut GestureSession,
    runs: &[Run],
) -> Result<HashMap<LocalId, Now>, Failure> {
    let mut by_mailbox: BTreeMap<String, Vec<(LocalId, Uid)>> = BTreeMap::new();
    for run in runs.iter().filter(|r| r.result.is_none()) {
        let copied = run.copied.iter().map(|uid| (uid.clone(), None));
        let places = run
            .places
            .iter()
            .map(|p| (p.uid.clone(), p.special_use.clone()));
        for (uid, special_use) in places.chain(copied) {
            // Spam's mail is read there: only Lu and Non lu reach one.
            if !matches!(special_use.as_deref(), None | Some("\\Archive" | JUNK)) {
                continue;
            }
            by_mailbox
                .entry(uid.mailbox.clone())
                .or_default()
                .push((run.message, uid));
        }
    }
    let items = [Item::Flags, Item::ModSeq];
    let mut out = HashMap::new();
    for (mailbox, members) in by_mailbox {
        fetch_in(session, &mailbox, &members, &items, false, &mut out).await?;
    }
    Ok(out)
}

/// A plain server's mail found at none of its places, which a move of its
/// record may have taken (its answer lost: SYNC-14): looked for where the
/// move goes, by its Message-ID, found there once or not at all.
async fn find_moved(
    session: &mut GestureSession,
    server: &Server,
    runs: &[Run],
    now: &mut HashMap<LocalId, Now>,
) -> Result<(), Failure> {
    let mut by_mailbox: BTreeMap<String, Vec<(LocalId, &str)>> = BTreeMap::new();
    for run in runs
        .iter()
        .filter(|r| r.result.is_none() && !now.contains_key(&r.message))
    {
        let Some(id) = &run.message_id else {
            continue;
        };
        let to = match destination(&intent(&run.before)) {
            Some(Dest::Inbox) => "INBOX".to_owned(),
            Some(Dest::Archive) => match &server.archive {
                Some(archive) if archive.listed => archive.wire.clone(),
                _ => continue,
            },
            // A day's folder: its name on the wire is its name, Plus
            // tard's roots being ASCII.
            Some(Dest::Later(label)) => match session.later_folder(&label) {
                Some(folder) => folder,
                None => continue,
            },
            None => continue,
        };
        by_mailbox
            .entry(to)
            .or_default()
            .push((run.message, id.as_str()));
    }
    for (mailbox, members) in by_mailbox {
        let selected = session
            .select(&mailbox)
            .await
            .map_err(|e| failure(e, None))?;
        let Some(validity) = selected
            .examined
            .uid_validity
            .and_then(std::num::NonZeroU32::new)
        else {
            continue;
        };
        for (message, id) in members {
            if id.contains(['"', '\\']) || !id.is_ascii() {
                continue;
            }
            let found = session
                .read()
                .uid_search(&format!("HEADER Message-ID \"{id}\""))
                .await
                .map_err(|e| failure(e, None))?;
            let [uid] = found[..] else { continue };
            let set = uid.to_string();
            let items = askable(session, &[Item::Flags, Item::ModSeq]);
            let fetched = session
                .read()
                .uid_fetch(&set, &items, None)
                .await
                .map_err(|e| failure(e, None))?;
            let Some(f) = fetched.into_iter().find(|f| f.uid == uid) else {
                continue;
            };
            let Some(uid) = std::num::NonZeroU32::new(uid) else {
                continue;
            };
            let at = Uid {
                mailbox: mailbox.clone(),
                validity: UidValidity(validity),
                uid,
            };
            let mut found = now_of(&f, false, &at);
            found.inbox = mailbox.eq_ignore_ascii_case("INBOX");
            if !found.inbox {
                found.names.insert(folder_name(&mailbox));
            }
            now.insert(message, found);
        }
    }
    Ok(())
}

/// Reads `members` in `mailbox`, merged into `out`: a message found at
/// several places is read, in the inbox if one of them is INBOX, and its
/// folders' names joined to its keywords.
pub(super) async fn fetch_in(
    session: &mut GestureSession,
    mailbox: &str,
    members: &[(LocalId, Uid)],
    items: &[Item],
    gmail: bool,
    out: &mut HashMap<LocalId, Now>,
) -> Result<(), Failure> {
    session
        .select(mailbox)
        .await
        .map_err(|e| failure(e, None))?;
    let items = askable(session, items);
    for chunk in members.chunks(CHUNK) {
        let uids: Vec<u32> = chunk.iter().map(|(_, u)| u.uid.get()).collect();
        let set = uid_set(&uids).map_err(Failure::Bug)?;
        let fetched = session
            .read()
            .uid_fetch(&set, &items, None)
            .await
            .map_err(|e| failure(e, None))?;
        for (message, at) in chunk {
            let Some(f) = fetched.iter().find(|f| f.uid == at.uid.get()) else {
                continue;
            };
            let now = now_of(f, gmail, at);
            let inbox = !gmail && at.mailbox.eq_ignore_ascii_case("INBOX");
            match out.get_mut(message) {
                None => {
                    let mut now = now;
                    if !gmail {
                        now.inbox = inbox;
                        if !inbox {
                            now.names.insert(folder_name(&at.mailbox));
                        }
                    }
                    out.insert(*message, now);
                }
                Some(seen) => {
                    seen.at.push(at.clone());
                    if inbox {
                        seen.inbox = true;
                        seen.seen = now.seen;
                        seen.flags = now.flags;
                        seen.modseq = now.modseq;
                        seen.read_at = now.read_at;
                    } else {
                        seen.names.insert(folder_name(&at.mailbox));
                    }
                }
            }
        }
    }
    Ok(())
}

/// `items` as the server can give them: MODSEQ only with CONDSTORE.
pub(super) fn askable(session: &mut GestureSession, items: &[Item]) -> Vec<Item> {
    let condstore = session.read().condstore();
    items
        .iter()
        .filter(|i| condstore || **i != Item::ModSeq)
        .cloned()
        .collect()
}
