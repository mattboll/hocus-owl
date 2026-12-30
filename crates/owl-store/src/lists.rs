//! The window's lists (window-reading.md, section 5): the inbox, Sent, All
//! Mail and what is set apart for agents, newest first. A list comes in two
//! steps, as the window virtualises it: its entries first, a few bytes each
//! (a conversation, its newest date, whether a chip shows; or a fold), then
//! the rows on screen, a page at a time ([`rows`]).
//!
//! **Folds** (S8) are generic: in the inbox, automated mail of one source
//! (owl-facts' `fold_source`: the `List-Id`, else the sender's address)
//! folds into one entry, at its newest mail, once two conversations or
//! more share it; one alone stays a row. A conversation with an important
//! mail is never folded: a marked automated mail leaves its fold. A fold lists every mail of its conversations.
//!
//! What the user sees: no audience but theirs; the inbox and the read flag
//! as the user sees them (a gesture not sent yet counts).

use std::collections::{HashMap, HashSet};

use owl_query::{Part, Place, Query, State, Term};
use owl_types::{ConversationId, LocalId};
use rusqlite::types::Value;
use rusqlite::{Connection, OptionalExtension, params, params_from_iter};

use crate::apart_list::ApartReason;
use crate::error::StoreError;
use crate::important::Mark;
use crate::inbox::InboxUnread;
use crate::journal::{
    Pending, Refused, Waiting, back_by_key, later_by_key, not_done, refused_conversations,
    views_and_refused,
};
use crate::query::{Bind, Built, build, counted, fts_term, senders_sets, snapshot_now};
use crate::read::MessageState;
use crate::reading::members;
use crate::store::AttachmentId;

/// A list of the window's.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub enum List {
    /// `\Inbox`, or INBOX: folded.
    Inbox,
    /// `\Sent`.
    Sent,
    /// Everything but the trash and spam.
    AllMail,
    /// What agents do not read ("Pas pour les agents").
    SetApart,
    /// Set aside until a time ("Plus tard", triage.md section 8): soonest
    /// first, each entry's date its due time.
    Later,
    /// `\Junk` (spam.md, section 3): no folds.
    Spam,
    /// `\Trash` (triage.md, section 11), and what a gesture of the
    /// user's waits to move there: no folds.
    Trash,
}

/// What agents may not read of an account where they read all but what
/// is set apart: the toggles the account counts (`messages.apart`'s bits)
/// and its senders (addresses, or `@domain`).
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct AgentsApart {
    pub mask: u8,
    pub senders: Vec<String>,
}

/// An entry of a list, newest first.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct Entry {
    /// Its newest mail's INTERNALDATE, seconds since the epoch; in the
    /// inbox, when it came back there, if later (section 8's "revenu").
    pub date: i64,
    pub kind: EntryKind,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum EntryKind {
    Conversation {
        id: ConversationId,
        /// Its newest message in the list: the row shows it.
        newest: LocalId,
        /// A third line shows: set apart for agents, or gone from the
        /// server and kept here. Its row is taller.
        chips: bool,
        /// Kept at the top of the inbox (Non lu, S14) until opened or
        /// archived: listed first, under today.
        on_top: bool,
    },
    /// The listing's `folds[n]`.
    Fold(usize),
}

/// Automated mail of one source, folded.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Fold {
    /// As owl-facts keeps it: the `List-Id`'s id, else the address.
    pub source: String,
    /// As the headers name it: the `List-Id`'s phrase, else the sender's
    /// name, else the address.
    pub title: String,
    /// The newest mail's subject: the line under the title.
    pub subject: String,
    pub date: i64,
    /// Every mail, newest first.
    pub mails: Vec<FoldMail>,
    /// The labels agents put on its mails, still there, and how many
    /// mails carry each, most first (triage.md, section 7): in the
    /// agents' own words; none set by the user or the server.
    pub labels: Vec<(String, u64)>,
    /// One of its conversations has unread mail in the inbox: its head
    /// is lit as an unread row (opening.md, section 6.4.2).
    pub unread: bool,
    /// Its newest mail's way to unsubscribe, and when its source was left
    /// (gmail-misses.md section 1.2).
    pub unsubscribe: crate::UnsubscribeShown,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct FoldMail {
    pub message: LocalId,
    pub conversation: ConversationId,
    pub date: i64,
}

/// A list's entries.
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct Listing {
    /// The newest message it could see.
    pub snapshot: i64,
    pub entries: Vec<Entry>,
    pub folds: Vec<Fold>,
    /// Plus tard's: the root of its labels (`Plus tard`, `Later`), as the
    /// phone shows them.
    pub later_root: Option<String>,
}

