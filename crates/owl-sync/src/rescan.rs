//! The rescan (search-mcp.md, section 7): the messages stored before the
//! set-apart rules, or checked under older ones, checked again from their
//! blobs (their snippets filled on the way), newest first, a few at a time
//! on the store's thread.

use owl_store::{Apart, ReadError, RescanAt, Store, StoreError};

use owl_types::apart::UNSURE;

use crate::apart::{of_headers, version};

/// What one step of the rescan did.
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
            match store.read_raw(m.id) {
                Ok(raw) => {
                    let message = crate::message::read_whole(&raw, m.internal_date);
                    let snippet = owl_store::snippet(&message);
                    store.rechecked(m.id, message.apart, snippet.as_deref())?;
                }
                Err(ReadError::Store(e)) => return Err(e),
                Err(e) => {
                    // Its file is gone or altered: nothing to check it by.
                    tracing::warn!(message = m.id.0, error = %e, "a message cannot be read: unsure");
                    store.rechecked(
                        m.id,
                        Apart {
                            reasons: UNSURE,
                            version,
                        },
                        None,
                    )?;
                }
            }
        }
        checked += 1;
    }
    Ok(Rescanned {
        checked,
        next: page.next,
    })
}
