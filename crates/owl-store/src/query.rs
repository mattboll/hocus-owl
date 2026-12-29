//! Sprint 4's search (search-mcp.md, sections 2, 3, 6 and 8): an
//! `owl-query` query run as one SQL statement. Words, phrases and prefixes
//! go to FTS5 through the one folding, `from:` `to:` `subject:` `filename:`
//! to its columns, the rest to the metadata; every part on the same
//! message. Messages are then grouped by conversation, newest first, with
//! exact counts and the conversations per year, a page at a time.
//!
//! What agents may see is decided inside the SQL, never by a second pass
//! over results: for an agent, a query with any content part leaves out
//! the set-apart conversations before matching, so a hit, a miss or a count
//! never reveals a word they hold (spike 11); a query without one finds
//! them as stubs.

use std::collections::BTreeMap;

use owl_query::{Day, Field, Node, Place, Query, State, Term, Text};
use owl_types::{AgentsRead, ConversationId, LocalId};
use rusqlite::types::Value;
use rusqlite::{Connection, OptionalExtension, params, params_from_iter};

use crate::error::StoreError;
use crate::fold::{fold, query_tokens};
use crate::journal::{INBOX, SEEN, Waiting};
use crate::read::MessageState;
use owl_types::apart::{BY_HAND, UNCHECKED, UNSURE};

/// Conversations a page holds unless asked otherwise (decision 0005).
pub const PAGE: u32 = 50;
/// The most a page holds.
pub const MAX_PAGE: u32 = 200;
/// Who the results are for (search-mcp.md, section 6). The audience comes
/// from the connection, never from a request: deciding it is the
/// background process's.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum Audience {
    /// The user sees everything.
    User,
    /// An agent, under the account's rights.
    Agent {
        read: AgentsRead,
        /// The set-apart reasons the account's toggles count, as
        /// `messages.apart`'s bits; unsure is added whatever it says.
        mask: u8,
        /// `set-apart-senders`: addresses, or `@domain`.
        senders: Vec<String>,
    },
}

/// Where the next page starts: the last conversation seen, and the newest
/// message the first page could see, so mail stored between two pages
/// neither repeats nor hides a result.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct Cursor {
    snapshot: i64,
    newest: i64,
    conversation: i64,
}

impl Cursor {
    /// A first page's cursor that keeps `snapshot`: what pages after it
    /// see, without skipping anything.
    pub fn start(snapshot: i64) -> Cursor {
        Cursor {
            snapshot,
            newest: i64::MAX,
            conversation: i64::MAX,
        }
    }

    /// The next page starts after `last`, a conversation of a page read
    /// under `snapshot`: how pages of several accounts are merged.
    pub fn after(snapshot: i64, last: &Conversation) -> Cursor {
        Cursor {
            snapshot,
            newest: last.date,
            conversation: last.id.key(),
        }
    }

    pub fn snapshot(&self) -> i64 {
        self.snapshot
    }

    /// As the link carries it.
    pub fn encode(&self) -> String {
        format!("{}.{}.{}", self.snapshot, self.newest, self.conversation)
    }

    /// `None` for anything [`Cursor::encode`] did not write.
    pub fn decode(text: &str) -> Option<Cursor> {
        let mut parts = text.split('.').map(str::parse::<i64>);
        let cursor = Cursor {
            snapshot: parts.next()?.ok()?,
            newest: parts.next()?.ok()?,
            conversation: parts.next()?.ok()?,
        };
        parts.next().is_none().then_some(cursor)
    }
}

/// A conversation found, by its newest matching message.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Conversation {
    pub id: ConversationId,
    pub newest: LocalId,
    /// The newest matching message's INTERNALDATE, seconds since the epoch.
    pub date: i64,
    /// Its messages, and how many of them match.
    pub messages: u64,
    pub matching: u64,
    /// Set apart for this agent: a stub, with its sender and date only.
    pub set_apart: bool,
    /// The newest matching message's; `None` in a stub.
    pub subject: Option<String>,
    /// The newest matching message's; `None` in a stub, or until it is
    /// written (a message here by its headers only, or stored before
    /// Sprint 4 and not rescanned yet).
    pub snippet: Option<String>,
    /// The sender as lists show it.
    pub sender: String,
    /// Gone from the server but kept here (SYNC-01): found, and marked.
    pub state: MessageState,
    /// Only its headers are here yet (the copy's first phase).
    pub headers_only: bool,
}

