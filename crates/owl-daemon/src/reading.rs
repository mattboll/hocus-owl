//! The reading requests (search-mcp.md, sections 3, 5 and 6): the user's
//! programs see everything; an `mcp` connection's agent sees what the
//! account's settings let it, decided here and nowhere else. Every agent's
//! request is refused at once while agents are off, counted against its
//! pace (300 a minute, per agent name, on the monotonic clock), and held to
//! its call's limits; the answers keep under the link's 1 MiB line by caps
//! and pages. Reads run on read-only connections on blocking threads; logs
//! hold the request, the account, counts and durations, never a word of
//! mail, a query or an address.

use std::collections::{BTreeMap, HashMap, VecDeque};
use std::path::PathBuf;
use std::sync::{Arc, Mutex};
use std::time::{Duration, Instant};

use chrono::{DateTime, SecondsFormat};
use owl_config::Provider;
use owl_link::{
    AccountRights, AccountsAnswer, AgentsRightsAnswer, AttachmentBrief, AttachmentFound,
    AttachmentTextAnswer, AttachmentsAnswer, Authentication, ChangeAnswer, ChangesAnswer,
    ConversationAnswer, Count, Found, FoundConversation, HIDDEN_WARNING, Hidden, LeftOut,
    LinkAnswer, MessageAnswer, MessageStub, NOTE, Peer, Person, Problem, Provenance, Request,
    SearchAnswer, Stub, TextCut, WholeMessage,
};
use owl_store::{
    AttachmentCursor, AttachmentId, AttachmentRead, AttachmentScope, Audience, Conversation,
    ConversationId, Cursor, MAX_PAGE, MessageRead, MessageState, PAGE, ReadError, Reader,
    StoreError, TextStatus,
};
use owl_sync::Storage;
use owl_types::{AccountId, AgentName, AgentsRead, LocalId, Origin};
use serde_json::Value;

use crate::daemon::{Daemon, answer, code as daemon_code};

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
/// A message's characters an answer holds at most; the rest by cursor.
const MESSAGE_CHARS: usize = 100_000;
/// A conversation's page: at most this many messages, or bytes.
const PAGE_MESSAGES: usize = 25;
const PAGE_BYTES: usize = 512 << 10;
/// An attachment's characters a call gives at most.
const TEXT_CHARS: usize = 100_000;
/// The attachments' texts kept in memory, the last read first to go.
const TEXTS_KEPT: usize = 64 << 20;
/// A message's links an answer lists at most.
const LINKS: usize = 200;
/// Changes read a call, per account.
const CHANGES: u32 = 500;

/// What the reading requests keep between calls.
#[derive(Debug, Default)]
pub struct Reading {
    pace: Mutex<HashMap<AgentName, VecDeque<Instant>>>,
    texts: Mutex<Texts>,
}

/// The last attachments' texts, at most [`TEXTS_KEPT`] bytes.
#[derive(Debug, Default)]
struct Texts {
    order: VecDeque<(AccountId, i64)>,
    texts: HashMap<(AccountId, i64), Arc<str>>,
    bytes: usize,
}

impl Texts {
    fn get(&self, key: &(AccountId, i64)) -> Option<Arc<str>> {
        self.texts.get(key).cloned()
    }