/// What a row shows of a conversation by one of its messages.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct RowRead {
    pub conversation: ConversationId,
    pub message: LocalId,
    /// The sender as lists show it.
    pub who: String,
    /// The first `To`'s name, else its address: Sent's rows.
    pub to: Option<String>,
    /// A program or a list sent it: a square avatar.
    pub automated: bool,
    /// The conversation's messages.
    pub messages: u64,
    pub subject: String,
    /// `None` until it is written (a message here by its headers only).
    pub snippet: Option<String>,
    pub headers_only: bool,
    /// The `Date` header's, else INTERNALDATE (SYNC-90).
    pub date: i64,
    /// One of the conversation's messages is unread, as the user sees
    /// it: of those on this row's side of the Trash and of Spam
    /// ([`RowRead::trashed`], [`RowRead::spam`]).
    pub unread: bool,
    /// One of them is important: a person wrote to the user directly, or
    /// the mark is on and it is not suspect ([`crate::Important`]).
    pub important: bool,
    /// Gone from the server, kept here (SYNC-01).
    pub gone: bool,
    /// Both checks failed (choice 8).
    pub suspect: bool,
    /// Why agents do not read it; empty when they do (or when the account
    /// gives them nothing to read apart).
    pub apart: Vec<ApartReason>,
    /// One of its messages is in the inbox, as the user sees it: its row
    /// offers "Ranger", else "Remettre dans la boîte". Never one
    /// in the Trash or in Spam.
    pub inbox: bool,
    /// Where its gestures not done are (triage.md, section 4): refused
    /// first, then waiting (the row's clock), then on their way.
    pub pending: Option<Pending>,
    /// The record the server refused that its row shows, while it does.
    pub refused: Option<Refused>,
    /// Set aside: when it comes back (triage.md, section 8).
    pub later: Option<i64>,
    /// Back in the inbox, until opened or archived.
    pub back: Option<Back>,
    /// The message this row shows is in the Trash: its row offers
    /// "Remettre" (section 11). A conversation half in the Trash says so
    /// where a mail in the Trash shows it (Corbeille, `in:trash`), and
    /// nowhere else: there, its row is its other mail's.
    pub trashed: bool,
    /// The message this row shows is in Spam: its row offers "Pas un
    /// spam" (spam.md, section 3). A conversation half in Spam says so in
    /// Spam and `in:spam` only, as one half in the Trash does.
    pub spam: bool,
    /// A plain row of automated mail: its way to unsubscribe, when offered
    /// (gmail-misses.md section 1.2).
    pub unsubscribe: Option<owl_facts::Unsubscribe>,
}

/// A conversation back in the inbox, as its row says it (triage.md,
/// section 8): "revenu", "revenu en retard", "de retour dans la boîte".
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct Back {
    /// When it came back, seconds since the epoch.
    pub at: i64,
    /// When it was due: "prévu 9:00"; none when put back elsewhere.
    pub planned: Option<i64>,
    /// hocus-owl missed its time (off or asleep).
    pub late: bool,
    /// Put back elsewhere, hocus-owl holding no record on it (S15).
    pub elsewhere: bool,
}

impl Back {
    fn of(marks: &crate::journal::Marks) -> Option<Back> {
        Some(Back {
            at: marks.back_at?,
            planned: marks.back_planned,
            late: marks.back_late,
            elsewhere: marks.back_elsewhere,
        })
    }
}

fn query_of(list: List) -> Query {
    let place = |place| Part {
        span: 0..0,
        negated: false,
        operator: None,
        value: String::new(),
        term: Term::In(place),
    };
    Query::all(match list {
        List::Inbox => vec![place(Place::Inbox)],
        List::Sent => vec![place(Place::Sent)],
        List::Spam => vec![place(Place::Spam)],
        List::Trash => vec![place(Place::Trash)],
        List::AllMail | List::SetApart | List::Later => Vec::new(),
    })
}

/// The SQL saying a conversation `key` (its newest message `m`) is set
/// apart, its `by_senders` CTE pushed when the account names senders.
fn apart_sql(
    apart: Option<&AgentsApart>,
    key: &str,
    ctes: &mut Vec<String>,
    bind: &mut Bind,
) -> String {
    let Some(apart) = apart else {
        return "0".to_owned();
    };
    let mut sql = format!("(m.conversation_apart & {}) <> 0", counted(apart.mask));
    let sets = senders_sets(&apart.senders, bind);
    if !sets.is_empty() {
        ctes.push(format!("by_senders(c) AS ({})", sets.join(" UNION ")));
        sql.push_str(&format!(" OR {key} IN by_senders"));
    }
    sql
}

/// When conversations came back to the inbox, by key: the local marks
/// name them by their stable identity (Gmail's conversation id, else a
/// Message-ID of theirs).
const BACK: &str = "back (c, at) AS MATERIALIZED (
    SELECT coalesce(m.thread, -m.id), k.back_at FROM conversation_marks k
    JOIN messages m ON m.gm_thrid = k.gm_thrid WHERE k.back_at IS NOT NULL
    UNION ALL
    SELECT coalesce(m.thread, -m.id), k.back_at FROM conversation_marks k
    JOIN messages m ON m.message_id = k.root WHERE k.back_at IS NOT NULL)";

