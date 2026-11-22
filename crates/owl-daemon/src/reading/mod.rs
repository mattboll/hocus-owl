//! The reading requests (search-mcp.md, sections 3, 5 and 6): the user's
//! programs see everything; an `mcp` connection's agent sees what the
//! account's settings let it, decided here and nowhere else. Every agent's
//! request is refused at once while agents are off, counted against its
//! pace (300 a minute, per agent name, on the monotonic clock), and held to
//! its call's limits; the answers keep under the link's 1 MiB line by caps
//! and pages. Reads run on read-only connections on blocking threads; logs
//! hold the request, the account, counts and durations, never a word of
//! mail, a query or an address.

use std::collections::{HashMap, VecDeque};
use std::path::PathBuf;
use std::sync::{Arc, Mutex};
use std::time::{Duration, Instant};

use chrono::{DateTime, SecondsFormat};
use owl_link::{
    AccountRights, AccountsAnswer, AgentsRightsAnswer, LeftOut, Peer, Person, Problem, Request,
    TextCut,
};
use owl_store::{Audience, MAX_PAGE, PAGE, Reader, StoreError};
use owl_sync::Storage;
use owl_types::{AccountId, AgentName, AgentsRead, LocalId, Origin};
use serde_json::Value;

use crate::daemon::{Daemon, answer, code as daemon_code};

mod attachments;
mod changes;
mod conversation;
mod search;

/// The reading requests' own codes.
mod code {
    pub const AGENTS_OFF: &str = "agents_off";
    pub const CLOSED: &str = "closed";
    pub const SET_APART: &str = "set_apart";
    pub const TOO_MANY: &str = "too_many";
    pub const TOO_FAST: &str = "too_fast";
    pub const QUERY: &str = "query";
    pub const OLD_CURSOR: &str = "old_cursor";
    pub const NOT_FOUND: &str = "not_found";
    pub const NO_TEXT: &str = "no_text";
    pub const NOT_ALLOWED: &str = "not_allowed";
}
/// An agent's reading calls a minute (search-mcp.md, section 6).
pub const CALLS_A_MINUTE: usize = 300;
const MINUTE: Duration = Duration::from_secs(60);

/// What the reading requests keep between calls.
#[derive(Debug, Default)]
pub struct Reading {
    pace: Mutex<HashMap<AgentName, VecDeque<Instant>>>,
    texts: Mutex<attachments::Texts>,
}

impl Reading {
    /// Counts a call of `agent` at `now`, unless it already made
    /// [`CALLS_A_MINUTE`] within the minute: then how long to wait.
    fn take(&self, agent: &AgentName, now: Instant) -> Result<(), Duration> {
        let mut pace = self.pace.lock().unwrap_or_else(|e| e.into_inner());
        let calls = pace.entry(agent.clone()).or_default();
        while calls
            .front()
            .is_some_and(|at| now.saturating_duration_since(*at) >= MINUTE)
        {
            calls.pop_front();
        }
        if calls.len() >= CALLS_A_MINUTE {
            let oldest = calls.front().copied().unwrap_or(now);
            return Err(MINUTE.saturating_sub(now.saturating_duration_since(oldest)));
        }
        calls.push_back(now);
        Ok(())
    }
}

/// Who a connection reads for: its agent, or the user.
fn agent_of(peer: &Peer) -> Option<&AgentName> {
    let hello = peer.hello();
    (hello.client == Origin::Mcp)
        .then_some(hello.agent.as_ref())
        .flatten()
}

/// What the account's settings let `agent` see, its set-apart toggles
/// and senders included: read at each request, so a change acts on the
/// next one.
fn audience(agent: Option<&AgentName>, settings: &owl_config::Account) -> Audience {
    let origin = if agent.is_some() {
        Origin::Mcp
    } else {
        Origin::Cli
    };
    owl_sync::apart::audience(origin, settings)
}

/// Texts that tripped a rule as they left for an agent (search-mcp.md,
/// section 7): their messages are set apart there and then, in the store,
/// so the answer, and every one after it, is a stub.
async fn set_apart_on_the_way(daemon: &Daemon, target: &Target, hits: Vec<(LocalId, u8)>) {
    let Ok((writer, _)) = daemon.writer(target.id()) else {
        return;
    };
    let account = target.id().clone();
    let kept = writer
        .run(move |store| -> Result<(), StoreError> {
            for (id, reasons) in hits {
                store.add_apart(id, reasons)?;
            }
            Ok(())
        })
        .await;
    match kept {
        Ok(Ok(())) => tracing::info!(account = %account, "set apart on its way to an agent"),
        Ok(Err(e)) => tracing::error!(account = %account, error = %e, "setting mail apart"),
        Err(_) => {}
    }
}