/// What a search found.
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct Results {
    /// The newest message this search could see: the next pages keep it.
    pub snapshot: i64,
    /// Matching conversations and messages, exact.
    pub conversations: u64,
    pub messages: u64,
    /// Matching conversations by the local year of their newest matching
    /// message, newest year first.
    pub years: Vec<(i32, u64)>,
    pub page: Vec<Conversation>,
    /// `None` on the last page.
    pub next: Option<Cursor>,
}

/// One conversation's numbers, before its page is read.
struct Group {
    key: i64,
    newest: i64,
    id: i64,
    matching: u64,
    year: i32,
    set_apart: bool,
}

/// Bound values, numbered as they are written into the SQL.
#[derive(Default)]
pub(crate) struct Bind(pub(crate) Vec<Value>);

impl Bind {
    pub(crate) fn add(&mut self, value: impl Into<Value>) -> String {
        self.0.push(value.into());
        format!("?{}", self.0.len())
    }
}

/// The mailboxes a part names, by their special use (never their names,
/// but INBOX's, which has none).
#[derive(Default)]
struct Mailboxes {
    inbox: Vec<i64>,
    sent: Vec<i64>,
    drafts: Vec<i64>,
    trash: Vec<i64>,
    spam: Vec<i64>,
}

impl Mailboxes {
    fn read(db: &Connection) -> Result<Mailboxes, StoreError> {
        let mut statement = db
            .prepare_cached("SELECT id, special_use, upper(name) FROM mailboxes")
            .map_err(StoreError::sqlite("reading the mailboxes"))?;
        let rows: Vec<(i64, Option<String>, String)> = statement
            .query_map([], |r| Ok((r.get(0)?, r.get(1)?, r.get(2)?)))
            .and_then(|rows| rows.collect())
            .map_err(StoreError::sqlite("reading the mailboxes"))?;
        let mut boxes = Mailboxes::default();
        for (id, special_use, name) in rows {
            let list = match special_use.as_deref() {
                Some("\\Sent") => &mut boxes.sent,
                Some("\\Drafts") => &mut boxes.drafts,
                Some("\\Trash") => &mut boxes.trash,
                Some("\\Junk") => &mut boxes.spam,
                None if name == "INBOX" => &mut boxes.inbox,
                _ => continue,
            };
            list.push(id);
        }
        Ok(boxes)
    }
}

/// `m` has a place in one of `mailboxes`.
fn located(mailboxes: &[i64]) -> String {
    if mailboxes.is_empty() {
        return "0".to_owned();
    }
    format!(
        "EXISTS (SELECT 1 FROM locations l WHERE l.message = m.id AND l.mailbox IN ({}))",
        ids(mailboxes.iter().copied())
    )
}

fn ids(list: impl IntoIterator<Item = i64>) -> String {
    list.into_iter()
        .map(|id| id.to_string())
        .collect::<Vec<_>>()
        .join(",")
}

/// The FTS5 term for a word, a phrase or a prefix: its tokens folded as
/// the index is, quoted, so nothing typed is FTS5 syntax. `None` when
/// nothing is left to look for (`l'` alone).
pub(crate) fn fts_term(text: &Text) -> Option<String> {
    let (value, prefix) = match text {
        Text::Word(v) | Text::Phrase(v) => (v, false),
        Text::Prefix(v) => (v, true),
    };
    let tokens = query_tokens(value);
    if tokens.is_empty() {
        return None;
    }
    // A word that folds into several tokens (`FA-2019-00123`) stays a
    // phrase, so an identifier finds what it names (CONT-54).
    let mut term = format!("\"{}\"", tokens.join(" "));
    if prefix {
        term.push('*');
    }
    Some(term)
}

