//! Drafts' uploads (writing.md section 4, SYNC-12, SYNC-50): every few
//! seconds, each account's drafts whose upload is due (30 seconds after
//! the last change, on close; a draft over 1 MB at most every 10 minutes
//! while open) are built into a version and recorded; the gestures' sender
//! appends it. A draft on the server beside which the copy brought one
//! written elsewhere is due too, once (#235): its record reads Drafts, and
//! ours yields or the conflict is raised. Past 300 MB uploaded in 24 hours,
//! drafts wait here, and the foot says why. Nothing is recorded where
//! drafts stay here.

use std::sync::Arc;
use std::time::Duration;

use owl_store::{DAY_BYTES, KeptHere};
use owl_sync::Storage;

use crate::daemon::{Daemon, wall_now};
use crate::writer::Writer;

/// How often the due drafts are looked for.
const EVERY: Duration = Duration::from_secs(5);

/// Runs until the task is dropped.
pub async fn run(daemon: Arc<Daemon>) {
    loop {
        tokio::time::sleep(crate::test_timers::uploads(EVERY)).await;
        for writer in daemon.writers() {
            pass(&daemon, &writer).await;
        }
    }
}

async fn pass(daemon: &Arc<Daemon>, writer: &Writer) {
    let seq = *writer.seq().borrow();
    upload(daemon, writer).await;
    // A test's proof that no draft is uploaded again waits for this.
    if crate::test_timers::passes() {
        tracing::info!(account = %writer.account(), seq, "the uploads' pass");
    }
}

async fn upload(daemon: &Arc<Daemon>, writer: &Writer) {
    let account = writer.account().clone();
    let now = wall_now();
    let due = match writer
        .run(move |s| {
            Ok::<_, owl_store::StoreError>((s.drafts_due(now)?, s.uploaded_since(now - 86_400)?))
        })
        .await
    {
        Ok(Ok(due)) => due,
        Ok(Err(e)) => {
            tracing::error!(account = %account, error = %e, "finding the drafts to upload");
            return;
        }
        Err(owl_sync::Gone) => return,
    };
    let (drafts, uploaded) = due;
    if drafts.is_empty() {
        return;
    }
    let name = match daemon.writer(&account) {
        Ok((_, allowed)) => allowed.name,
        Err(_) => return,
    };
    let lang = crate::gestures::account_lang(writer).await;
    let signature = crate::drafts::plain_signature(daemon, &account);
    let mut recorded = false;
    for draft in drafts {
        let name = name.clone();
        let signature = signature.clone();
        let over_day = uploaded >= DAY_BYTES;
        let done = writer
            .run(move |store| {
                if over_day {
                    if store.kept_here(draft)? != Some(KeptHere::Day) {
                        store.draft_kept_here(draft, KeptHere::Day)?;
                    }
                    return Ok(None);
                }
                Ok(
                    crate::drafts::record_upload(store, &name, draft, lang, &signature)
                        .ok()
                        .flatten(),
                )
            })
            .await;
        match done {
            Ok(Ok(Some(record))) => {
                tracing::info!(account = %account, draft = draft.0, record = record.0, "a draft's upload recorded");
                recorded = true;
            }
            Ok(Ok(None)) => {}
            Ok(Err::<_, owl_store::StoreError>(e)) => {
                tracing::error!(account = %account, draft = draft.0, error = %e, "a draft's upload");
            }
            Err(owl_sync::Gone) => return,
        }
    }
    if recorded {
        writer.outbox().ring();
    }
}
