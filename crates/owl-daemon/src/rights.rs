//! What agents may read of an account (search-mcp.md, section 6), set by
//! the user alone and written to the configuration by the background
//! process alone.

use std::sync::Arc;

use owl_link::{AgentsRightsAnswer, Peer, Problem};
use owl_types::{AgentsDo, AgentsRead};
use serde_json::Value;

use crate::daemon::{Daemon, answer, only_the_user};

/// `set_agents_rights`: what agents may read of an account, written by the
/// background process alone.
pub(crate) async fn set_agents_rights(
    daemon: &Arc<Daemon>,
    peer: &Peer,
    account: &str,
    read: AgentsRead,
) -> Result<Value, Problem> {
    only_the_user(
        peer,
        "Agents cannot change what agents may read: the user does, in hocus-owl's settings.",
    )?;
    let (settings, _, _) = daemon.readable(account)?;
    let mut closed = false;
    let settings = daemon
        .configure_account(&settings.id, |entry| {
            closed = read == AgentsRead::Nothing && entry.agents_read != AgentsRead::Nothing;
            entry.agents_read = read;
            Ok(())
        })
        .await?;
    tracing::info!(account = %settings.id, read = ?read, "agents' read right set");
    if closed {
        crate::settings::cancel_agents_in(daemon, &settings.id).await;
    }
    let name = &settings.name;
    let words = match read {
        AgentsRead::All => format!("Agents may now read everything in {name}."),
        AgentsRead::AllButSetApart => format!(
            "Agents may now read {name}, but what is set apart: of that, only senders and dates."
        ),
        AgentsRead::Nothing => format!("Agents may now read nothing of {name}."),
    };
    answer(AgentsRightsAnswer {
        account: settings.id.clone(),
        agents_read: read,
        agents_do: settings.agents_do,
        words,
    })
}

/// What agents may do in effect under the account's "do" right: drafts
/// come with writing (Sprint 7), so `drafts` lets them read only until
/// then (triage.md, section 10).
pub(crate) fn in_effect(agents_do: AgentsDo) -> AgentsDo {
    match agents_do {
        AgentsDo::Drafts => AgentsDo::Read,
        right => right,
    }
}