/// A label as `label:` compares it: each `/`-level folded, `-` and runs of
/// spaces as one space.
fn label_key(label: &str) -> String {
    label
        .split('/')
        .map(|level| fold(level).split_whitespace().collect::<Vec<_>>().join(" "))
        .collect::<Vec<_>>()
        .join("/")
}

/// Whether a part reads what a mail says (search-mcp.md, section 6):
/// those never find a set-apart conversation. `from:`, the dates, `is:` and
/// `in:` reveal what agents see anyway, or a state.
fn reads_content(term: &Term) -> bool {
    match term {
        Term::Text(_) | Term::HasAttachment | Term::Label(_) => true,
        Term::Field(field, _) => *field != Field::From,
        Term::Is(_) | Term::In(_) | Term::Before(_) | Term::After(_) => false,
    }
}

/// The first second of a local day, by SQLite's reading of the system's
/// time zone (the same as `localtime` in the years' count).
fn day_start(db: &Connection, day: Day) -> Result<i64, StoreError> {
    db.query_row(
        "SELECT unixepoch(?1, 'utc')",
        params![day.to_string()],
        |r| r.get(0),
    )
    .map_err(StoreError::sqlite("reading a day's start"))
}

/// The reasons an agent's search counts in a conversation's state: the
/// account's toggles, and what always counts (unsure, never checked, by
/// hand).
pub(crate) fn counted(mask: u8) -> u8 {
    mask | UNSURE | UNCHECKED | BY_HAND
}

/// The conversations of the senders the user named: addresses, or
/// `@domain`, each by its index. None when there are none.
pub(crate) fn senders_sets(senders: &[String], bind: &mut Bind) -> Vec<String> {
    let (domains, addresses): (Vec<String>, Vec<String>) = senders
        .iter()
        .map(|s| s.trim().to_lowercase())
        .filter(|s| !s.is_empty())
        .partition(|s| s.starts_with('@'));
    let list = |values: Vec<String>, bind: &mut Bind| {
        values
            .into_iter()
            .map(|v| bind.add(v))
            .collect::<Vec<_>>()
            .join(",")
    };
    let mut sets = Vec::new();
    if !addresses.is_empty() {
        sets.push(format!(
            "SELECT coalesce(x.thread, -x.id) FROM addresses a JOIN messages x ON x.id = a.message
             WHERE a.normalised IN ({}) AND a.role = 'from'",
            list(addresses, bind)
        ));
    }
    if !domains.is_empty() {
        sets.push(format!(
            "SELECT coalesce(x.thread, -x.id) FROM addresses a JOIN messages x ON x.id = a.message
             WHERE substr(a.normalised, instr(a.normalised, '@')) IN ({}) AND a.role = 'from'",
            list(domains, bind)
        ));
    }
    sets
}

/// The conversations set apart for an agent, as a set: their state (one
/// of their messages has a reason the account counts, was never checked
/// or under other rules, or the user set it apart by hand: migration 0005),
/// or a sender the user named. The search itself reads the state on the
/// rows it matches (`messages.conversation_apart`), at no cost; this set
/// is for a few conversations at a time.
fn apart_cte(mask: u8, senders: &[String], bind: &mut Bind) -> String {
    let mut sets = vec![format!(
        "SELECT conversation FROM apart_conversations WHERE (reasons & {}) <> 0",
        counted(mask)
    )];
    sets.extend(senders_sets(senders, bind));
    format!("apart(c) AS ({})", sets.join(" UNION "))
}

/// The read flag, the inbox or the Trash as the user sees it: the server's, unless a
/// waiting gesture says otherwise (foundations, rule 9).
fn view(waiting: &std::collections::HashMap<LocalId, bool>, server: String) -> String {
    if waiting.is_empty() {
        return server;
    }
    let (yes, no): (Vec<_>, Vec<_>) = waiting.iter().partition(|(_, v)| **v);
    let mut expression = "CASE".to_owned();
    for (list, value) in [(yes, 1), (no, 0)] {
        if !list.is_empty() {
            expression.push_str(&format!(
                " WHEN m.id IN ({}) THEN {value}",
                ids(list.into_iter().map(|(id, _)| id.0))
            ));
        }
    }
    format!("{expression} ELSE ({server}) END")
}

