//! `search` (search-mcp.md, section 5): one account, or every readable one
//! with their pages merged newest first.

use std::collections::{BTreeMap, HashMap};
use std::sync::Arc;

use owl_link::{Count, Found, FoundConversation, NOTE, Problem, SearchAnswer, Stub};
use owl_store::{
    Audience, Conversation, ConversationId, Cursor, MessageState, Reader, Results, StoreError,
};
use owl_types::{AccountId, AgentName};

use super::{
    Target, blocking, old_cursor, page_limit, parse_query, person, store_problem, target, targets,
    utc,
};
use crate::daemon::Daemon;

/// Where an account of an `all` search stands between two pages.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum Standing {
    /// Its next page starts there.
    At(Cursor),
    /// Its results are all given.
    Done,
}

impl From<Option<Cursor>> for Standing {
    fn from(next: Option<Cursor>) -> Standing {
        next.map_or(Standing::Done, Standing::At)
    }
}

/// Where each account of an `all` search stands, in one cursor.
fn encode_all(standings: &BTreeMap<AccountId, Standing>) -> String {
    standings
        .iter()
        .map(|(id, standing)| match standing {
            Standing::At(c) => format!("{id}:{}", c.encode()),
            Standing::Done => format!("{id}:-"),
        })
        .collect::<Vec<_>>()
        .join(",")
}

fn decode_all(text: &str) -> Option<BTreeMap<AccountId, Standing>> {
    text.split(',')
        .map(|part| {
            let (id, cursor) = part.split_once(':')?;
            let id = AccountId::try_from(id.to_owned()).ok()?;
            let standing = match cursor {
                "-" => Standing::Done,
                c => Standing::At(Cursor::decode(c)?),
            };
            Some((id, standing))
        })
        .collect()
}

pub(super) async fn search(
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
        let standings = match cursor {
            Some(text) => Some(decode_all(&text).ok_or_else(old_cursor)?),
            None => None,
        };
        let mut answer = blocking(move || search_all(&targets, &query, limit, standings)).await?;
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

/// One account's page of an `all` search, before the merge.
struct Searched<'a> {
    target: &'a Target,
    reader: Reader,
    results: Results,
    /// Where this page started; `None` on the first page.
    cursor: Option<Cursor>,
}

/// Every readable account searched under its own rights, their pages
/// merged newest first; the cursor keeps each account's place.
fn search_all(
    targets: &[Target],
    query: &owl_query::Query,
    limit: u32,
    standings: Option<BTreeMap<AccountId, Standing>>,
) -> Result<SearchAnswer, Problem> {
    let mut count = Count::default();
    let mut years_all: BTreeMap<String, u64> = BTreeMap::new();
    let mut pages = Vec::new();
    for target in targets {
        let cursor = match &standings {
            // An account added since the first page is not in this search.
            Some(standings) => match standings.get(target.id()) {
                Some(Standing::At(c)) => Some(*c),
                Some(Standing::Done) | None => continue,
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
        pages.push(Searched {
            target,
            reader,
            results,
            cursor,
        });
    }
    // Newest first across accounts; within one, the store's order.
    let mut merged: Vec<(usize, usize)> = pages
        .iter()
        .enumerate()
        .flat_map(|(p, page)| (0..page.results.page.len()).map(move |k| (p, k)))
        .collect();
    merged.sort_by(|a, b| {
        let ca = &pages[a.0].results.page[a.1];
        let cb = &pages[b.0].results.page[b.1];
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
    let mut next: BTreeMap<AccountId, Standing> = BTreeMap::new();
    let mut more = false;
    let mut shaped: HashMap<(usize, usize), Found> = HashMap::new();
    for (p, page) in pages.iter().enumerate() {
        let results = &page.results;
        let k = taken[p];
        let standing = if k == results.page.len() {
            Standing::from(results.next)
        } else if k == 0 {
            Standing::At(page.cursor.unwrap_or(Cursor::start(results.snapshot)))
        } else {
            Standing::At(Cursor::after(results.snapshot, &results.page[k - 1]))
        };
        more |= standing != Standing::Done;
        next.insert(page.target.id().clone(), standing);
        let found = shape_results(
            &page.reader,
            page.target,
            &results.page[..k],
            results.snapshot,
        )?;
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

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn an_all_cursor_reads_back() {
        let mut standings = BTreeMap::new();
        standings.insert(
            AccountId::try_from("perso".to_owned()).unwrap(),
            Standing::At(Cursor::start(40)),
        );
        standings.insert(
            AccountId::try_from("travail".to_owned()).unwrap(),
            Standing::Done,
        );
        assert_eq!(decode_all(&encode_all(&standings)), Some(standings));
        assert_eq!(decode_all("perso:x"), None);
    }
}