fn agents_off() -> Problem {
    Problem::new(
        code::AGENTS_OFF,
        "The user turned agents off in hocus-owl (\"Les agents (MCP)\"). Nothing can be read \
         until they turn it back on.",
    )
}

fn closed(name: &str) -> Problem {
    Problem::new(
        code::CLOSED,
        format!(
            "The account \"{name}\" is closed to agents: in its settings, the user chose that \
             agents read nothing of it."
        ),
    )
}

/// The refusal of what an agent may not read because it is set apart.
fn set_apart(name: &str) -> Problem {
    Problem::new(code::SET_APART, set_apart_words(name))
}

fn set_apart_words(name: &str) -> String {
    format!(
        "This conversation is set apart for agents in {name}: only its senders and dates can be \
         seen. The user decides this in the account's settings."
    )
}

fn too_many(what: &str) -> Problem {
    Problem::new(
        code::TOO_MANY,
        format!("At most 200 {what} a call: ask fewer, or page with next_cursor."),
    )
}

fn old_cursor() -> Problem {
    Problem::new(
        code::OLD_CURSOR,
        "This cursor is older than what hocus-owl keeps: search again, then call changes without \
         a cursor.",
    )
}

fn store_problem(name: &str, e: impl std::fmt::Display) -> Problem {
    tracing::error!(error = %e, "reading a store");
    Problem::new(
        daemon_code::STORE_ERROR,
        format!("{name} could not be read: {e}."),
    )
}

/// An account a request reads, under the audience of who asks.
struct Target {
    settings: owl_config::Account,
    dir: PathBuf,
    audience: Audience,
}

impl Target {
    fn id(&self) -> &AccountId {
        &self.settings.id
    }

    fn name(&self) -> &str {
        &self.settings.name
    }

    fn open(&self) -> Result<Reader, Problem> {
        Reader::open(&self.dir, self.id()).map_err(|e| store_problem(self.name(), e))
    }
}

/// The account a request names, refused when closed to the agent asking.
fn target(daemon: &Daemon, agent: Option<&AgentName>, account: &str) -> Result<Target, Problem> {
    let (settings, dir, _) = daemon.readable(account)?;
    let audience = audience(agent, &settings);
    if matches!(
        audience,
        Audience::Agent {
            read: AgentsRead::Nothing,
            ..
        }
    ) {
        return Err(closed(&settings.name));
    }
    Ok(Target {
        settings,
        dir,
        audience,
    })
}

/// Every account a request for all of them reads, and those it leaves out
/// with why.
fn targets(daemon: &Daemon, agent: Option<&AgentName>) -> (Vec<Target>, Vec<LeftOut>) {
    let (accounts, _) = daemon.every_account();
    let mut readable = Vec::new();
    let mut left_out = Vec::new();
    for (settings, dir) in accounts {
        let audience = audience(agent, &settings);
        let why = match (&dir, &audience) {
            (
                _,
                Audience::Agent {
                    read: AgentsRead::Nothing,
                    ..
                },
            ) => Some(closed(&settings.name).words),
            (Err(words), _) => Some(format!("{} cannot be read: {words}", settings.name)),
            (Ok(_), _) => None,
        };
        match (why, dir) {
            (Some(why), _) => left_out.push(LeftOut {
                account: settings.id.clone(),
                name: settings.name.clone(),
                why,
            }),
            (None, Ok(dir)) => readable.push(Target {
                settings,
                dir,
                audience,
            }),
            (None, Err(_)) => {}
        }
    }
    (readable, left_out)
}

/// Runs `work` on a blocking thread; the event loop never waits on SQLite
/// or a file.
async fn blocking<T: Send + 'static>(
    work: impl FnOnce() -> Result<T, Problem> + Send + 'static,
) -> Result<T, Problem> {
    tokio::task::spawn_blocking(work).await.unwrap_or_else(|e| {
        tracing::error!(error = %e, "a read's thread ended badly");
        Err(Problem::new(
            daemon_code::STORE_ERROR,
            "The read could not finish: the background process's thread ended badly.",
        ))
    })
}

fn request_name(request: &Request) -> &'static str {
    match request {
        Request::Accounts => "accounts",
        Request::Search { .. } => "search",
        Request::Conversation { .. } => "conversation",
        Request::Attachments { .. } => "attachments",
        Request::AttachmentText { .. } => "attachment_text",
        Request::Changes { .. } => "changes",
        _ => "other",
    }
}

