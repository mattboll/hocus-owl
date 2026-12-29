//! Plus tard: a day's folder on a plain server, made when missing; on
//! Gmail, the past days' empty labels hocus-owl created, removed once
//! nothing waits; a return whose labels the phone took away, left alone.

use std::collections::BTreeMap;

use owl_imap::{Deleted, GestureSession, Kind};
use owl_store::Attribute;
use owl_types::later_day;

use super::{Now, Sender, Stop, failure};
use crate::copy::CopyError;
use crate::storage::Storage;

impl<S: Storage> Sender<'_, S> {
    /// A Plus tard day's folder on a plain server, on the wire: made when
    /// missing (`CREATE`, which says so when it exists), once a sending.
    /// `None` when the server cannot name it.
    pub(super) async fn later_folder(
        &self,
        session: &mut GestureSession,
        label: &str,
    ) -> Result<Option<String>, Stop> {
        let known = self
            .later_made
            .lock()
            .unwrap_or_else(|e| e.into_inner())
            .get(label)
            .cloned();
        if let Some(wire) = known {
            return Ok(Some(wire));
        }
        let Some(name) = session.later_folder(label) else {
            return Ok(None);
        };
        let created = session
            .create(&name)
            .await
            .map_err(|e| self.stop(failure(e, None), false))?;
        if !created.existed {
            tracing::info!("a Plus tard day's folder created");
        }
        self.later_made
            .lock()
            .unwrap_or_else(|e| e.into_inner())
            .insert(label.to_owned(), created.wire.clone());
        Ok(Some(created.wire))
    }

    /// The past days' Plus tard labels hocus-owl created, removed on Gmail
    /// where `STATUS`, just before, says they are empty: a label is not
    /// mail, and no mail is touched. One the server no longer has is
    /// forgotten; one holding mail stays.
    pub(super) async fn tidy(
        &self,
        session: &mut GestureSession,
        today: &str,
    ) -> Result<(), CopyError> {
        let day = today.to_owned();
        let names = self.store(move |s| s.own_later_past(&day)).await?;
        for name in names {
            if let Err(e) = session.own(&name) {
                tracing::warn!(error = %e, "a Plus tard label not of this account's roots");
                continue;
            }
            let gone = match session.delete_later(&name, today).await {
                Ok(Deleted::Deleted) => {
                    tracing::info!("a past, empty Plus tard label removed");
                    true
                }
                Ok(Deleted::Gone) => true,
                Ok(Deleted::NotEmpty) => false,
                Err(e) if matches!(e.kind(), Kind::Misuse(_)) => {
                    tracing::warn!(error = %e, "a Plus tard label left");
                    false
                }
                Err(e) => return Err(CopyError::Imap(e)),
            };
            if gone {
                self.store(move |s| s.forget_own(&name)).await?;
            }
        }
        Ok(())
    }
}

pub(super) fn is_later(attribute: &Attribute) -> bool {
    matches!(attribute, Attribute::Label(name) if later_day(name).is_some())
}

/// A return's target whose Plus tard labels are all gone from the server:
/// the phone dealt with it, and nothing comes back (section 8).
pub(super) fn later_gone(before: &BTreeMap<Attribute, bool>, now: &Now) -> bool {
    let labels: Vec<&Attribute> = before
        .iter()
        .filter(|(a, was)| **was && is_later(a))
        .map(|(a, _)| a)
        .collect();
    !labels.is_empty() && labels.iter().all(|a| !now.get(a))
}