/// What an audience's results are filtered by.
pub(crate) enum Filter<'a> {
    /// Nothing is set apart: the user, or an agent reading everything.
    Everything,
    /// Set-apart conversations are stubs, and no content part finds them.
    Apart { mask: u8, senders: &'a [String] },
    /// An account closed to agents: nothing is found.
    Closed,
}

impl Audience {
    pub(crate) fn filter(&self) -> Filter<'_> {
        match self {
            Audience::User
            | Audience::Agent {
                read: AgentsRead::All,
                ..
            } => Filter::Everything,
            Audience::Agent {
                read: AgentsRead::AllButSetApart,
                mask,
                senders,
            } => Filter::Apart {
                mask: *mask,
                senders,
            },
            Audience::Agent {
                read: AgentsRead::Nothing,
                ..
            } => Filter::Closed,
        }
    }
}

/// The newest message a first page could see: a cursor keeps it.
pub(crate) fn snapshot_now(db: &Connection) -> Result<i64, StoreError> {
    db.query_row("SELECT coalesce(max(id), 0) FROM messages", [], |r| {
        r.get(0)
    })
    .map_err(StoreError::sqlite("reading the newest message"))
}

/// A query's SQL up to `matched (id, c, d)`: every message the query
/// matches, its conversation's key and its date; `apart (c)` too when set
/// apart applies.
pub(crate) struct Built {
    pub ctes: Vec<String>,
    pub bind: Vec<Value>,
}

pub(crate) fn build(
    db: &Connection,
    query: &Query,
    apart: Option<(u8, &[String])>,
    snapshot: i64,
) -> Result<Built, StoreError> {
    let mut bind = Bind::default();
    let mut ctes = Vec::new();
    let mut by_senders = false;
    if let Some((mask, senders)) = apart {
        ctes.push(apart_cte(mask, senders, &mut bind));
        let sets = senders_sets(senders, &mut bind);
        if !sets.is_empty() {
            ctes.push(format!("by_senders(c) AS ({})", sets.join(" UNION ")));
            by_senders = true;
        }
    }
    let mut wheres = vec![format!("m.id <= {}", bind.add(snapshot))];
    let known = Known::read(db, query)?;
    let Sql { set, condition } = node_sql(db, &query.root, &known, &mut bind)?;
    wheres.extend(condition);
    wheres.extend(bins_out(query, &known));
    wheres.extend(drafts_out(query).map(str::to_owned));
    if let Some((mask, _)) = apart
        && query.parts().iter().any(|p| reads_content(&p.term))
    {
        // The conversation's state, on the row: no lookup per match.
        wheres.push(format!("(m.conversation_apart & {}) = 0", counted(mask)));
        if by_senders {
            wheres.push("coalesce(m.thread, -m.id) NOT IN by_senders".to_owned());
        }
    }

    let from = if let Some(set) = set {
        ctes.push(format!("cand(id) AS ({set})"));
        // The matches first: FTS5 narrows, the rest filters.
        "cand CROSS JOIN messages m ON m.id = cand.id".to_owned()
    } else {
        "messages m".to_owned()
    };
    // The conversation's state, on the row, when set apart applies.
    let state = if apart.is_some() {
        ", m.conversation_apart AS a"
    } else {
        ""
    };
    ctes.push(format!(
        "matched AS (
            SELECT m.id AS id, coalesce(m.thread, -m.id) AS c, m.internal_date AS d{state}
            FROM {from} WHERE {})",
        wheres.join(" AND ")
    ));
    Ok(Built { ctes, bind: bind.0 })
}

/// A node's SQL on the message `m`: the FTS5 set its id must be in, and a
/// condition; neither when it holds for every message.
#[derive(Default)]
struct Sql {
    set: Option<String>,
    condition: Option<String>,
}

