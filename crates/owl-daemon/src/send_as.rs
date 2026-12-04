//! An account's other addresses (richer-writing.md section 3): the list he
//! sets in the settings, and what each send teaches of Gmail's.
//!
//! Gmail sends only from the account's address or an alias it verified;
//! another `From:` is rewritten to the account's (SYNC-24). So the copy in
//! Envoyés says whether an alias still goes: kept, a typed one is offered;
//! rewritten, it stops being offered.
//!
//! Logs never hold an address: counts and states only.

use std::sync::Arc;

use owl_config::{AddressState, Provider, SendAddress};
use owl_link::{Event, Problem};
use owl_sync::Storage;
use owl_types::{AccountId, OutboxState, same_identity};
use tokio::sync::broadcast;

use crate::code;
use crate::daemon::Daemon;

/// More than anyone keeps.
const MOST_ADDRESSES: usize = 50;

fn bad(words: impl Into<String>) -> Problem {
    Problem::new(code::BAD_REQUEST, words)
}

/// `set_account`'s `addresses`: the whole list, kept before the rest of
/// the change (its caller checked the peer). On Gmail, an address at
/// another provider is refused (choice 5; on Workspace, one at another
/// domain is taken once found in Envoyés), and one not found in Envoyés
/// waits for the mail he sends from it (`checking`) before it is offered;
/// a plain server's are offered as typed (section 3.4).
pub(crate) async fn set_addresses(
    daemon: &Arc<Daemon>,
    id: &AccountId,
    asked: Vec<SendAddress>,
) -> Result<(), Problem> {
    if asked.len() > MOST_ADDRESSES {
        return Err(bad(format!(
            "At most {MOST_ADDRESSES} addresses send from an account."
        )));
    }
    let (own, provider) = {
        let config = crate::daemon::read(&daemon.config);
        let settings = config
            .accounts
            .iter()
            .find(|a| &a.id == id)
            .ok_or_else(|| crate::daemon::no_such_account(id.as_str()))?;
        (settings.address.clone(), settings.provider)
    };
    let found: Vec<String> = if provider == Provider::Gmail {
        found_in_sent(daemon, id, &own).await?
    } else {
        Vec::new()
    };
    let settings = daemon
        .configure_account(id, |entry| {
            let mut list: Vec<SendAddress> = Vec::with_capacity(asked.len());
            for a in asked {
                let address = a.address.trim().to_lowercase();
                if !owl_types::address::valid(&address) {
                    return Err(bad(format!("\"{address}\" is not an address.")));
                }
                if same_identity(&address, &entry.address)
                    || list.iter().any(|l| l.address == address)
                {
                    continue;
                }
                if entry.provider == Provider::Gmail
                    && !owl_types::address::google_send_as(
                        &entry.address,
                        &address,
                        found.contains(&address),
                    )
                {
                    return Err(Problem::new(
                        code::BAD_REQUEST,
                        "Gmail stops sending from other providers' addresses in January \
                         2027: only an address at Google's domains, the account's own, or \
                         on Google Workspace one Gmail already sent a mail from.",
                    ));
                }
                let before = entry
                    .addresses
                    .iter()
                    .find(|b| b.address.eq_ignore_ascii_case(&address))
                    .map(|b| b.state);
                let state = match entry.provider {
                    Provider::Gmail => state_on_gmail(a.state, before, found.contains(&address)),
                    _ => AddressState::Offered,
                };
                list.push(SendAddress {
                    address,
                    name: a.name.trim().to_owned(),
                    signature: a.signature,
                    default: a.default && state == AddressState::Offered,
                    state,
                });
            }
            // One default at most: the first asked.
            let mut seen = false;
            for a in &mut list {
                a.default &= !seen;
                seen |= a.default;
            }
            // De lists them by use (section 3.2): the most sent from first,
            // as Envoyés counts them now; typed ones after, as typed.
            list.sort_by_key(|a| {
                found
                    .iter()
                    .position(|f| *f == a.address)
                    .unwrap_or(usize::MAX)
            });
            entry.addresses = list;
            Ok(())
        })
        .await?;
    tracing::info!(
        account = %settings.id,
        addresses = settings.addresses.len(),
        "the account's addresses set"
    );
    Ok(())
}