/// The conversations kept at the top of the inbox (Non lu, S14), by key,
/// since when.
const ON_TOP: &str = "on_top (c, since) AS MATERIALIZED (
    SELECT coalesce(m.thread, -m.id), k.on_top_since FROM conversation_marks k
    JOIN messages m ON m.gm_thrid = k.gm_thrid WHERE k.on_top_since IS NOT NULL
    UNION ALL
    SELECT coalesce(m.thread, -m.id), k.on_top_since FROM conversation_marks k
    JOIN messages m ON m.message_id = k.root WHERE k.on_top_since IS NOT NULL)";

/// One conversation of a list, before folding.
struct Group {
    key: i64,
    /// Kept at the top since: before every other, newest mark first.
    on_top: Option<i64>,
    date: i64,
    newest: i64,
    source: Option<String>,
    gone: bool,
    apart: bool,
    important: bool,
}

pub(crate) fn listing(
    db: &Connection,
    list: List,
    apart: Option<&AgentsApart>,
) -> Result<Listing, StoreError> {
    if list == List::Later {
        return later_listing(db);
    }
    let snapshot = snapshot_now(db)?;
    if list == List::SetApart && apart.is_none() {
        return Ok(Listing {
            snapshot,
            ..Listing::default()
        });
    }
    let Built { mut ctes, bind } = build(db, &query_of(list), None, snapshot)?;
    let mut bind = Bind(bind);
    let set_apart = apart_sql(apart, "g.c", &mut ctes, &mut bind);
    // One max() a group: the bare `id` is then the newest message's.
    ctes.push("groups AS (SELECT c, max(d) AS d, id FROM matched GROUP BY c)".to_owned());
    // Back in the inbox (from Plus tard, or elsewhere: S12, S15): at the
    // time it came back, until opened or archived. Kept at the top (Non
    // lu, S14): above everything, until opened or archived.
    let (back, on_top) = if list == List::Inbox {
        ctes.push(BACK.to_owned());
        ctes.push(ON_TOP.to_owned());
        (
            "max(g.d, coalesce((SELECT max(at) FROM back WHERE back.c = g.c), g.d))",
            "(SELECT max(since) FROM on_top WHERE on_top.c = g.c)",
        )
    } else {
        ("g.d", "NULL")
    };
    let only = if list == List::SetApart {
        format!("WHERE {set_apart}")
    } else {
        String::new()
    };
    // Only a foldable conversation asks whether it is important.
    let folding = list == List::Inbox;
    let source = if folding { "m.fold_source" } else { "NULL" };
    let important = Mark::read(db)?.conversation("g.c");
    let sql = format!(
        "WITH {} SELECT g.c, {back}, g.id, {source}, m.state = 'deleted_on_server', {set_apart},
                 CASE WHEN {source} IS NULL THEN 0 ELSE {important} END, {on_top}
         FROM groups g JOIN messages m ON m.id = g.id {only}",
        ctes.join(", ")
    );
    let err = StoreError::sqlite("listing");
    let mut groups: Vec<Group> = db
        .prepare(&sql)
        .and_then(|mut s| {
            s.query_map(params_from_iter(&bind.0), |r| {
                Ok(Group {
                    key: r.get(0)?,
                    date: r.get(1)?,
                    newest: r.get(2)?,
                    source: r.get(3)?,
                    gone: r.get(4)?,
                    apart: r.get(5)?,
                    important: r.get(6)?,
                    on_top: r.get(7)?,
                })
            })?
            .collect()
        })
        .map_err(err)?;
    groups.sort_unstable_by_key(|g| std::cmp::Reverse((g.on_top, g.date, g.key)));

    // Sources shared by two conversations or more fold; their order is
    // their newest conversation's. One kept at the top stays a row there.
    let mut by_source: HashMap<&str, Vec<i64>> = HashMap::new();
    for g in &groups {
        if let Some(source) = g
            .source
            .as_deref()
            .filter(|_| !g.important && g.on_top.is_none())
        {
            by_source.entry(source).or_default().push(g.key);
        }
    }
    by_source.retain(|_, keys| keys.len() >= 2);
    let folded: HashMap<i64, String> = by_source
        .iter()
        .flat_map(|(source, keys)| keys.iter().map(|k| (*k, (*source).to_owned())))
        .collect();
    let mails = if folded.is_empty() {
        HashMap::new()
    } else {
        fold_mails(db, &ctes, &bind.0, folded.keys().copied())?
    };

    let unread = if folded.is_empty() {
        HashSet::new()
    } else {
        crate::inbox::inbox_unread_conversations(db, snapshot)?
    };
    let refused = refused_conversations(db)?;
    let marked = marked_conversations(db)?;
    let mut listing = Listing {
        snapshot,
        ..Listing::default()
    };
    let mut fold_at: HashMap<String, usize> = HashMap::new();
    for g in &groups {
        let Some(source) = folded.get(&g.key) else {
            listing.entries.push(Entry {
                date: g.date,
                kind: EntryKind::Conversation {
                    id: ConversationId::from_key(g.key),
                    newest: LocalId(g.newest),
                    chips: g.apart || g.gone || refused.contains(&g.key) || marked.contains(&g.key),
                    on_top: g.on_top.is_some(),
                },
            });
            continue;
        };
        let at = match fold_at.get(source) {
            Some(at) => *at,
            None => {
                let at = listing.folds.len();
                fold_at.insert(source.clone(), at);
                listing.folds.push(Fold {
                    source: source.clone(),
                    title: String::new(),
                    subject: String::new(),
                    date: g.date,
                    mails: Vec::new(),
                    labels: Vec::new(),
                    unread: false,
                    unsubscribe: crate::UnsubscribeShown::default(),
                });
                listing.entries.push(Entry {
                    date: g.date,
                    kind: EntryKind::Fold(at),
                });
                at
            }
        };
        // `at` is a fold this loop pushed, its index kept by its source.
        if let Some(fold) = listing.folds.get_mut(at) {
            fold.mails
                .extend(mails.get(&g.key).into_iter().flatten().copied());
            fold.unread |= unread.contains(&g.key);
        }
    }
    let waiting = if listing.folds.is_empty() {
        Waiting::default()
    } else {
        Waiting::read(db)?
    };
    for fold in &mut listing.folds {
        fold.mails
            .sort_unstable_by_key(|m| std::cmp::Reverse((m.date, m.message.0)));
        fold.labels = agents_labels(db, &fold.mails, &waiting)?;
        if let Some(newest) = fold.mails.first() {
            let (title, subject) = title_of(db, newest.message)?;
            fold.title = title.unwrap_or_else(|| fold.source.clone());
            fold.subject = subject;
            fold.unsubscribe = crate::unsubscribe::shown(db, newest.message)?;
        }
    }
    Ok(listing)
}

