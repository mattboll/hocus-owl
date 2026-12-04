//! `changes` (search-mcp.md, section 5): what happened to the readable
//! accounts' messages since a cursor, one entry a message.

use std::collections::{BTreeMap, HashMap};
use std::sync::Arc;

use owl_link::{ChangeAnswer, ChangesAnswer, NOTE, Problem};
use owl_store::{ChangeKind, MessageState, StoreError};
use owl_types::{AccountId, AgentName};

use super::{blocking, old_cursor, person, store_problem, target, targets, utc};
use crate::daemon::Daemon;

/// Changes read a call, per account.
const CHANGES: u32 = 500;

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

pub(super) async fn changes(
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
            // Older than what the store keeps (daily-use.md, section 11):
            // never a silent gap.
            let feed = match reader.changes_since(after, CHANGES) {
                Err(StoreError::FeedPruned { .. }) => return Err(old_cursor()),
                feed => feed.map_err(fail)?,
            };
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
                // Agents were told a message made whole as `message` before
                // the feed told it apart: they still are.
                let what = match change.what {
                    ChangeKind::Whole => ChangeKind::Message,
                    what => what,
                };
                let kind = what.as_str().to_owned();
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

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn cursors_read_back() {
        let mut seqs = BTreeMap::new();
        seqs.insert(AccountId::try_from("travail".to_owned()).unwrap(), 12);
        seqs.insert(AccountId::try_from("perso".to_owned()).unwrap(), 40);
        assert_eq!(decode_seqs(&encode_seqs(&seqs)), Some(seqs));
        assert_eq!(decode_seqs("perso:x"), None);
    }
}