impl Sql {
    /// The whole as one condition; `None` when it holds for all.
    fn into_condition(self) -> Option<String> {
        let set = self.set.map(|set| format!("m.id IN ({set})"));
        match (set, self.condition) {
            (Some(set), Some(condition)) => Some(format!("{set} AND {condition}")),
            (set, condition) => set.or(condition),
        }
    }
}

/// The tree as SQL (gmail-misses.md section 2.3): an `All`'s FTS5 parts
/// stay candidate sets INTERSECTed, its other parts conditions ANDed; an
/// `Any` is a UNION of its branches' sets when every branch is FTS5's
/// alone, else its branches' conditions ORed; `Not` is `NOT (…)`. What
/// holds nothing to search once folded holds for all, and its negation is
/// left out as a negated part's is.
fn node_sql(
    db: &Connection,
    node: &Node,
    known: &Known,
    bind: &mut Bind,
) -> Result<Sql, StoreError> {
    let set_of = |sets: Vec<String>, joiner: &str| {
        (!sets.is_empty()).then(|| {
            sets.iter()
                .map(|s| format!("SELECT * FROM ({s})"))
                .collect::<Vec<_>>()
                .join(joiner)
        })
    };
    Ok(match node {
        Node::Part(part) => {
            // FTS5's parts: a match, kept as a candidate set when it must
            // hold, an exclusion when it must not.
            if let Some(sub) = fts_select(&part.term, bind) {
                match part.negated {
                    true => Sql {
                        set: None,
                        condition: Some(format!("m.id NOT IN ({sub})")),
                    },
                    false => Sql {
                        set: Some(sub),
                        condition: None,
                    },
                }
            } else {
                let condition = condition(db, &part.term, known, bind)?;
                Sql {
                    set: None,
                    condition: condition.map(|c| match part.negated {
                        true => format!("NOT ({c})"),
                        false => format!("({c})"),
                    }),
                }
            }
        }
        Node::All(nodes) => {
            let (mut sets, mut conditions) = (Vec::new(), Vec::new());
            for node in nodes {
                let Sql { set, condition } = node_sql(db, node, known, bind)?;
                sets.extend(set);
                conditions.extend(condition);
            }
            Sql {
                set: set_of(sets, " INTERSECT "),
                condition: (!conditions.is_empty()).then(|| conditions.join(" AND ")),
            }
        }
        Node::Any(nodes) => {
            let mut branches = Vec::new();
            for node in nodes {
                let branch = node_sql(db, node, known, bind)?;
                if branch.set.is_none() && branch.condition.is_none() {
                    return Ok(Sql::default());
                }
                branches.push(branch);
            }
            if branches.iter().all(|b| b.condition.is_none()) {
                Sql {
                    set: set_of(
                        branches.into_iter().flat_map(|b| b.set).collect(),
                        " UNION ",
                    ),
                    condition: None,
                }
            } else {
                let conditions: Vec<String> = branches
                    .into_iter()
                    .flat_map(Sql::into_condition)
                    .map(|c| format!("({c})"))
                    .collect();
                Sql {
                    set: None,
                    condition: Some(format!("({})", conditions.join(" OR "))),
                }
            }
        }
        Node::Not(node) => Sql {
            set: None,
            condition: node_sql(db, node, known, bind)?
                .into_condition()
                .map(|c| format!("NOT ({c})")),
        },
    })
}

/// What a query's parts are read against, read once a search, and only
/// what its parts need.
struct Known {
    mailboxes: Mailboxes,
    /// The gestures waiting to be sent, for `is:`, `in:inbox` and the
    /// Trash.
    waiting: Waiting,
    /// Every label, by its key, for `label:`.
    labels: Vec<(String, String)>,
}