/// A search's list (window-reading.md, section 7): its conversations by
/// their newest matching message, newest first, never folded; a row's
/// third line also says when a word was found only in an attachment's
/// text. The user's audience: everything matches.
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct Searched {
    /// The newest message it could see.
    pub snapshot: i64,
    /// The matching messages, exact.
    pub messages: u64,
    pub entries: Vec<Entry>,
}

pub(crate) fn searched(
    db: &Connection,
    query: &Query,
    apart: Option<&AgentsApart>,
) -> Result<Searched, StoreError> {
    let snapshot = snapshot_now(db)?;
    let Built { mut ctes, bind } = build(db, query, None, snapshot)?;
    let mut bind = Bind(bind);
    let set_apart = apart_sql(apart, "g.c", &mut ctes, &mut bind);
    // A word the message's own text lacks matched in an attachment's.
    let elsewhere: Vec<String> = text_terms(query)
        .map(|term| {
            format!(
                "m.id NOT IN (SELECT rowid FROM fts_messages WHERE fts_messages MATCH {})",
                bind.add(term)
            )
        })
        .collect();
    let in_attachments = if elsewhere.is_empty() {
        "0".to_owned()
    } else {
        elsewhere.join(" OR ")
    };
    ctes.push(
        "groups AS (SELECT c, max(d) AS d, id, count(*) AS n FROM matched GROUP BY c)".to_owned(),
    );
    let sql = format!(
        "WITH {} SELECT g.c, g.d, g.id, g.n,
                 m.state = 'deleted_on_server' OR ({set_apart}) OR ({in_attachments})
         FROM groups g JOIN messages m ON m.id = g.id",
        ctes.join(", ")
    );
    let mut groups: Vec<(i64, i64, i64, i64, bool)> = db
        .prepare(&sql)
        .and_then(|mut s| {
            s.query_map(params_from_iter(&bind.0), |r| {
                Ok((r.get(0)?, r.get(1)?, r.get(2)?, r.get(3)?, r.get(4)?))
            })?
            .collect()
        })
        .map_err(StoreError::sqlite("searching for the window"))?;
    groups.sort_unstable_by_key(|(key, date, ..)| std::cmp::Reverse((*date, *key)));
    let refused = refused_conversations(db)?;
    let marked = marked_conversations(db)?;
    Ok(Searched {
        snapshot,
        messages: groups.iter().map(|g| g.3 as u64).sum(),
        entries: groups
            .into_iter()
            .map(|(key, date, newest, _, chips)| Entry {
                date,
                kind: EntryKind::Conversation {
                    id: ConversationId::from_key(key),
                    newest: LocalId(newest),
                    chips: chips || refused.contains(&key) || marked.contains(&key),
                    on_top: false,
                },
            })
            .collect(),
    })
}