/// A reading request, for the connection's audience.
pub(crate) async fn read(
    daemon: &Arc<Daemon>,
    peer: &Peer,
    request: Request,
) -> Result<Value, Problem> {
    let started = Instant::now();
    let agent = agent_of(peer).cloned();
    let name = request_name(&request);
    if let Some(agent) = &agent {
        let (_, on) = daemon.every_account();
        if !on {
            tracing::info!(request = name, %agent, "read refused: agents are off");
            return Err(agents_off());
        }
        if let Err(wait) = daemon.reading.take(agent, Instant::now()) {
            tracing::info!(request = name, %agent, "read refused: too many calls");
            return Err(Problem::new(
                code::TOO_FAST,
                format!(
                    "Too many calls, at most {CALLS_A_MINUTE} a minute: wait {} seconds.",
                    wait.as_millis().div_ceil(1000).max(1)
                ),
            ));
        }
    }
    let agent = agent.as_ref();
    let (answered, account, count) = match request {
        Request::Accounts => {
            let (answered, n) = shaped(Ok(accounts(daemon, agent).await), |a| a.accounts.len());
            (answered, None, n)
        }
        Request::Search {
            account,
            query,
            limit,
            cursor,
        } => {
            let found = search::search(daemon, agent, &account, &query, limit, cursor).await;
            let (answered, n) = shaped(found, |f| f.conversations.len());
            (answered, Some(account), n)
        }
        Request::Conversation {
            account,
            conversation,
            cursor,
        } => {
            let read =
                conversation::read_conversation(daemon, agent, &account, &conversation, cursor)
                    .await;
            let (answered, n) = shaped(read, |r| r.messages.len());
            (answered, Some(account), n)
        }
        Request::Attachments {
            account,
            query,
            conversation,
            limit,
            cursor,
        } => {
            let scope = attachments::Scope::of(query, conversation);
            let list =
                attachments::attachments(daemon, agent, &account, scope, limit, cursor).await;
            let (answered, n) = shaped(list, |l| l.attachments.len());
            (answered, Some(account), n)
        }
        Request::AttachmentText {
            account,
            attachment,
            offset,
        } => {
            let text =
                attachments::attachment_text(daemon, agent, &account, attachment, offset).await;
            let (answered, n) = shaped(text, |t| t.text.chars().count());
            (answered, Some(account), n)
        }
        Request::Changes { account, cursor } => {
            let feed = changes::changes(daemon, agent, account.as_deref(), cursor).await;
            let (answered, n) = shaped(feed, |c| c.changes.len());
            (answered, account, n)
        }
        _ => (
            Err(Problem::new(
                owl_link::code::UNKNOWN_REQUEST,
                "Not a reading request.",
            )),
            None,
            0,
        ),
    };
    let ms = started.elapsed().as_millis() as u64;
    // The account's id only when it is one: never what a request typed.
    let account = account.filter(|a| daemon.readable(a).is_ok() || a == "all");
    match &answered {
        Ok(_) => tracing::info!(
            request = name,
            account = account.as_deref().unwrap_or("-"),
            agent = agent.map_or("-", AgentName::as_str),
            count,
            ms,
            "read"
        ),
        Err(p) => tracing::info!(
            request = name,
            account = account.as_deref().unwrap_or("-"),
            agent = agent.map_or("-", AgentName::as_str),
            code = p.code,
            ms,
            "read refused"
        ),
    }
    answered
}

/// A request's answer as the link carries it, and how many things it
/// holds, for the log.
fn shaped<T: serde::Serialize>(
    found: Result<T, Problem>,
    count: impl FnOnce(&T) -> usize,
) -> (Result<Value, Problem>, usize) {
    match found {
        Ok(found) => {
            let n = count(&found);
            (answer(found), n)
        }
        Err(p) => (Err(p), 0),
    }
}

pub(crate) fn utc(seconds: i64) -> String {
    DateTime::from_timestamp(seconds, 0)
        .unwrap_or_default()
        .to_rfc3339_opts(SecondsFormat::Secs, true)
}

pub(crate) fn person(p: owl_store::Person) -> Person {
    Person {
        name: p.name,
        address: p.address,
    }
}

async fn accounts(daemon: &Arc<Daemon>, agent: Option<&AgentName>) -> AccountsAnswer {
    let (list, on) = daemon.every_account();
    let mut out = Vec::new();
    for (settings, dir) in list {
        let closed = agent.is_some() && settings.agents_read == AgentsRead::Nothing;
        let (messages, copy) = match dir {
            Ok(dir) if !closed => {
                let id = settings.id.clone();
                let messages = blocking(move || {
                    Reader::open(&dir, &id)
                        .and_then(|r| r.count().map_err(Into::into))
                        .map_err(|e| store_problem("the account", e))
                })
                .await
                .ok();
                let copy = daemon.last_sync(&settings.id).map(|s| s.copy);
                (messages, copy)
            }
            _ => (None, None),
        };
        out.push(AccountRights {
            id: settings.id.clone(),
            name: settings.name.clone(),
            agents_read: settings.agents_read,
            agents_do: settings.agents_do,
            closed,
            messages,
            copy,
        });
    }
    AccountsAnswer {
        agents_on: on,
        accounts: out,
    }
}