impl Known {
    fn read(db: &Connection, query: &Query) -> Result<Known, StoreError> {
        let parts = query.parts();
        let needs = |f: fn(&Term) -> bool| parts.iter().any(|p| f(&p.term));
        let mailboxes = Mailboxes::read(db)?;
        // The Trash is the view too: a conversation trashed here and not
        // yet sent is in it, and out of every other search (triage.md
        // section 4), so the waiting gestures count whenever the Trash is
        // asked for or left out.
        let waiting = if needs(|t| matches!(t, Term::Is(_) | Term::In(Place::Inbox)))
            || asks_for(query, Place::Trash)
            || asks_for(query, Place::Spam)
            || !asks_for_bins(query)
        {
            Waiting::read(db)?
        } else {
            Waiting::default()
        };
        let labels = if needs(|t| matches!(t, Term::Label(_))) {
            let mut statement = db
                .prepare_cached("SELECT DISTINCT label FROM labels")
                .map_err(StoreError::sqlite("reading the labels"))?;
            statement
                .query_map([], |r| r.get::<_, String>(0))
                .and_then(|rows| rows.collect::<Result<Vec<_>, _>>())
                .map_err(StoreError::sqlite("reading the labels"))?
                .into_iter()
                .map(|l| (label_key(&l), l))
                .collect()
        } else {
            Vec::new()
        };
        Ok(Known {
            mailboxes,
            waiting,
            labels,
        })
    }
}

/// A text part's FTS5 select: the messages it matches. `None` for every
/// other part, and for text with nothing left to look for once folded.
fn fts_select(term: &Term, bind: &mut Bind) -> Option<String> {
    match term {
        Term::Text(text) => fts_term(text).map(|term| {
            let p = bind.add(term);
            format!(
                "SELECT rowid FROM fts_messages WHERE fts_messages MATCH {p}
                 UNION SELECT a.message FROM fts_attachments f
                       JOIN attachments a ON a.id = f.rowid
                 WHERE fts_attachments MATCH {p}"
            )
        }),
        Term::Field(field, text) => fts_term(text).map(|term| {
            let column = match field {
                Field::From => "sender",
                Field::To => "recipients",
                Field::Subject => "subject",
                Field::Filename => "attachments",
            };
            let p = bind.add(format!("{column} : {term}"));
            format!("SELECT rowid FROM fts_messages WHERE fts_messages MATCH {p}")
        }),
        _ => None,
    }
}

/// A part's condition on the message `m`, for every part but FTS5's;
/// `None` when it holds for all (text with nothing left once folded).
fn condition(
    db: &Connection,
    term: &Term,
    known: &Known,
    bind: &mut Bind,
) -> Result<Option<String>, StoreError> {
    let mailboxes = &known.mailboxes;
    let condition = match term {
        Term::Text(_) | Term::Field(..) => return Ok(None),
        Term::HasAttachment => {
            "EXISTS (SELECT 1 FROM attachments a WHERE a.message = m.id)".to_owned()
        }
        Term::Is(state) => {
            let server = format!(
                "instr(' ' || m.flags || ' ', {}) > 0",
                bind.add(format!(" {SEEN} "))
            );
            let seen = view(&known.waiting.seen, server);
            match state {
                State::Read => seen,
                State::Unread => format!("NOT ({seen})"),
            }
        }
        Term::In(place) => match place {
            Place::Inbox => {
                let server = format!("{} OR {}", labelled(INBOX, bind), located(&mailboxes.inbox));
                view(&known.waiting.inbox, server)
            }
            Place::Sent => format!(
                "{} OR {}",
                labelled("\\Sent", bind),
                located(&mailboxes.sent)
            ),
            // A `\Draft` by its flag too (migration 0009), off Gmail.
            Place::Drafts => format!(
                "m.draft = 1 OR {} OR {}",
                labelled("\\Draft", bind),
                located(&mailboxes.drafts)
            ),
            Place::Trash => view(&known.waiting.trash, located(&mailboxes.trash)),
            Place::Spam => view(&known.waiting.spam, located(&mailboxes.spam)),
            Place::Anywhere => "1".to_owned(),
        },
        Term::Label(value) => {
            let key = label_key(value);
            let names: Vec<String> = known
                .labels
                .iter()
                .filter(|(k, _)| *k == key)
                .map(|(_, name)| bind.add(name.clone()))
                .collect();
            if names.is_empty() {
                "0".to_owned()
            } else {
                format!(
                    "EXISTS (SELECT 1 FROM labels g WHERE g.message = m.id AND g.label IN ({}))",
                    names.join(",")
                )
            }
        }
        Term::Before(day) => format!("m.internal_date < {}", bind.add(day_start(db, *day)?)),
        Term::After(day) => format!("m.internal_date >= {}", bind.add(day_start(db, *day)?)),
    };
    Ok(Some(condition))
}