/// The FTS5 terms of a query's words, phrases and prefixes that must
/// match: those searched in attachments' text too.
fn text_terms(query: &Query) -> impl Iterator<Item = String> + '_ {
    query.wanted().into_iter().filter_map(|p| match &p.term {
        Term::Text(text) => fts_term(text),
        _ => None,
    })
}

/// Where a search's word was found when a message's own text lacks it:
/// an attachment's extracted text ("trouvé dans le texte de…").
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct FoundIn {
    pub message: LocalId,
    pub attachment: AttachmentId,
    /// The attachment's name, when it has one.
    pub name: Option<String>,
    pub mime_type: String,
}

/// For each of `messages`, the first attachment whose text holds a word of
/// `query` that the message's own text does not; none for a message whose
/// text holds them all.
pub(crate) fn found_in(
    db: &Connection,
    query: &Query,
    messages: &[LocalId],
) -> Result<Vec<FoundIn>, StoreError> {
    let terms: Vec<String> = text_terms(query).collect();
    if terms.is_empty() {
        return Ok(Vec::new());
    }
    let err = || StoreError::sqlite("finding where a search's words are");
    let mut own = db
        .prepare_cached("SELECT 1 FROM fts_messages WHERE fts_messages MATCH ?1 AND rowid = ?2")
        .map_err(err())?;
    let mut attached = db
        .prepare_cached(
            "SELECT 1 FROM fts_attachments WHERE fts_attachments MATCH ?1 AND rowid = ?2",
        )
        .map_err(err())?;
    let mut attachments = db
        .prepare_cached("SELECT id, name, type FROM attachments WHERE message = ?1 ORDER BY id")
        .map_err(err())?;
    let mut found = Vec::new();
    for message in messages {
        let lacking: Vec<&String> = terms
            .iter()
            .map(|term| Ok((term, own.exists(params![term, message.0])?)))
            .collect::<Result<Vec<_>, rusqlite::Error>>()
            .map_err(err())?
            .into_iter()
            .filter_map(|(term, holds)| (!holds).then_some(term))
            .collect();
        if lacking.is_empty() {
            continue;
        }
        let candidates: Vec<(i64, Option<String>, String)> = attachments
            .query_map(params![message.0], |r| {
                Ok((r.get(0)?, r.get(1)?, r.get(2)?))
            })
            .and_then(|rows| rows.collect())
            .map_err(err())?;
        'attachments: for (id, name, mime_type) in candidates {
            for term in &lacking {
                if attached.exists(params![term, id]).map_err(err())? {
                    found.push(FoundIn {
                        message: *message,
                        attachment: AttachmentId(id),
                        name,
                        mime_type,
                    });
                    break 'attachments;
                }
            }
        }
    }
    Ok(found)
}

/// What the sidebar counts of an account (window-reading.md, section 4):
/// the inbox's unread conversations (and the important ones), the
/// conversations of All Mail, and those set apart for agents when they
/// read all but that.
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq)]
pub struct Places {
    pub inbox: InboxUnread,
    pub all_mail: u64,
    pub set_apart: u64,
    /// The gestures not done yet, waiting here to be sent.
    pub waiting: u64,
    /// The conversations set aside ("Plus tard").
    pub later: u64,
    /// The server moves with UIDPLUS, or has not said otherwise yet:
    /// Ranger, Plus tard and Corbeille may be offered (triage.md, section
    /// 12, choice 7).
    pub moves: bool,
    /// A `\Trash` mailbox is known: Corbeille may be offered.
    pub trash: bool,
    /// A `\Junk` mailbox is known and the server moves with UIDPLUS: the
    /// Spam entry and its two gestures (spam.md, section 1).
    pub junk: bool,
    /// The unread conversations in Spam.
    pub spam: u64,
}

/// The sidebar's counts: the lists' own queries, counted by conversation,
/// so a place and its list never disagree.
pub(crate) fn places(db: &Connection, apart: Option<&AgentsApart>) -> Result<Places, StoreError> {
    let inbox = crate::inbox::inbox_unread(db)?;
    let snapshot = snapshot_now(db)?;
    let Built { mut ctes, bind } = build(db, &query_of(List::AllMail), None, snapshot)?;
    let mut bind = Bind(bind);
    let set_apart = apart_sql(apart, "g.c", &mut ctes, &mut bind);
    ctes.push("groups AS (SELECT c, max(d) AS d, id FROM matched GROUP BY c)".to_owned());
    let sql = format!(
        "WITH {} SELECT count(*), coalesce(sum(CASE WHEN {set_apart} THEN 1 ELSE 0 END), 0)
         FROM groups g JOIN messages m ON m.id = g.id",
        ctes.join(", ")
    );
    let (all_mail, set_apart): (i64, i64) = db
        .query_row(&sql, params_from_iter(&bind.0), |r| {
            Ok((r.get(0)?, r.get(1)?))
        })
        .map_err(StoreError::sqlite("counting the places"))?;
    Ok(Places {
        inbox,
        all_mail: all_mail as u64,
        set_apart: set_apart as u64,
        waiting: not_done(db)?,
        later: later_listing(db)?.entries.len() as u64,
        moves: server_moves(db)?,
        trash: crate::journal::has_trash(db)?,
        junk: crate::journal::has_junk(db)?,
        spam: spam_unread(db, snapshot)?,
    })
}

