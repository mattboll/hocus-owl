//! Phase 1: every mailbox's headers walked down from its checkpoint;
//! Gmail's INBOX and Drafts located in `\All`; a new UIDVALIDITY re-mapped
//! (SYNC-02).

use std::collections::BTreeMap;
use std::num::NonZeroU32;

use owl_imap::{Fetched, Item, ReadSession, Role};
use owl_store::{NewMessage, Store, StoreError, TransferKind, Walk};
use owl_types::{GmMsgId, LocalId, Uid, UidValidity};

use crate::clock::Clock;
use crate::message::{self, HEADER_FIELDS};
use crate::storage::Storage;
use crate::survey::{FOLDER_LIMITS, Warning};

use super::{
    COMMAND_BYTES, Copy, HEADER_BYTES, Outcome, Place, Result, Step, UID_RANGE, paused_or,
    put_error,
};

impl<'a, S: Storage, C: Clock> Copy<'a, S, C> {
    /// Phase 1 in one mailbox: its headers by UID ranges, newest first,
    /// from its checkpoint down.
    pub(super) async fn walk(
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
                .ledger()
                .fetch(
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
    pub(super) async fn locate(&self, session: &mut ReadSession, place: &Place) -> Step {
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
            .ledger()
            .fetch(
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
                s.locate(&places, None)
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
            .ledger()
            .fetch(session, TransferKind::Headers, need, "1:*", &items)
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