/// `m` has the label `name`.
fn labelled(name: &str, bind: &mut Bind) -> String {
    format!(
        "EXISTS (SELECT 1 FROM labels g WHERE g.message = m.id AND g.label = {})",
        bind.add(name.to_owned())
    )
}

/// Drafts are not a conversation's messages (writing.md, section 4): out
/// unless `in:drafts` asks for them, anywhere in the query, under no `-`.
fn drafts_out(query: &Query) -> Option<&'static str> {
    let asks = query
        .wanted()
        .iter()
        .any(|p| matches!(p.term, Term::In(Place::Drafts)));
    (!asks).then_some("m.draft = 0")
}

/// Whether the query asks for the Trash or spam (or anywhere), in any
/// branch, under no `-`: else they stay out, as in Gmail. For the whole
/// query: Gmail's reading of one branch could not be measured over IMAP
/// (gmail-misses.md section 2.1).
fn asks_for_bins(query: &Query) -> bool {
    query.wanted().iter().any(|p| {
        matches!(
            p.term,
            Term::In(Place::Trash | Place::Spam | Place::Anywhere)
        )
    })
}

/// Whether some part of the query names `place`, negated or not.
fn asks_for(query: &Query, place: Place) -> bool {
    query
        .parts()
        .iter()
        .any(|p| matches!(&p.term, Term::In(named) if *named == place))
}

/// Trash and spam stay out unless asked for, as in Gmail; the Trash as the
/// waiting gestures leave it.
fn bins_out(query: &Query, known: &Known) -> Option<String> {
    let mailboxes = &known.mailboxes;
    let (trashing, spamming) = (&known.waiting.trash, &known.waiting.spam);
    if asks_for_bins(query)
        || (mailboxes.trash.is_empty()
            && mailboxes.spam.is_empty()
            && trashing.is_empty()
            && spamming.is_empty())
    {
        return None;
    }
    let trash = view(trashing, located(&mailboxes.trash));
    let spam = view(spamming, located(&mailboxes.spam));
    Some(format!("NOT (({trash}) OR ({spam}))"))
}