/// The unread conversations in Spam, as its list shows them.
fn spam_unread(db: &Connection, snapshot: i64) -> Result<u64, StoreError> {
    let query = Query::all(vec![
        Part {
            span: 0..0,
            negated: false,
            operator: None,
            value: String::new(),
            term: Term::In(Place::Spam),
        },
        Part {
            span: 0..0,
            negated: false,
            operator: None,
            value: String::new(),
            term: Term::Is(State::Unread),
        },
    ]);
    let Built { mut ctes, bind } = build(db, &query, None, snapshot)?;
    ctes.push("groups AS (SELECT c FROM matched GROUP BY c)".to_owned());
    let sql = format!("WITH {} SELECT count(*) FROM groups", ctes.join(", "));
    let n: i64 = db
        .query_row(&sql, params_from_iter(&bind), |r| r.get(0))
        .map_err(StoreError::sqlite("counting Spam"))?;
    Ok(n as u64)
}

/// Whether the server moves with UIDPLUS: unknown until it was seen
/// (Gmail and most servers do), refused only once it said it does not.
pub(crate) fn server_moves(db: &Connection) -> Result<bool, StoreError> {
    let uidplus: Option<bool> = db
        .query_row("SELECT server_uidplus FROM meta WHERE id = 1", [], |r| {
            r.get(0)
        })
        .map_err(StoreError::sqlite("reading the server's capabilities"))?;
    Ok(uidplus != Some(false))
}

/// The mails the list matches of each of `keys`' conversations.
fn fold_mails(
    db: &Connection,
    ctes: &[String],
    bind: &[Value],
    keys: impl Iterator<Item = i64>,
) -> Result<HashMap<i64, Vec<FoldMail>>, StoreError> {
    let keys: Vec<String> = keys.map(|k| k.to_string()).collect();
    let sql = format!(
        "WITH {} SELECT id, c, d FROM matched WHERE c IN ({})",
        ctes.join(", "),
        keys.join(",")
    );
    let rows: Vec<(i64, i64, i64)> = db
        .prepare(&sql)
        .and_then(|mut s| {
            s.query_map(params_from_iter(bind), |r| {
                Ok((r.get(0)?, r.get(1)?, r.get(2)?))
            })?
            .collect()
        })
        .map_err(StoreError::sqlite("listing a fold's mails"))?;
    let mut mails: HashMap<i64, Vec<FoldMail>> = HashMap::new();
    for (id, c, d) in rows {
        mails.entry(c).or_default().push(FoldMail {
            message: LocalId(id),
            conversation: ConversationId::from_key(c),
            date: d,
        });
    }
    Ok(mails)
}

/// The conversations whose row shows a third line: set aside or back in
/// the inbox (Plus tard), or holding a draft ("brouillon en cours").
fn marked_conversations(db: &Connection) -> Result<HashSet<i64>, StoreError> {
    let mut keys: HashSet<i64> = later_by_key(db)?.into_iter().map(|(k, ..)| k).collect();
    keys.extend(back_by_key(db)?.into_keys());
    keys.extend(crate::drafts::drafted_conversations(db)?);
    Ok(keys)
}

/// "Plus tard": the conversations set aside that All Mail holds, soonest
/// first, never folded; an entry's date is when it comes back.
fn later_listing(db: &Connection) -> Result<Listing, StoreError> {
    let snapshot = snapshot_now(db)?;
    let later = later_by_key(db)?;
    if later.is_empty() {
        return Ok(Listing {
            snapshot,
            ..Listing::default()
        });
    }
    let Built { mut ctes, bind } = build(db, &query_of(List::AllMail), None, snapshot)?;
    ctes.push("groups AS (SELECT c, max(d) AS d, id FROM matched GROUP BY c)".to_owned());
    let keys: Vec<String> = later.iter().map(|(k, ..)| k.to_string()).collect();
    let sql = format!(
        "WITH {} SELECT g.c, g.id FROM groups g WHERE g.c IN ({})",
        ctes.join(", "),
        keys.join(",")
    );
    let newest: HashMap<i64, i64> = db
        .prepare(&sql)
        .and_then(|mut s| {
            s.query_map(params_from_iter(&bind), |r| Ok((r.get(0)?, r.get(1)?)))?
                .collect()
        })
        .map_err(StoreError::sqlite("listing Plus tard"))?;
    let later_root = later
        .iter()
        .find_map(|(_, _, label)| owl_types::later_root(label).map(str::to_owned));
    let entries = later
        .into_iter()
        .filter_map(|(key, due, _)| {
            Some(Entry {
                date: due,
                kind: EntryKind::Conversation {
                    id: ConversationId::from_key(key),
                    newest: LocalId(*newest.get(&key)?),
                    // Its chip says when it comes back.
                    chips: true,
                    on_top: false,
                },
            })
        })
        .collect();
    Ok(Listing {
        snapshot,
        entries,
        folds: Vec::new(),
        later_root,
    })
}