/// What Gmail's address may be: offered only when found in Envoyés or
/// already offered; else checked by a mail he sends from it.
fn state_on_gmail(asked: AddressState, before: Option<AddressState>, found: bool) -> AddressState {
    match asked {
        AddressState::Offered if found || before == Some(AddressState::Offered) => {
            AddressState::Offered
        }
        AddressState::Rewritten if before == Some(AddressState::Rewritten) => {
            AddressState::Rewritten
        }
        _ => AddressState::Checking,
    }
}

/// The addresses Gmail sent the account's mail from, at Google's domains.
async fn found_in_sent(
    daemon: &Arc<Daemon>,
    id: &AccountId,
    own: &str,
) -> Result<Vec<String>, Problem> {
    let (writer, allowed) = daemon.writer(id)?;
    let own = own.to_owned();
    let found = writer
        .run(move |store| store.sent_from(&own).map(|list| (own, list)))
        .await
        .map_err(|_| Problem::new(code::STORE_ERROR, format!("{} is stopping.", allowed.name)))?
        .map_err(|e| {
            tracing::error!(error = %e, "reading the addresses Gmail sent from");
            Problem::new(code::STORE_ERROR, "Envoyés could not be read.")
        })?;
    let (own, list) = found;
    Ok(list
        .into_iter()
        .filter(|f| owl_types::address::google_send_as(&own, &f.address, true))
        .map(|f| f.address)
        .collect())
}

/// Follows the account's outbox: each mail sent from an alias, its copy
/// in Envoyés read, offers it (kept) or stops offering it (rewritten).
pub(crate) fn watch(daemon: &Arc<Daemon>, id: AccountId, mut events: broadcast::Receiver<Event>) {
    let daemon = Arc::downgrade(daemon);
    tokio::spawn(async move {
        loop {
            let event = match events.recv().await {
                Ok(Event::Outbox(event)) => event,
                Ok(_) => continue,
                Err(broadcast::error::RecvError::Lagged(missed)) => {
                    tracing::warn!(account = %id, missed, "the addresses' watch missed events");
                    continue;
                }
                Err(broadcast::error::RecvError::Closed) => return,
            };
            if event.state != OutboxState::Sent {
                continue;
            }
            let (Some(from), Some(copy)) = (event.from, event.copy_from) else {
                continue;
            };
            let Some(daemon) = daemon.upgrade() else {
                return;
            };
            learnt(&daemon, &id, &from, &copy).await;
        }
    });
}

/// What one copy in Envoyés says of the address it went from.
async fn learnt(daemon: &Arc<Daemon>, id: &AccountId, from: &str, copy: &str) {
    let kept = same_identity(from, copy);
    let next = if kept {
        AddressState::Offered
    } else {
        AddressState::Rewritten
    };
    let mut moved = false;
    let changed = daemon
        .configure_account(id, |entry| {
            if entry.provider != Provider::Gmail {
                return Ok(());
            }
            if let Some(alias) = entry
                .addresses
                .iter_mut()
                .find(|a| a.address.eq_ignore_ascii_case(from.trim()))
                && alias.state != next
                && !(kept && alias.state == AddressState::Rewritten)
            {
                alias.state = next;
                alias.default &= kept;
                moved = true;
            }
            Ok(())
        })
        .await;
    match changed {
        Ok(_) if moved => tracing::info!(account = %id, kept, "an address's copy in Envoyés read"),
        Ok(_) => {}
        Err(e) => tracing::error!(account = %id, error = ?e, "keeping an address's state"),
    }
}
