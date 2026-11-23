//! What the user hands over when hocus-owl stops on a bug
//! (window-reading.md, section 10): the report, states, versions and
//! counters, never mail, a name or an address; and a message whose file
//! the window found damaged, checked here and marked; a reader the
//! system keeps out of namespaces of its own, kept for `status`.

use std::fmt::Write as _;
use std::sync::Arc;

use owl_link::{DamagedAnswer, DoneAnswer, Peer, Problem, ReportAnswer};
use owl_store::ReadError;
use owl_sync::Storage;
use owl_types::{AccountId, LocalId};
use serde_json::Value;

use crate::code;
use crate::daemon::{Daemon, answer, only_the_user, stopping};

/// `report`.
pub(crate) async fn report(daemon: &Arc<Daemon>, peer: &Peer) -> Result<Value, Problem> {
    only_the_user(peer, "Agents do not read hocus-owl's report.")?;
    let (agents_on, status) = daemon.report_status().await;
    let mut text = String::new();
    // Writing to a String cannot fail.
    let _ = writeln!(
        text,
        "hocus-owl {}, protocol {}, on {}/{}",
        owl_link::VERSION,
        owl_link::PROTOCOL,
        std::env::consts::OS,
        std::env::consts::ARCH
    );
    let _ = writeln!(
        text,
        "agents: {}; accounts: {}; sign-ins held: {}",
        if agents_on { "on" } else { "off" },
        status.accounts.len(),
        daemon.attempts.count()
    );
    for account in &status.accounts {
        let _ = write!(
            text,
            "\n[{}] {}, {} messages, {} bytes on disk",
            account.id, account.state, account.messages, account.size
        );
        if let Some(sync) = &account.sync {
            let state = serde_json::to_value(sync.state).unwrap_or_default();
            let phase = serde_json::to_value(sync.copy.phase).unwrap_or_default();
            let _ = write!(
                text,
                "\n  sync: {}{}, since {}; phase {}; headers {}/{}, recent {}/{}, rest {}/{}, \
                 bytes {}/{}; budget {}/{}",
                state.as_str().unwrap_or("?"),
                sync.reason
                    .map(|r| format!(" ({})", r.as_str()))
                    .unwrap_or_default(),
                sync.since.as_deref().unwrap_or("?"),
                phase.as_str().unwrap_or("?"),
                sync.copy.headers[0],
                sync.copy.headers[1],
                sync.copy.recent[0],
                sync.copy.recent[1],
                sync.copy.rest[0],
                sync.copy.rest[1],
                sync.copy.bytes[0],
                sync.copy.bytes[1],
                sync.budget.used,
                sync.budget.of,
            );
            if !sync.warnings.is_empty() {
                let _ = write!(text, "; warnings {}", sync.warnings.join(", "));
            }
        }
        if let Some(wire) = &account.wire {
            let verbs = |counts: &std::collections::BTreeMap<String, u64>| {
                counts
                    .iter()
                    .map(|(verb, n)| format!("{verb} {n}"))
                    .collect::<Vec<_>>()
                    .join(", ")
            };
            let _ = write!(
                text,
                "\n  wire: sent [{}]; refused [{}]; received {} bytes",
                verbs(&wire.sent),
                verbs(&wire.refused),
                wire.received
            );
        }
        text.push('\n');
    }
    if let Some(errno) = status.reader_refused {
        let _ = writeln!(
            text,
            "\nreader: without namespaces of its own (errno {errno})"
        );
    }
    tracing::info!("report asked");
    answer(ReportAnswer { report: text })
}

/// `damaged`: the message's file read again and hashed on the writer's
/// thread; a mismatch marks it.
pub(crate) async fn damaged(
    daemon: &Arc<Daemon>,
    peer: &Peer,
    id: &AccountId,
    message: LocalId,
) -> Result<Value, Problem> {
    only_the_user(peer, "Agents cannot mark mail damaged.")?;
    let (writer, allowed) = daemon.writer(id)?;
    let read = writer
        .run(move |store| store.read_raw(message).map(|_| ()))
        .await
        .map_err(|_| stopping(&allowed.name))?;
    let damaged = match read {
        Ok(()) | Err(ReadError::HeadersOnly(_)) => false,
        Err(ReadError::Damaged(_)) => true,
        Err(ReadError::NoSuchMessage(_)) => {
            return Err(Problem::new(
                code::NOT_FOUND,
                format!("There is no message {} in {}.", message.0, allowed.name),
            ));
        }
        Err(ReadError::Store(e)) => {
            return Err(Problem::new(
                code::STORE_ERROR,
                format!("{}'s store could not be read: {e}.", allowed.name),
            ));
        }
    };
    tracing::info!(account = %id, message = message.0, damaged, "a damaged file reported");
    answer(DamagedAnswer { damaged })
}

/// `reader_refused`: a window's reader runs without user and network
/// namespaces of its own, the system having refused them; `status` says
/// so until this process stops (the window logs it once, which nobody
/// reads).
pub(crate) fn reader_refused(daemon: &Daemon, peer: &Peer, errno: i32) -> Result<Value, Problem> {
    only_the_user(peer, "Only the user's window runs the reader.")?;
    let before = daemon
        .reader_refused
        .lock()
        .unwrap_or_else(std::sync::PoisonError::into_inner)
        .replace(errno);
    if before.is_none() {
        tracing::warn!(
            errno,
            "the window's reader runs without namespaces of its own"
        );
    }
    answer(DoneAnswer {
        words: "The reader's confinement is noted for hocus-owl status.".to_owned(),
    })
}
