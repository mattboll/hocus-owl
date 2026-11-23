//! What agents may read of an account (search-mcp.md, section 6), set by
//! the user alone and written to the configuration by the background
//! process alone.

use std::sync::Arc;

use owl_link::{AgentsRightsAnswer, Peer, Problem};
use owl_types::AgentsRead;
use serde_json::Value;

use crate::code;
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
    let _one_change = daemon.configuring.lock().await;
    let mut config = crate::daemon::read(&daemon.config).clone();
    let Some(entry) = config.accounts.iter_mut().find(|a| a.id == settings.id) else {
        return Err(Problem::new(
            code::NO_SUCH_ACCOUNT,
            format!("There is no account \"{account}\"."),
        ));
    };
    entry.agents_read = read;
    let agents_do = entry.agents_do;
    daemon.save_config(config.clone()).await.map_err(|e| {
        Problem::new(
            code::STORE_ERROR,
            format!("The setting could not be written: {e}."),
        )
    })?;
    daemon.take(config).await;
    tracing::info!(account = %settings.id, read = ?read, "agents' read right set");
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
        agents_do,
        words,
    })
}