pub(crate) fn run(
    db: &Connection,
    query: &Query,
    audience: &Audience,
    limit: u32,
    cursor: Option<Cursor>,
) -> Result<Results, StoreError> {
    let apart = match audience.filter() {
        Filter::Everything => None,
        Filter::Apart { mask, senders } => Some((mask, senders)),
        // Refused before it gets here, in words; here, nothing is found.
        Filter::Closed => return Ok(Results::default()),
    };
    let limit = limit.clamp(1, MAX_PAGE) as usize;
    let snapshot = match cursor {
        Some(c) => c.snapshot,
        None => snapshot_now(db)?,
    };
    let Built { mut ctes, bind } = build(db, query, apart, snapshot)?;
    // One max() per group: the bare `id` is then the newest message's; `a`
    // is the same on every message of a conversation.
    let state = if apart.is_some() { ", a" } else { "" };
    ctes.push(format!(
        "groups AS (SELECT c, max(d) AS newest, id, count(*) AS matching{state}
                    FROM matched GROUP BY c)"
    ));
    let set_apart = match apart {
        None => "0".to_owned(),
        Some((mask, senders)) => {
            let mut expression = format!("(a & {}) <> 0", counted(mask));
            if senders.iter().any(|s| !s.trim().is_empty()) {
                expression.push_str(" OR c IN by_senders");
            }
            expression
        }
    };
    let sql = format!(
        "WITH {} SELECT c, newest, id, matching,
             CAST(strftime('%Y', newest, 'unixepoch', 'localtime') AS INTEGER), {set_apart}
         FROM groups",
        ctes.join(", ")
    );
    let mut statement = db
        .prepare(&sql)
        .map_err(StoreError::sqlite("preparing a search"))?;
    let mut groups: Vec<Group> = statement
        .query_map(params_from_iter(&bind), |r| {
            Ok(Group {
                key: r.get(0)?,
                newest: r.get(1)?,
                id: r.get(2)?,
                matching: r.get::<_, i64>(3)? as u64,
                year: r.get(4)?,
                set_apart: r.get(5)?,
            })
        })
        .and_then(|rows| rows.collect())
        .map_err(StoreError::sqlite("searching"))?;
    drop(statement);

    let mut results = Results {
        snapshot,
        conversations: groups.len() as u64,
        messages: groups.iter().map(|g| g.matching).sum(),
        ..Results::default()
    };
    let mut years = BTreeMap::new();
    for g in &groups {
        *years.entry(g.year).or_insert(0u64) += 1;
    }
    results.years = years.into_iter().rev().collect();

    groups.sort_unstable_by_key(|g| std::cmp::Reverse((g.newest, g.key)));
    let start = match cursor {
        Some(c) => groups.partition_point(|g| (g.newest, g.key) >= (c.newest, c.conversation)),
        None => 0,
    };
    let rest = groups.get(start..).unwrap_or_default();
    let shown = rest.get(..limit).unwrap_or(rest);
    if rest.len() > shown.len()
        && let Some(last) = shown.last()
    {
        results.next = Some(Cursor {
            snapshot,
            newest: last.newest,
            conversation: last.key,
        });
    }
    let mut details = db
        .prepare_cached(
            "SELECT m.subject, m.snippet, m.sender, m.state, m.content = 'headers',
                    CASE WHEN m.thread IS NULL THEN 1
                         ELSE (SELECT count(*) FROM messages x
                               WHERE x.thread = m.thread AND x.id <= ?2 AND x.draft = 0)
                    END
             FROM messages m WHERE m.id = ?1",
        )
        .map_err(StoreError::sqlite("reading a result"))?;
    for g in shown {
        let row = details
            .query_row(params![g.id, snapshot], |r| {
                Ok((
                    r.get::<_, String>(0)?,
                    r.get::<_, Option<String>>(1)?,
                    r.get::<_, String>(2)?,
                    r.get::<_, String>(3)?,
                    r.get::<_, bool>(4)?,
                    r.get::<_, i64>(5)?,
                ))
            })
            .optional()
            .map_err(StoreError::sqlite("reading a result"))?;
        let Some((subject, snippet, sender, state, headers_only, messages)) = row else {
            continue;
        };
        results.page.push(Conversation {
            id: ConversationId::from_key(g.key),
            newest: LocalId(g.id),
            date: g.newest,
            messages: messages as u64,
            matching: g.matching,
            set_apart: g.set_apart,
            subject: (!g.set_apart).then_some(subject),
            snippet: snippet.filter(|_| !g.set_apart),
            sender,
            state: MessageState::parse(&state).unwrap_or(MessageState::Present),
            headers_only,
        });
    }
    Ok(results)
}

/// Which of the conversations `keys` are set apart for `audience`: none
/// for the user, all of them for an account closed to agents.
pub(crate) fn apart_among(
    db: &Connection,
    audience: &Audience,
    keys: &[i64],
) -> Result<std::collections::HashSet<i64>, StoreError> {
    let (mask, senders) = match audience.filter() {
        Filter::Everything => return Ok(Default::default()),
        Filter::Closed => return Ok(keys.iter().copied().collect()),
        Filter::Apart { mask, senders } => (mask, senders),
    };
    if keys.is_empty() {
        return Ok(Default::default());
    }
    let mut bind = Bind::default();
    let cte = apart_cte(mask, senders, &mut bind);
    let sql = format!(
        "WITH {cte} SELECT c FROM apart WHERE c IN ({})",
        ids(keys.iter().copied())
    );
    let mut statement = db
        .prepare(&sql)
        .map_err(StoreError::sqlite("preparing what is set apart"))?;
    statement
        .query_map(params_from_iter(&bind.0), |r| r.get(0))
        .and_then(|rows| rows.collect())
        .map_err(StoreError::sqlite("reading what is set apart"))
}
