//! The attachments' queue (copy.md, section 8): one `hocus-owl-extract` at a
//! time for every account, each account in turn, the mail indexed before
//! and found whatever the worker does. Each outcome is the attachment's
//! status. One worker serves the attachments in turn while there are some
//! (smoothness.md, section 2.3); idle, the queue ends it and waits for a
//! store to change.

use std::path::PathBuf;
use std::sync::Arc;
use std::time::Duration;

use owl_extract::{Hint, Limits, Outcome, Worker};
use owl_store::{Apart, TextStatus};
use tokio::sync::watch;

use crate::daemon::Daemon;
use crate::writer::{ToRead, Writer};

/// After a store refused a job, the queue waits this long, or for a change.
const RETRY: Duration = Duration::from_secs(60);

/// With no attachment to read for this long, the worker ends.
const IDLE: Duration = Duration::from_secs(10);

/// The worker beside this program.
pub fn worker_program() -> Option<PathBuf> {
    let program = owl_config::program::beside(owl_extract::PROGRAM);
    program.is_file().then_some(program)
}

/// Runs the queue until the task is dropped; a worker running then is
/// killed with it.
pub async fn run(daemon: Arc<Daemon>, program: PathBuf, mut wake: watch::Receiver<()>) {
    let mut worker = Worker::new(&program, Limits::default());
    loop {
        let mut read_one = false;
        let mut refused = false;
        for writer in daemon.writers() {
            match writer.next_attachment().await {
                Ok(Ok(Some(to_read))) => {
                    read_one = true;
                    if !read(&writer, &mut worker, &daemon.worker, to_read).await {
                        refused = true;
                    }
                }
                Ok(Ok(None)) | Err(_) => {}
                // Logged by the writer.
                Ok(Err(_)) => refused = true,
            }
        }
        if refused {
            worker.end().await;
            let _ = tokio::time::timeout(RETRY, wake.changed()).await;
        } else if !read_one {
            // A copy brings attachments a few at a time: the worker waits
            // for the next a while, then ends.
            match tokio::time::timeout(IDLE, wake.changed()).await {
                Ok(Ok(())) => {}
                Ok(Err(_)) => return,
                Err(_) => {
                    worker.end().await;
                    if wake.changed().await.is_err() {
                        return;
                    }
                }
            }
        }
    }
}

/// One attachment read and its status kept; false when the store refused
/// it.
async fn read(
    writer: &Writer,
    worker: &mut Worker,
    one: &tokio::sync::Mutex<()>,
    to_read: ToRead,
) -> bool {
    let ToRead { attachment, raw } = to_read;
    let part = attachment.part.clone();
    let bytes = tokio::task::spawn_blocking(move || owl_mime::attachment_bytes(&raw, &part))
        .await
        .ok()
        .flatten();
    let outcome = match bytes {
        Some(bytes) => {
            let hint = Hint::new(&attachment.mime_type, attachment.name.as_deref());
            let _one = one.lock().await;
            match worker.extract(&bytes, &hint).await {
                Ok(outcome) => outcome,
                Err(e) => {
                    // Not the file's doing: it stays pending.
                    tracing::error!(error = %e, "starting the attachments' worker");
                    return false;
                }
            }
        }
        None => Outcome::NoText,
    };
    let mut events = Vec::new();
    let (status, text) = match outcome {
        Outcome::Text(text) => (TextStatus::Text, Some(text)),
        Outcome::Calendar(calendar) => {
            events = calendar.events;
            (TextStatus::Text, Some(calendar.text))
        }
        Outcome::NoText => (TextStatus::NoText, None),
        Outcome::TooLarge => (TextStatus::TooLarge, None),
        Outcome::Bomb => (TextStatus::Bomb, None),
        Outcome::WorkerDied => (TextStatus::WorkerDied, None),
        Outcome::TimedOut => (TextStatus::TimedOut, None),
    };
    tracing::info!(
        attachment = attachment.id.0,
        status = ?status,
        "attachment read"
    );
    // Checked before it is indexed, off the writer: the verdict comes in
    // the same transaction as the text (search-mcp.md, section 7).
    let (text, apart) = match text {
        Some(text) => {
            let checked = tokio::task::spawn_blocking(move || {
                let apart = owl_sync::apart::attachment_text(&text);
                (Some(text), apart)
            })
            .await;
            match checked {
                Ok(checked) => checked,
                // Not the file's doing: it stays pending.
                Err(e) => {
                    tracing::error!(error = %e, "checking an attachment's text");
                    return false;
                }
            }
        }
        None => (None, Apart::default()),
    };
    matches!(
        writer
            .attachment_text(attachment.id, status, text, apart, events)
            .await,
        Ok(Ok(()))
    )
}