/// The labels agents put on `mails` that are still there, by how many
/// mails carry each, most first: an agent's `add_label` record not
/// undone, the label on the mail as the user sees it.
fn agents_labels(
    db: &Connection,
    mails: &[FoldMail],
    waiting: &Waiting,
) -> Result<Vec<(String, u64)>, StoreError> {
    if mails.is_empty() {
        return Ok(Vec::new());
    }
    let ids: Vec<String> = mails.iter().map(|m| m.message.0.to_string()).collect();
    let sql = format!(
        "SELECT DISTINCT json_extract(j.args, '$.label'), t.message,
                EXISTS (SELECT 1 FROM labels l
                        WHERE l.message = t.message
                          AND l.label = json_extract(j.args, '$.label'))
         FROM journal j JOIN journal_targets t ON t.record = j.id
         WHERE j.kind = 'add_label' AND j.actor LIKE 'agent:%'
           AND j.state NOT IN ('cancelled', 'undone', 'refused')
           AND t.state IN ('waiting', 'done')
           AND json_extract(j.args, '$.label') IS NOT NULL
           AND t.message IN ({})",
        ids.join(",")
    );
    let found: Vec<(String, i64, bool)> = db
        .prepare(&sql)
        .and_then(|mut s| {
            s.query_map([], |r| Ok((r.get(0)?, r.get(1)?, r.get(2)?)))?
                .collect()
        })
        .map_err(StoreError::sqlite("counting the agents' labels"))?;
    let mut counts: HashMap<String, HashSet<i64>> = HashMap::new();
    for (label, message, on_server) in found {
        // A gesture not sent yet counts as the user sees it.
        let on = waiting
            .labels
            .get(&LocalId(message))
            .and_then(|labels| labels.iter().rev().find(|(name, _)| *name == label))
            .map_or(on_server, |(_, on)| *on);
        if on {
            counts.entry(label).or_default().insert(message);
        }
    }
    let mut out: Vec<(String, u64)> = counts
        .into_iter()
        .map(|(label, mails)| (label, mails.len() as u64))
        .collect();
    out.sort_unstable_by(|a, b| b.1.cmp(&a.1).then_with(|| a.0.cmp(&b.0)));
    Ok(out)
}

fn title_of(db: &Connection, id: LocalId) -> Result<(Option<String>, String), StoreError> {
    db.prepare_cached("SELECT fold_title, subject FROM messages WHERE id = ?1")
        .and_then(|mut s| s.query_row(params![id.0], |r| Ok((r.get(0)?, r.get(1)?))))
        .map_err(StoreError::sqlite("reading a fold's title"))
}