/// The query, read against today in the local time zone.
fn parse_query(text: &str) -> Result<owl_query::Query, Problem> {
    let now = chrono::Local::now();
    let clock = owl_query::Clock::at(now.timestamp(), now.offset().local_minus_utc());
    owl_query::parse(text, clock).map_err(|e| Problem::new(code::QUERY, e.to_string()))
}

fn page_limit(limit: Option<u32>, what: &str) -> Result<u32, Problem> {
    match limit {
        None => Ok(PAGE),
        Some(n) if n > MAX_PAGE => Err(too_many(what)),
        Some(n) => Ok(n.max(1)),
    }
}

fn no_conversation(name: &str, conversation: &str) -> Problem {
    Problem::new(
        code::NOT_FOUND,
        format!("There is no conversation \"{conversation}\" in {name}."),
    )
}

const DAMAGED: &str = "This mail's file is damaged on this computer: its text cannot be shown.";

/// Characters `offset` to `offset + chars` of `text`, and the cut when
/// that is not all of it.
fn chars_slice(text: &str, offset: usize, chars: usize) -> (&str, Option<TextCut>) {
    let byte_at = |n: usize| text.char_indices().nth(n).map_or(text.len(), |(at, _)| at);
    let start = byte_at(offset);
    let rest = &text[start..];
    let end = rest
        .char_indices()
        .nth(chars)
        .map_or(rest.len(), |(at, _)| at);
    let slice = &rest[..end];
    if offset == 0 && end == rest.len() {
        return (slice, None);
    }
    let total = text.chars().count() as u64;
    let to = offset as u64 + slice.chars().count() as u64;
    (
        slice,
        Some(TextCut {
            from: offset as u64,
            to,
            of: total,
        }),
    )
}

/// `set_agents_rights`: what agents may read of an account, written by the
/// background process alone.
pub(crate) async fn set_agents_rights(
    daemon: &Arc<Daemon>,
    peer: &Peer,
    account: &str,
    read: AgentsRead,
) -> Result<Value, Problem> {
    if peer.hello().client == Origin::Mcp {
        return Err(Problem::new(
            code::NOT_ALLOWED,
            "Agents cannot change what agents may read: the user does, in hocus-owl's settings.",
        ));
    }
    let (settings, _, _) = daemon.readable(account)?;
    // One change of the configuration at a time.
    let _adding = daemon.adding.lock().await;
    let mut config = crate::daemon::read(&daemon.config).clone();
    let Some(entry) = config.accounts.iter_mut().find(|a| a.id == settings.id) else {
        return Err(Problem::new(
            daemon_code::NO_SUCH_ACCOUNT,
            format!("There is no account \"{account}\"."),
        ));
    };
    entry.agents_read = read;
    let agents_do = entry.agents_do;
    let d = Arc::clone(daemon);
    let to_save = config.clone();
    let saved = tokio::task::spawn_blocking(move || {
        d.file
            .lock()
            .unwrap_or_else(|e| e.into_inner())
            .save(to_save)
    })
    .await;
    match saved {
        Ok(Ok(())) => {}
        Ok(Err(e)) => {
            tracing::error!(error = %e, "writing the configuration");
            return Err(Problem::new(
                daemon_code::STORE_ERROR,
                format!("The setting could not be written: {e}."),
            ));
        }
        Err(e) => {
            return Err(Problem::new(
                daemon_code::STORE_ERROR,
                format!("The setting could not be written: {e}."),
            ));
        }
    }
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

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_slice_says_where_it_is_cut() {
        assert_eq!(chars_slice("abcdef", 0, 10), ("abcdef", None));
        let (slice, cut) = chars_slice("éàçdef", 0, 2);
        assert_eq!(slice, "éà");
        assert_eq!(
            cut,
            Some(TextCut {
                from: 0,
                to: 2,
                of: 6
            })
        );
        let (slice, cut) = chars_slice("éàçdef", 4, 10);
        assert_eq!(slice, "ef");
        assert_eq!(
            cut,
            Some(TextCut {
                from: 4,
                to: 6,
                of: 6
            })
        );
    }

    #[test]
    fn the_pace_refuses_the_301st_call_in_a_minute() {
        let reading = Reading::default();
        let agent = AgentName::new("secretary").unwrap();
        let t0 = Instant::now();
        for i in 0..CALLS_A_MINUTE {
            assert!(
                reading
                    .take(&agent, t0 + Duration::from_millis(i as u64))
                    .is_ok()
            );
        }
        let wait = reading
            .take(&agent, t0 + Duration::from_secs(40))
            .unwrap_err();
        assert_eq!(wait, Duration::from_secs(20));
        assert!(reading.take(&agent, t0 + Duration::from_secs(61)).is_ok());
        let other = AgentName::new("other").unwrap();
        assert!(reading.take(&other, t0 + Duration::from_secs(40)).is_ok());
    }
}
