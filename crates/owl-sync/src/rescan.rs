//! The rescans, newest first, a few messages at a time on the store's
//! thread, each from their blobs: the set-apart check (search-mcp.md,
//! section 7) for messages stored before its rules or checked under older
//! ones, or indexed under another way of deciding visible text, their
//! index entries and snippets worked out again on the way; and the facts
//! (window-reading.md, section 14) for messages stored before them or
//! under older rules.

use owl_facts::Facts;
use owl_store::{Apart, ReadError, RescanAt, Store, StoreError};
use owl_types::LocalId;
use owl_types::apart::UNSURE;

use crate::apart::{of_headers, version};
use crate::message::read_whole;

/// What one step of a rescan did.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct Rescanned {
    /// Messages checked again.
    pub checked: u64,
    /// Where the next step starts; `None` once the oldest was looked at.
    pub next: Option<RescanAt>,
}

/// Messages looked at in one step: enough to skip what is checked quickly,
/// few enough that the writer never holds long.
const SCAN: u32 = 2_000;
/// Messages checked again in one step, each read from its blob and parsed.
const CHECK: usize = 25;

/// One step of the rescan, on the store's thread, from `after` (`None`:
/// the newest message). Nothing is remembered between steps but where
/// they are: a kill mid-rescan costs the walk down to where it was, the
/// messages left unchecked staying set apart until it gets there.
pub fn rescan_step(store: &mut Store, after: Option<RescanAt>) -> Result<Rescanned, StoreError> {
    let version = version();
    if version == 0 {
        // No rules: nothing can be checked, and everything stays unsure.
        return Ok(Rescanned {
            checked: 0,
            next: None,
        });
    }
    let page = store.to_recheck(after, SCAN, CHECK)?;
    let mut checked = 0;
    for m in &page.to_check {
        if m.headers_only {
            // Its subject is what there is; its Content-Type is not kept.
            store.rechecked(m.id, of_headers(&m.subject, None, true), None)?;
        } else {
            match read(store, m.id)? {
                Some(raw) => {
                    let message = read_whole(&raw, m.internal_date, None);
                    store.rechecked(m.id, message.apart, Some(&message))?;
                }
                None => store.rechecked(
                    m.id,
                    Apart {
                        reasons: UNSURE,
                        version,
                    },
                    None,
                )?,
            }
        }
        checked += 1;
    }
    Ok(Rescanned {
        checked,
        next: page.next,
    })
}

/// One step of the facts' rescan, for mail received in `account`: the
/// step's facts committed together, and the store's version once the
/// oldest message is reached. A kill loses at most the step it was in.
pub fn facts_step(
    store: &mut Store,
    after: Option<RescanAt>,
    account: &owl_facts::Account,
) -> Result<Rescanned, StoreError> {
    let page = store.facts_due(after, SCAN, CHECK)?;
    let mut worked = Vec::with_capacity(page.to_check.len());
    for m in &page.to_check {
        // A header-only message's fields are not kept: its facts come when
        // it is made whole. One that does not read has none.
        let facts = if m.headers_only {
            Facts::default()
        } else {
            match read(store, m.id)? {
                Some(raw) => read_whole(&raw, m.internal_date, Some(account))
                    .facts
                    .unwrap_or_default(),
                None => Facts::default(),
            }
        };
        worked.push((m.id, facts));
    }
    store.set_facts(&worked)?;
    if page.next.is_none() {
        store.facts_done()?;
    }
    Ok(Rescanned {
        checked: worked.len() as u64,
        next: page.next,
    })
}

/// A message's bytes; `None` when its file is gone or altered (logged).
fn read(store: &mut Store, id: LocalId) -> Result<Option<Vec<u8>>, StoreError> {
    match store.read_raw(id) {
        Ok(raw) => Ok(Some(raw)),
        Err(ReadError::Store(e)) => Err(e),
        Err(e) => {
            tracing::warn!(message = id.0, error = %e, "a message cannot be read");
            Ok(None)
        }
    }
}