    fn keep(&mut self, key: (AccountId, i64), text: Arc<str>) {
        if text.len() > TEXTS_KEPT || self.texts.contains_key(&key) {
            return;
        }
        self.bytes += text.len();
        self.order.push_back(key.clone());
        self.texts.insert(key, text);
        while self.bytes > TEXTS_KEPT {
            let Some(old) = self.order.pop_front() else {
                break;
            };
            if let Some(gone) = self.texts.remove(&old) {
                self.bytes -= gone.len();
            }
        }
    }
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
            let answer = accounts(daemon, agent).await;
            let n = answer.accounts.len();
            (self::answer_of(answer), None, n)
        }
        Request::Search {
            account,
            query,
            limit,
            cursor,
        } => match search(daemon, agent, &account, &query, limit, cursor).await {
            Ok(found) => {
                let n = found.conversations.len();
                (self::answer_of(found), Some(account), n)
            }
            Err(p) => (Err(p), Some(account), 0),
        },
        Request::Conversation {
            account,
            conversation,
            cursor,
        } => match read_conversation(daemon, agent, &account, &conversation, cursor).await {
            Ok(read) => {
                let n = read.messages.len();
                (self::answer_of(read), Some(account), n)
            }
            Err(p) => (Err(p), Some(account), 0),
        },
        Request::Attachments {
            account,
            query,
            conversation,
            limit,
            cursor,
        } => match attachments(daemon, agent, &account, query, conversation, limit, cursor).await {
            Ok(list) => {
                let n = list.attachments.len();
                (self::answer_of(list), Some(account), n)
            }
            Err(p) => (Err(p), Some(account), 0),
        },
        Request::AttachmentText {
            account,
            attachment,
            offset,
        } => match attachment_text(daemon, agent, &account, attachment, offset).await {
            Ok(text) => {
                let n = text.text.chars().count();
                (self::answer_of(text), Some(account), n)
            }
            Err(p) => (Err(p), Some(account), 0),
        },
        Request::Changes { account, cursor } => {
            match changes(daemon, agent, account.as_deref(), cursor).await {
                Ok(changes) => {
                    let n = changes.changes.len();
                    (self::answer_of(changes), account, n)
                }
                Err(p) => (Err(p), account, 0),
            }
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

fn answer_of(value: impl serde::Serialize) -> Result<Value, Problem> {
    answer(value)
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

/// Where each account of an `all` search is: its cursor, or done.
fn encode_all(cursors: &BTreeMap<AccountId, Option<Cursor>>) -> String {
    cursors
        .iter()
        .map(|(id, c)| match c {
            Some(c) => format!("{id}:{}", c.encode()),
            None => format!("{id}:-"),
        })
        .collect::<Vec<_>>()
        .join(",")
}

fn decode_all(text: &str) -> Option<BTreeMap<AccountId, Option<Cursor>>> {
    text.split(',')
        .map(|part| {
            let (id, cursor) = part.split_once(':')?;
            let id = AccountId::try_from(id.to_owned()).ok()?;
            let cursor = match cursor {
                "-" => None,
                c => Some(Cursor::decode(c)?),
            };
            Some((id, cursor))
        })
        .collect()
}

async fn search(
    daemon: &Arc<Daemon>,
    agent: Option<&AgentName>,
    account: &str,
    query: &str,
    limit: Option<u32>,
    cursor: Option<String>,
) -> Result<SearchAnswer, Problem> {
    let limit = page_limit(limit, "conversations")?;
    let query = parse_query(query)?;
    if account == "all" {
        let (targets, left_out) = targets(daemon, agent);
        let cursors = match cursor {
            Some(text) => Some(decode_all(&text).ok_or_else(old_cursor)?),
            None => None,
        };
        let mut answer = blocking(move || search_all(&targets, &query, limit, cursors)).await?;
        answer.left_out = left_out;
        return Ok(answer);
    }
    let target = target(daemon, agent, account)?;
    let cursor = match cursor {
        Some(text) => Some(Cursor::decode(&text).ok_or_else(old_cursor)?),
        None => None,
    };
    blocking(move || {
        let reader = target.open()?;
        let results = reader
            .query(&query, &target.audience, limit, cursor)
            .map_err(|e| store_problem(target.name(), e))?;
        let found = shape_results(&reader, &target, &results.page, results.snapshot)?;
        Ok(SearchAnswer {
            note: NOTE.to_owned(),
            account: target.id().to_string(),
            count: Count {
                conversations: results.conversations,
                messages: results.messages,
            },
            years: years(&results.years),
            next_cursor: results.next.map(|c| c.encode()),
            conversations: found,
            left_out: Vec::new(),
        })
    })
    .await
}

fn years(list: &[(i32, u64)]) -> BTreeMap<String, u64> {
    list.iter().map(|(y, n)| (y.to_string(), *n)).collect()
}

/// Every readable account searched under its own rights, their pages
/// merged newest first; the cursor keeps each account's place.
fn search_all(
    targets: &[Target],
    query: &owl_query::Query,
    limit: u32,
    cursors: Option<BTreeMap<AccountId, Option<Cursor>>>,
) -> Result<SearchAnswer, Problem> {
    let mut count = Count::default();
    let mut years_all: BTreeMap<String, u64> = BTreeMap::new();
    let mut pages = Vec::new();
    for (i, target) in targets.iter().enumerate() {
        let cursor = match &cursors {
            // An account added since the first page is not in this search.
            Some(cursors) => match cursors.get(target.id()) {
                Some(Some(c)) => Some(*c),
                Some(None) | None => continue,
            },
            None => None,
        };
        let reader = target.open()?;
        let results = reader
            .query(query, &target.audience, limit, cursor)
            .map_err(|e| store_problem(target.name(), e))?;
        count.conversations += results.conversations;
        count.messages += results.messages;
        for (year, n) in years(&results.years) {
            *years_all.entry(year).or_default() += n;
        }
        pages.push((i, reader, results, cursor));
    }
    // Newest first across accounts; within one, the store's order.
    let mut merged: Vec<(usize, usize)> = pages
        .iter()
        .enumerate()
        .flat_map(|(p, (_, _, results, _))| (0..results.page.len()).map(move |k| (p, k)))
        .collect();
    merged.sort_by(|a, b| {
        let ca = &pages[a.0].2.page[a.1];
        let cb = &pages[b.0].2.page[b.1];
        cb.date
            .cmp(&ca.date)
            .then(a.0.cmp(&b.0))
            .then(a.1.cmp(&b.1))
    });
    merged.truncate(limit as usize);
    let mut taken = vec![0usize; pages.len()];
    for (p, _) in &merged {
        taken[*p] += 1;
    }
    let mut next: BTreeMap<AccountId, Option<Cursor>> = BTreeMap::new();
    let mut more = false;
    let mut shaped: HashMap<(usize, usize), Found> = HashMap::new();
    for (p, (i, reader, results, cursor)) in pages.iter().enumerate() {
        let target = &targets[*i];
        let k = taken[p];
        let place = if k == results.page.len() {
            results.next
        } else if k == 0 {
            Some(cursor.unwrap_or(Cursor::start(results.snapshot)))
        } else {
            Some(Cursor::after(results.snapshot, &results.page[k - 1]))
        };
        more |= place.is_some();
        next.insert(target.id().clone(), place);
        let found = shape_results(reader, target, &results.page[..k], results.snapshot)?;
        for (j, f) in found.into_iter().enumerate() {
            shaped.insert((p, j), f);
        }
    }
    let conversations = merged.iter().filter_map(|key| shaped.remove(key)).collect();
    Ok(SearchAnswer {
        note: NOTE.to_owned(),
        account: "all".to_owned(),
        count,
        years: years_all,
        next_cursor: more.then(|| encode_all(&next)),
        conversations,
        left_out: Vec::new(),
    })
}

/// A page's conversations as the answer gives them: whole, or as stubs.
fn shape_results(
    reader: &Reader,
    target: &Target,
    page: &[Conversation],
    snapshot: i64,
) -> Result<Vec<Found>, Problem> {
    let fail = |e: StoreError| store_problem(target.name(), e);
    let ids: Vec<ConversationId> = page.iter().map(|c| c.id).collect();
    let summaries = reader.summaries(&ids, snapshot).map_err(fail)?;
    let newest: Vec<owl_types::LocalId> = page.iter().map(|c| c.newest).collect();
    let briefs = reader.briefs(&newest, &Audience::User).map_err(fail)?;
    let from_of = |id| {
        briefs
            .iter()
            .find(|b| b.id == id)
            .and_then(|b| b.from.clone())
            .map(person)
    };
    Ok(page
        .iter()
        .zip(summaries)
        .map(|(c, summary)| {
            if c.set_apart {
                return Found::Apart(Stub {
                    account: target.id().clone(),
                    conversation: c.id.to_string(),
                    set_apart: true,
                    newest: utc(c.date),
                    from: from_of(c.newest),
                });
            }
            Found::Whole(Box::new(FoundConversation {
                account: target.id().clone(),
                conversation: c.id.to_string(),
                subject: c.subject.clone().unwrap_or_default(),
                newest: utc(c.date),
                people: summary.people.into_iter().map(person).collect(),
                messages: c.messages,
                matching: c.matching,
                unread: summary.unread,
                in_inbox: summary.in_inbox,
                labels: summary.labels,
                attachments: summary.attachments,
                snippet: c.snippet.clone(),
                copied: c.headers_only.then(|| "headers".to_owned()),
                deleted_on_server: c.state == MessageState::DeletedOnServer,
            }))
        })
        .collect())
}

/// Where a conversation's next page starts: a message by its date and id,
/// and a character of its text.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
struct Place {
    date: i64,
    message: i64,
    offset: usize,
}

impl Place {
    fn encode(&self) -> String {
        format!("{}.{}.{}", self.date, self.message, self.offset)
    }

    fn decode(text: &str) -> Option<Place> {
        let mut parts = text.split('.');
        let place = Place {
            date: parts.next()?.parse().ok()?,
            message: parts.next()?.parse().ok()?,
            offset: parts.next()?.parse().ok()?,
        };
        parts.next().is_none().then_some(place)
    }
}

fn no_conversation(name: &str, conversation: &str) -> Problem {
    Problem::new(
        code::NOT_FOUND,
        format!("There is no conversation \"{conversation}\" in {name}."),
    )
}

async fn read_conversation(
    daemon: &Arc<Daemon>,
    agent: Option<&AgentName>,
    account: &str,
    conversation: &str,
    cursor: Option<String>,
) -> Result<ConversationAnswer, Problem> {
    let target = Arc::new(target(daemon, agent, account)?);
    let Some(id) = ConversationId::parse(conversation) else {
        return Err(no_conversation(target.name(), conversation));
    };
    let place = match cursor {
        Some(text) => Some(Place::decode(&text).ok_or_else(old_cursor)?),
        None => None,
    };
    // Twice at most: a text that trips a rule on its way sets its
    // conversation apart, and the second answer is its stubs.
    for _ in 0..2 {
        match read_conversation_once(Arc::clone(&target), id, conversation, place).await? {
            Read::Answer(answer) => return Ok(answer),
            Read::Tripped(hits) => set_apart_on_the_way(daemon, &target, hits).await,
        }
    }
    Err(Problem::new(
        code::SET_APART,
        set_apart_words(target.name()),
    ))
}

/// A conversation's page, or the messages whose text tripped a rule on its
/// way to an agent.
enum Read {
    Answer(ConversationAnswer),
    Tripped(Vec<(LocalId, u8)>),
}

async fn read_conversation_once(
    target: Arc<Target>,
    id: ConversationId,
    conversation: &str,
    place: Option<Place>,
) -> Result<Read, Problem> {
    let conversation = conversation.to_owned();
    blocking(move || {
        let reader = target.open()?;
        let read = reader
            .conversation_for(id, &target.audience)
            .map_err(|e| store_problem(target.name(), e))?
            .ok_or_else(|| no_conversation(target.name(), &conversation))?;
        let start = place.map_or(0, |p| {
            read.messages
                .partition_point(|m| (m.internal_date, m.id.0) < (p.date, p.message))
        });
        let mut answer = ConversationAnswer {
            note: NOTE.to_owned(),
            account: target.id().clone(),
            conversation: id.to_string(),
            set_apart: read.set_apart,
            words: read.set_apart.then(|| set_apart_words(target.name())),
            messages: Vec::new(),
            next_cursor: None,
        };
        let mut bytes = 0;
        let mut offset = place
            .filter(|p| {
                read.messages
                    .get(start)
                    .is_some_and(|m| m.id.0 == p.message)
            })
            .map_or(0, |p| p.offset);
        for m in &read.messages[start..] {
            let here = Place {
                date: m.internal_date,
                message: m.id.0,
                offset,
            };
            if answer.messages.len() == PAGE_MESSAGES {
                answer.next_cursor = Some(here.encode());
                break;
            }
            if read.set_apart {
                answer.messages.push(MessageAnswer::Apart(MessageStub {
                    message: m.id.0,
                    set_apart: true,
                    date: utc(m.date),
                    from: m.from.first().cloned().map(person),
                }));
                continue;
            }
            let text = message_text(&reader, &target, m);
            if let Text::Read(parsed) = &text {
                let hit = owl_sync::apart::counted(
                    &target.audience,
                    owl_sync::apart::outgoing_message(parsed),
                );
                if hit != 0 {
                    return Ok(Read::Tripped(vec![(m.id, hit)]));
                }
            }
            let mut chars = MESSAGE_CHARS;
            let (shaped, size, cut) = loop {
                let (shaped, cut) = whole_message(&target, m, &text, offset, chars);
                let size = serde_json::to_vec(&shaped).map_or(usize::MAX, |v| v.len());
                // A message alone always goes, cut as short as needed.
                if bytes + size <= PAGE_BYTES || (answer.messages.is_empty() && chars <= 1) {
                    break (shaped, size, cut);
                }
                if !answer.messages.is_empty() {
                    answer.next_cursor = Some(here.encode());
                    return Ok(Read::Answer(answer));
                }
                chars /= 2;
            };
            bytes += size;
            answer.messages.push(MessageAnswer::Whole(Box::new(shaped)));
            if let Some(cut) = cut {
                answer.next_cursor = Some(
                    Place {
                        offset: cut.to as usize,
                        ..here
                    }
                    .encode(),
                );
                break;
            }
            offset = 0;
        }
        Ok(Read::Answer(answer))
    })
    .await
}

/// What a message's file says, or why it says nothing.
enum Text {
    /// Only its headers are copied yet.
    Headers,
    Read(Box<owl_mime::Message>),
    Damaged(&'static str),
}

fn message_text(reader: &Reader, target: &Target, m: &MessageRead) -> Text {
    if m.headers_only {
        return Text::Headers;
    }
    if m.state == MessageState::Damaged {
        return Text::Damaged(DAMAGED);
    }
    match reader.read_raw(m.id) {
        Ok(raw) => match owl_mime::parse(&raw, m.internal_date) {
            owl_mime::Parsed::Read(message) => Text::Read(message),
            owl_mime::Parsed::Failed => Text::Damaged(
                "This mail could not be read on this computer: its text cannot be shown.",
            ),
        },
        Err(ReadError::HeadersOnly(_)) => Text::Headers,
        Err(e) => {
            tracing::warn!(account = %target.id(), message = m.id.0, error = %e, "reading a message's file");
            Text::Damaged(DAMAGED)
        }
    }
}

const DAMAGED: &str = "This mail's file is damaged on this computer: its text cannot be shown.";

/// `m` as an answer gives it, its text from character `offset`, at most
/// `chars` of it (and of its hidden text); the cut, when the text goes on.
fn whole_message(
    target: &Target,
    m: &MessageRead,
    text: &Text,
    offset: usize,
    chars: usize,
) -> (WholeMessage, Option<TextCut>) {
    let first = offset == 0;
    let mut out = WholeMessage {
        message: m.id.0,
        date: utc(m.date),
        from: m.from.first().cloned().map(person),
        to: m.to.iter().cloned().map(person).collect(),
        cc: m.cc.iter().cloned().map(person).collect(),
        subject: m.subject.clone(),
        provenance: Provenance {
            account: target.id().clone(),
            warnings: Vec::new(),
            authentication: Authentication::unknown(),
        },
        visible_text: String::new(),
        text_cut: None,
        copied: if m.headers_only { "headers" } else { "full" }.to_owned(),
        links: Vec::new(),
        links_dropped: 0,
        attachments: if first {
            m.attachments.iter().map(brief).collect()
        } else {
            Vec::new()
        },
        unread: !m.view.seen,
        in_inbox: m.view.inbox,
        labels: m.labels.clone(),
        deleted_on_server: m.state == MessageState::DeletedOnServer,
        damaged: None,
        hidden_from_the_user: None,
    };
    let message = match text {
        Text::Headers => return (out, None),
        Text::Damaged(words) => {
            out.damaged = Some((*words).to_owned());
            return (out, None);
        }
        Text::Read(message) => message,
    };
    out.provenance.warnings = message.warnings.clone();
    if target.settings.provider == Provider::Gmail
        && let Some(auth) = message.authentication("mx.google.com")
    {
        out.provenance.authentication = Authentication::Checked {
            by: auth.by,
            spf: auth.spf,
            dkim: auth.dkim,
            dmarc: auth.dmarc,
        };
    }
    let (slice, cut) = chars_slice(&message.visible_text, offset, chars);
    out.visible_text = slice.to_owned();
    out.text_cut = cut;
    if first {
        out.links = message
            .links
            .iter()
            .take(LINKS)
            .map(|l| LinkAnswer {
                text: l.text.clone(),
                target: l.target.clone(),
                text_names_another_host: l.text_names_another_host,
            })
            .collect();
        out.links_dropped =
            message.links_dropped + message.links.len().saturating_sub(LINKS) as u64;
        if !message.hidden_text.is_empty() {
            let (hidden, hidden_cut) = chars_slice(&message.hidden_text, 0, chars);
            out.hidden_from_the_user = Some(Hidden {
                warning: HIDDEN_WARNING.to_owned(),
                text: hidden.to_owned(),
                cut: hidden_cut.is_some(),
            });
        }
    }
    let cut = cut.filter(|c| c.to < c.of);
    (out, cut)
}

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

fn text_word(status: TextStatus) -> &'static str {
    match status {
        TextStatus::Text => "available",
        TextStatus::Pending => "pending",
        TextStatus::NoText => "none",
        TextStatus::TooLarge => "too_large",
        TextStatus::Bomb | TextStatus::WorkerDied | TextStatus::TimedOut => "unreadable",
    }
}

fn brief(a: &AttachmentRead) -> AttachmentBrief {
    AttachmentBrief {
        attachment: a.id.0,
        name: a.name.clone(),
        mime_type: a.mime_type.clone(),
        size: a.size,
        text: text_word(a.text).to_owned(),
    }
}

#[allow(clippy::too_many_arguments)]
async fn attachments(
    daemon: &Arc<Daemon>,
    agent: Option<&AgentName>,
    account: &str,
    query: Option<String>,
    conversation: Option<String>,
    limit: Option<u32>,
    cursor: Option<String>,
) -> Result<AttachmentsAnswer, Problem> {
    let limit = page_limit(limit, "attachments")?;
    let target = target(daemon, agent, account)?;
    let cursor = match cursor {
        Some(text) => Some(AttachmentCursor::decode(&text).ok_or_else(old_cursor)?),
        None => None,
    };
    enum Scope {
        Query(owl_query::Query),
        Conversation(ConversationId),
    }
    let scope = match (query, conversation) {
        (Some(query), None) => Scope::Query(parse_query(&query)?),
        (None, Some(conversation)) => Scope::Conversation(
            ConversationId::parse(&conversation)
                .ok_or_else(|| no_conversation(target.name(), &conversation))?,
        ),
        _ => {
            return Err(Problem::new(
                owl_link::code::BAD_REQUEST,
                "Give either a query or a conversation, not both.",
            ));
        }
    };
    blocking(move || {
        let reader = target.open()?;
        let scope_ref = match &scope {
            Scope::Query(q) => AttachmentScope::Query(q),
            Scope::Conversation(c) => AttachmentScope::Conversation(*c),
        };
        let page = reader
            .attachments(scope_ref, &target.audience, limit, cursor)
            .map_err(|e| store_problem(target.name(), e))?;
        if page.set_apart {
            return Err(Problem::new(
                code::SET_APART,
                set_apart_words(target.name()),
            ));
        }
        Ok(AttachmentsAnswer {
            note: NOTE.to_owned(),
            account: target.id().clone(),
            attachments: page
                .attachments
                .iter()
                .map(|a| AttachmentFound {
                    attachment: a.id.0,
                    conversation: a.conversation.to_string(),
                    message: a.message.0,
                    name: a.name.clone(),
                    mime_type: a.mime_type.clone(),
                    size: a.size,
                    from: a.from.clone().map(person),
                    date: utc(a.date),
                    text: text_word(a.text).to_owned(),
                })
                .collect(),
            next_cursor: page.next.map(|c| c.encode()),
        })
    })
    .await
}

fn no_text(words: &str) -> Problem {
    Problem::new(code::NO_TEXT, words)
}

async fn attachment_text(
    daemon: &Arc<Daemon>,
    agent: Option<&AgentName>,
    account: &str,
    attachment: i64,
    offset: u64,
) -> Result<AttachmentTextAnswer, Problem> {
    let target = Arc::new(target(daemon, agent, account)?);
    let key = (target.id().clone(), attachment);
    // Rights are checked again even when the text is in memory.
    let cached = texts_get(daemon, &key);
    let need_raw = cached.is_none();
    let t = Arc::clone(&target);
    let (found, raw) = blocking(move || {
        let reader = t.open()?;
        let missing = || {
            Problem::new(
                code::NOT_FOUND,
                format!("There is no attachment {attachment} in {}.", t.name()),
            )
        };
        let (found, set_apart) = reader
            .attachment(AttachmentId(attachment), &t.audience)
            .map_err(|e| store_problem(t.name(), e))?
            .ok_or_else(missing)?;
        if set_apart {
            return Err(Problem::new(code::SET_APART, set_apart_words(t.name())));
        }
        let words = match found.text {
            TextStatus::Text | TextStatus::Pending => None,
            TextStatus::NoText => Some(
                "This attachment has no text to read: an image, or a kind of file hocus-owl \
                 does not read.",
            ),
            TextStatus::TooLarge => Some("This attachment is too large for its text to be read."),
            TextStatus::Bomb | TextStatus::WorkerDied | TextStatus::TimedOut => {
                Some("This attachment's text could not be read safely on this computer.")
            }
        };
        if let Some(words) = words {
            return Err(no_text(words));
        }
        if !need_raw {
            return Ok((found, None));
        }
        let raw = reader.read_raw(found.message).map_err(|e| match e {
            ReadError::HeadersOnly(_) => no_text(
                "This attachment's mail is not copied whole yet: its text cannot be read now.",
            ),
            other => {
                tracing::warn!(error = %other, "reading an attachment's mail");
                no_text(DAMAGED)
            }
        })?;
        Ok((found, Some(raw)))
    })
    .await?;
    let text = match (cached, raw) {
        (Some(text), _) => text,
        (None, Some(raw)) => {
            let text = extract(daemon, &found, raw).await?;
            keep_text(daemon, key, Arc::clone(&text));
            text
        }
        (None, None) => return Err(no_text(DAMAGED)),
    };
    // Checked again on its way: a newer worker may read more than the
    // one whose text was checked when it was indexed.
    let hit = owl_sync::apart::counted(&target.audience, owl_sync::apart::outgoing(&text));
    if hit != 0 {
        set_apart_on_the_way(daemon, &target, vec![(found.message, hit)]).await;
        return Err(Problem::new(
            code::SET_APART,
            set_apart_words(target.name()),
        ));
    }
    let (slice, cut) = chars_slice(&text, offset as usize, TEXT_CHARS);
    let chars = cut.map_or(slice.chars().count() as u64, |c| c.of);
    Ok(AttachmentTextAnswer {
        note: NOTE.to_owned(),
        account: target.id().clone(),
        attachment,
        name: found.name.clone(),
        text: slice.to_owned(),
        offset,
        chars,
        next_offset: cut.filter(|c| c.to < c.of).map(|c| c.to),
    })
}

fn texts_get(daemon: &Daemon, key: &(AccountId, i64)) -> Option<Arc<str>> {
    daemon
        .reading
        .texts
        .lock()
        .unwrap_or_else(|e| e.into_inner())
        .get(key)
}

fn keep_text(daemon: &Daemon, key: (AccountId, i64), text: Arc<str>) {
    daemon
        .reading
        .texts
        .lock()
        .unwrap_or_else(|e| e.into_inner())
        .keep(key, text);
}

/// The attachment's text, extracted again by the confined worker.
async fn extract(
    daemon: &Daemon,
    found: &AttachmentRead,
    raw: Vec<u8>,
) -> Result<Arc<str>, Problem> {
    let part = found.part.clone();
    let bytes = blocking(move || Ok(owl_mime::attachment_bytes(&raw, &part)))
        .await?
        .ok_or_else(|| no_text("This attachment cannot be found in its mail any more."))?;
    let Some(program) = crate::extract::worker_program() else {
        return Err(no_text(
            "hocus-owl's attachments' reader is missing beside the background process: \
             reinstall hocus-owl.",
        ));
    };
    let hint = owl_extract::Hint::new(&found.mime_type, found.name.as_deref());
    let outcome = {
        let _one = daemon.worker.lock().await;
        owl_extract::extract(&program, &bytes, &hint, &owl_extract::Limits::default()).await
    };
    match outcome {
        Ok(owl_extract::Outcome::Text(text)) => Ok(Arc::from(text)),
        Ok(owl_extract::Outcome::NoText) => Err(no_text(
            "This attachment has no text to read: an image, or a kind of file hocus-owl does \
             not read.",
        )),
        Ok(owl_extract::Outcome::TooLarge) => Err(no_text(
            "This attachment is too large for its text to be read.",
        )),
        Ok(_) => Err(no_text(
            "This attachment's text could not be read safely on this computer.",
        )),
        Err(e) => {
            tracing::error!(error = %e, "starting the attachments' worker");
            Err(no_text(
                "hocus-owl's attachments' reader could not start: try again later.",
            ))
        }
    }
}

/// Each account's place in its change feed.
fn encode_seqs(seqs: &BTreeMap<AccountId, i64>) -> String {
    seqs.iter()
        .map(|(id, seq)| format!("{id}:{seq}"))
        .collect::<Vec<_>>()
        .join(",")
}

fn decode_seqs(text: &str) -> Option<BTreeMap<AccountId, i64>> {
    if text.is_empty() {
        return Some(BTreeMap::new());
    }
    text.split(',')
        .map(|part| {
            let (id, seq) = part.split_once(':')?;
            Some((AccountId::try_from(id.to_owned()).ok()?, seq.parse().ok()?))
        })
        .collect()
}

async fn changes(
    daemon: &Arc<Daemon>,
    agent: Option<&AgentName>,
    account: Option<&str>,
    cursor: Option<String>,
) -> Result<ChangesAnswer, Problem> {
    let (targets, left_out) = match account {
        Some(account) => (vec![target(daemon, agent, account)?], Vec::new()),
        None => targets(daemon, agent),
    };
    let since = match cursor {
        Some(text) => Some(decode_seqs(&text).ok_or_else(old_cursor)?),
        None => None,
    };
    let mut answer = blocking(move || {
        let mut answer = ChangesAnswer {
            note: NOTE.to_owned(),
            cursor: String::new(),
            changes: Vec::new(),
            more: false,
            left_out: Vec::new(),
        };
        let mut seqs = since.clone().unwrap_or_default();
        for target in &targets {
            let reader = target.open()?;
            let fail = |e: StoreError| store_problem(target.name(), e);
            let last = reader.last_seq().map_err(fail)?;
            let Some(since) = &since else {
                seqs.insert(target.id().clone(), last);
                continue;
            };
            // An account added since the cursor: all of it is new.
            let after = since.get(target.id()).copied().unwrap_or(0);
            if after > last {
                return Err(old_cursor());
            }
            let feed = reader.changes_since(after, CHANGES).map_err(fail)?;
            answer.more |= feed.len() as u32 == CHANGES;
            seqs.insert(target.id().clone(), feed.last().map_or(after, |c| c.seq));
            // One entry a message, with everything that happened to it.
            let mut order: Vec<owl_types::LocalId> = Vec::new();
            let mut what: HashMap<owl_types::LocalId, Vec<String>> = HashMap::new();
            for change in &feed {
                let Some(message) = change.message else {
                    continue;
                };
                let kinds = what.entry(message).or_insert_with(|| {
                    order.push(message);
                    Vec::new()
                });
                let kind = change.what.as_str().to_owned();
                if !kinds.contains(&kind) {
                    kinds.push(kind);
                }
            }
            for b in reader.briefs(&order, &target.audience).map_err(fail)? {
                answer.changes.push(ChangeAnswer {
                    account: target.id().clone(),
                    message: b.id.0,
                    conversation: b.conversation.to_string(),
                    what: what.remove(&b.id).unwrap_or_default(),
                    date: utc(b.date),
                    from: b.from.map(person),
                    set_apart: b.set_apart,
                    subject: (!b.set_apart).then_some(b.subject),
                    deleted_on_server: b.state == MessageState::DeletedOnServer,
                    copied: b.headers_only.then(|| "headers".to_owned()),
                });
            }
        }
        answer.cursor = encode_seqs(&seqs);
        Ok(answer)
    })
    .await?;
    answer.left_out = left_out;
    Ok(answer)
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

    #[test]
    fn cursors_read_back() {
        let place = Place {
            date: 1_700_000_000,
            message: 42,
            offset: 100_000,
        };
        assert_eq!(Place::decode(&place.encode()), Some(place));
        let mut seqs = BTreeMap::new();
        seqs.insert(AccountId::try_from("travail".to_owned()).unwrap(), 12);
        seqs.insert(AccountId::try_from("perso".to_owned()).unwrap(), 40);
        assert_eq!(decode_seqs(&encode_seqs(&seqs)), Some(seqs));
        assert_eq!(decode_seqs("perso:x"), None);
    }

    #[test]
    fn the_text_cache_keeps_64_mb() {
        let mut texts = Texts::default();
        let id = AccountId::try_from("perso".to_owned()).unwrap();
        let big: Arc<str> = Arc::from("x".repeat(20 << 20));
        for n in 0..4 {
            texts.keep((id.clone(), n), Arc::clone(&big));
        }
        assert!(texts.bytes <= TEXTS_KEPT);
        assert!(texts.get(&(id.clone(), 0)).is_none());
        assert!(texts.get(&(id, 3)).is_some());
    }
}
