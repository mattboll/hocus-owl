//! "Se désabonner" (gmail-misses.md section 1): the window's request, the
//! record written before anything leaves, its hold (the outbox's 10 s,
//! "Annuler"), then the one-click POST from the record (RFC 8058), or the
//! outbox's mail. Never an agent's or the CLI's; never repeated by itself.
//! Logs name the record and the status, never the URI (its token names
//! the user).

use std::sync::Arc;

use owl_facts::Unsubscribe;
use owl_link::{DoneAnswer, OutboxAction, Peer, Problem, Speaker, UnsubscribeAnswer};
use owl_net::http::{HttpError, Reach};
use owl_store::{NotOffered, UnsubscribeState};
use owl_sync::Storage;
use owl_types::{AccountId, LocalId, OutboxId};
use serde_json::Value;

use crate::code;
use crate::daemon::{Daemon, answer, stopping};

/// The window's alone: agents and the CLI never unsubscribe (1.4).
fn the_window(peer: &Peer) -> Result<(), Problem> {
    match peer.hello().speaker {
        Speaker::Window => Ok(()),
        Speaker::Cli | Speaker::Mcp { .. } => Err(Problem::new(
            code::NOT_ALLOWED,
            "Only the user unsubscribes, with Se désabonner in Hocus Owl's window.",
        )),
    }
}

/// `unsubscribe`: the record held; one-click is sent after the hold.
pub(crate) async fn unsubscribe(
    daemon: &Arc<Daemon>,
    peer: &Peer,
    id: &AccountId,
    message: LocalId,
) -> Result<Value, Problem> {
    the_window(peer)?;
    let (writer, allowed) = daemon.writer(id)?;
    let name = allowed.name.clone();
    let held = writer
        .run(move |store| store.unsubscribe_hold(message))
        .await
        .map_err(|_| stopping(&name))?
        .map_err(|e| {
            tracing::error!(error = %e, "holding an unsubscribing");
            Problem::new(code::STORE_ERROR, "The unsubscribing could not be written.")
        })?
        .map_err(not_offered)?;
    let hold = crate::syncing::schedule().hold;
    let hold_ms = crate::drafts::hold_ms();
    tracing::info!(record = held.record, "unsubscribing held");
    let (way, to, entry) = match &held.way {
        Unsubscribe::Mail { to, subject, body } => {
            let made = crate::drafts::unsubscribe_by_mail(
                daemon,
                id,
                message,
                held.record,
                to.clone(),
                subject.clone(),
                body.clone(),
            )
            .await;
            match made {
                Ok(entry) => ("mail", Some(to.clone()), Some(entry.0)),
                Err(problem) => {
                    let record = held.record;
                    let _ = writer
                        .run(move |store| store.unsubscribe_cancel(record))
                        .await;
                    return Err(problem);
                }
            }
        }
        _ => ("one_click", None, None),
    };
    let record = held.record;
    let reach = reach();
    tokio::spawn(async move {
        // Monotonic: the hold is a delay, not a time of day.
        tokio::time::sleep(hold).await;
        leave(&writer, record, entry.is_some(), &reach).await;
    });
    answer(UnsubscribeAnswer {
        record,
        way: way.to_owned(),
        title: held.title,
        to,
        entry,
        hold_ms,
    })
}

/// The hold is over: one-click's POST, once; by mail, the outbox sends
/// it (its own hold, as long), and the record is done once it is not
/// taken back.
async fn leave(writer: &Arc<crate::writer::Writer>, record: i64, by_mail: bool, reach: &Reach) {
    let sending = writer
        .run(move |store| {
            if by_mail {
                store
                    .unsubscribe_sending_mail(record)
                    .map(|s| s.then(String::new))
            } else {
                store.unsubscribe_sending(record)
            }
        })
        .await;
    let uri = match sending {
        Ok(Ok(Some(uri))) => uri,
        Ok(Ok(None)) => return,
        Ok(Err(e)) => {
            tracing::error!(record, error = %e, "sending an unsubscribing");
            return;
        }
        Err(_) => return,
    };
    let state = if by_mail {
        UnsubscribeState::Done
    } else {
        match owl_net::http::post_one_click(&uri, reach).await {
            Ok(()) => UnsubscribeState::Done,
            Err(HttpError::Status(status)) => UnsubscribeState::Refused(status),
            Err(why) => {
                tracing::info!(record, %why, "an unsubscribing did not reach its sender");
                UnsubscribeState::Failed
            }
        }
    };
    tracing::info!(record, ?state, "unsubscribing settled");
    match writer
        .run(move |store| store.unsubscribe_settled(record, state))
        .await
    {
        Ok(Ok(())) | Err(_) => {}
        Ok(Err(e)) => tracing::error!(record, error = %e, "settling an unsubscribing"),
    }
}

/// `unsubscribe_cancel`: Annuler during the hold; by mail, its outbox
/// entry is cancelled too.
pub(crate) async fn cancel(
    daemon: &Arc<Daemon>,
    peer: &Peer,
    id: &AccountId,
    record: i64,
) -> Result<Value, Problem> {
    the_window(peer)?;
    let (writer, allowed) = daemon.writer(id)?;
    let name = allowed.name.clone();
    let entry = writer
        .run(move |store| store.unsubscribe_cancel_entry(record))
        .await
        .map_err(|_| stopping(&name))?
        .map_err(|e| {
            tracing::error!(error = %e, "cancelling an unsubscribing");
            Problem::new(
                code::STORE_ERROR,
                "The unsubscribing could not be cancelled.",
            )
        })?;
    let Some(entry) = entry else {
        return Err(Problem::new(
            code::BAD_REQUEST,
            "It has left already: it cannot be taken back.",
        ));
    };
    if let Some(entry) = entry {
        crate::drafts::outbox(daemon, peer, id, OutboxId(entry), OutboxAction::Cancel).await?;
    }
    answer(DoneAnswer {
        words: "Annulé".to_owned(),
    })
}

fn not_offered(why: NotOffered) -> Problem {
    let words = match why {
        NotOffered::None => "This mail offers no way to unsubscribe.",
        NotOffered::HeadersOnly => "This mail is not here whole yet: try again once it is.",
        NotOffered::Spam => "Mail in Spam is never unsubscribed from: it confirms the address.",
        NotOffered::Page => "This sender unsubscribes on its own page: the window opens it.",
        NotOffered::Pending => "An unsubscribing from this sender is on its way already.",
    };
    Problem::new(code::BAD_REQUEST, words)
}

/// Where the POST goes: the Internet; in tests, `OWL_TEST_WEB` (an
/// address on this machine) trusted by the certificate in
/// `OWL_TEST_WEB_CERT` (DER).
fn reach() -> Reach {
    let Some(addr) = owl_link::test_switch::var("OWL_TEST_WEB") else {
        return Reach::internet();
    };
    let parsed: Option<std::net::SocketAddr> = addr.parse().ok();
    let der =
        owl_link::test_switch::var_os("OWL_TEST_WEB_CERT").and_then(|f| std::fs::read(f).ok());
    match (parsed, der) {
        (Some(addr), Some(der)) if addr.ip().is_loopback() => Reach::standing_in(addr, &der),
        _ => {
            tracing::error!(
                "OWL_TEST_WEB is refused: not an address on this machine with its certificate"
            );
            Reach::internet()
        }
    }
}