/// The rows of `asked` (a conversation and the message it shows), in that
/// order; one gone since is left out.
pub(crate) fn rows(
    db: &Connection,
    asked: &[(ConversationId, LocalId)],
    apart: Option<&AgentsApart>,
) -> Result<Vec<RowRead>, StoreError> {
    let err = StoreError::sqlite;
    let conversations: Vec<ConversationId> = {
        let mut seen = HashSet::new();
        asked
            .iter()
            .map(|(c, _)| *c)
            .filter(|c| seen.insert(*c))
            .collect()
    };
    // Read and unread as the user sees them, the waiting gestures read
    // once.
    let mut members_of = HashMap::with_capacity(conversations.len());
    for c in &conversations {
        members_of.insert(*c, members(db, *c)?);
    }
    let all: Vec<LocalId> = members_of.values().flatten().copied().collect();
    let (views, refused_of) = views_and_refused(db, &all)?;
    let by_sender = match apart {
        Some(apart) if !conversations.is_empty() => by_sender(db, apart, &conversations)?,
        _ => HashSet::new(),
    };
    let important = Mark::read(db)?.conversation("coalesce(m.thread, -m.id)");
    let later: HashMap<i64, i64> = later_by_key(db)?
        .into_iter()
        .map(|(key, due, _)| (key, due))
        .collect();
    let back = back_by_key(db)?;
    let mut statement = db
        .prepare(&format!(
            "SELECT m.sender, m.automated, m.subject, m.snippet, m.content = 'headers',
                    coalesce(m.date, m.internal_date), m.state, m.auth, m.deceptive_links,
                    m.conversation_apart, {important},
                    (SELECT coalesce(a.name, a.address) FROM addresses a
                     WHERE a.message = m.id AND a.role = 'to' ORDER BY a.rowid LIMIT 1)
             FROM messages m WHERE m.id = ?1"
        ))
        .map_err(err("reading a row"))?;
    let mut out = Vec::with_capacity(asked.len());
    for (conversation, message) in asked {
        type Fields = (
            String,
            bool,
            String,
            Option<String>,
            bool,
            i64,
            String,
            Option<String>,
            String,
            u8,
            bool,
            Option<String>,
        );
        let row: Option<Fields> = statement
            .query_row(params![message.0], |r| {
                Ok((
                    r.get(0)?,
                    r.get(1)?,
                    r.get(2)?,
                    r.get(3)?,
                    r.get(4)?,
                    r.get(5)?,
                    r.get(6)?,
                    r.get(7)?,
                    r.get(8)?,
                    r.get(9)?,
                    r.get(10)?,
                    r.get(11)?,
                ))
            })
            .optional()
            .map_err(err("reading a row"))?;
        let Some((
            who,
            automated,
            subject,
            snippet,
            headers_only,
            date,
            state,
            auth,
            deceptive,
            state_apart,
            important,
            to,
        )) = row
        else {
            continue;
        };
        let members = members_of.get(conversation).map_or(&[][..], Vec::as_slice);
        // A conversation half in the Trash or in Spam is two rows'
        // (triage.md, section 11, item 6; spam.md, section 3): the one its
        // mail there shows, there, and the one its other mail shows,
        // everywhere else. Each says what its own side's mail says, which
        // is what its gestures act on.
        let shown = views.get(message).copied().unwrap_or_default();
        let side: Vec<_> = members
            .iter()
            .filter_map(|id| Some((id, views.get(id)?)))
            .filter(|(_, v)| v.beside(&shown))
            .collect();
        let unread = side.iter().any(|(_, v)| !v.seen);
        let inbox = side.iter().any(|(_, v)| v.inbox);
        let (trashed, spam) = (shown.trashed, shown.spam);
        let pendings = side.iter().filter_map(|(_, v)| v.pending);
        let pending = pendings.max_by_key(|p| match p {
            Pending::Refused => 3,
            Pending::Waiting => 2,
            Pending::Sending => 1,
            Pending::Checking => 0,
        });
        let refused = side
            .iter()
            .filter_map(|(id, _)| refused_of.get(id))
            .max_by_key(|r| r.record)
            .cloned();
        let suspect = auth
            .as_deref()
            .map(owl_facts::Auth::from_column)
            .is_some_and(|a| a.fails())
            && !owl_facts::links::from_column(&deceptive).is_empty();
        let apart = match apart {
            Some(apart) => ApartReason::of(
                state_apart & counted(apart.mask),
                by_sender.contains(&conversation.key()),
            ),
            None => Vec::new(),
        };
        out.push(RowRead {
            conversation: *conversation,
            message: *message,
            who,
            to,
            automated,
            messages: members.len().max(1) as u64,
            subject,
            snippet,
            headers_only,
            date,
            unread,
            important,
            gone: MessageState::parse(&state) == Some(MessageState::DeletedOnServer),
            suspect,
            apart,
            inbox,
            pending,
            refused,
            later: later.get(&conversation.key()).copied(),
            back: back.get(&conversation.key()).and_then(Back::of),
            trashed,
            spam,
            unsubscribe: if automated && !spam && !headers_only {
                crate::unsubscribe::shown(db, *message)?.way
            } else {
                None
            },
        });
    }
    Ok(out)
}

/// Which of `conversations` a sender the account names sets apart.
fn by_sender(
    db: &Connection,
    apart: &AgentsApart,
    conversations: &[ConversationId],
) -> Result<HashSet<i64>, StoreError> {
    let mut bind = Bind::default();
    let sets = senders_sets(&apart.senders, &mut bind);
    if sets.is_empty() {
        return Ok(HashSet::new());
    }
    let keys: Vec<String> = conversations.iter().map(|c| c.key().to_string()).collect();
    let sql = format!(
        "WITH by_senders(c) AS ({}) SELECT c FROM by_senders WHERE c IN ({})",
        sets.join(" UNION "),
        keys.join(",")
    );
    db.prepare(&sql)
        .and_then(|mut s| {
            s.query_map(params_from_iter(&bind.0), |r| r.get(0))?
                .collect()
        })
        .map_err(StoreError::sqlite("reading which senders set apart"))
}
