//! Conversations (copy.md, section 9). On Gmail they are `X-GM-THRID`s, as
//! the phone acts on them (SYNC-34, SYNC-85): the store puts each message
//! in its own as it stores it, and nothing here joins or splits them.
//! Elsewhere they are built from References, after JWZ and RFC 5256, as
//! messages arrive: a message joins the conversation of any id it names
//! or that names it, the conversations it links merge, and a loop costs
//! nothing since membership is a set. Only a message without references
//! may be joined by its subject, and only to another without references,
//! with the same base subject (CONT-50's prefixes, `owl_types::subject`'s)
//! of 4 characters or more and not on a stop-list, people in common, and
//! within 30 days. The tree a conversation shows, with placeholders for
//! missing parents, is built when it is read ([`tree`]).

use std::collections::HashMap;
use std::sync::OnceLock;

use owl_store::{Decision, Lookup, Member, Store, StoreError, Unthreaded, fold};
use owl_types::LocalId;
use owl_types::subject::{strip_prefix, strip_tag};

/// How far apart two messages joined by their subject may be.
pub const SUBJECT_WINDOW_SECS: i64 = 30 * 24 * 3600;

/// The shortest base subject that joins messages, in characters.
const SHORTEST_SUBJECT: usize = 4;

/// Messages threaded per transaction.
const BATCH: u32 = 500;

const STOP_LIST: &str = include_str!("threads/stop-list.txt");

/// A data file's entries, folded: one a line, `#` comments and blank
/// lines left out.
fn entries(text: &str) -> Vec<String> {
    text.lines()
        .map(str::trim)
        .filter(|l| !l.is_empty() && !l.starts_with('#'))
        .map(|l| words(&fold(l)))
        .collect()
}

fn stop_list() -> &'static [String] {
    static LIST: OnceLock<Vec<String>> = OnceLock::new();
    LIST.get_or_init(|| entries(STOP_LIST))
}

/// Words joined by single spaces.
fn words(s: &str) -> String {
    s.split_whitespace().collect::<Vec<_>>().join(" ")
}

/// Puts every message stored without a conversation (off Gmail) in one.
/// Run on the store's writer after messages are stored: each batch is one
/// transaction. How many were threaded.
pub fn thread_new(store: &mut Store) -> Result<usize, StoreError> {
    let mut total = 0;
    loop {
        let done = store.thread_pending(BATCH, decide)?;
        total += done;
        if done < BATCH as usize {
            return Ok(total);
        }
    }
}

/// Which conversations a message links, by its ids, then by its subject.
pub fn decide(lookup: &Lookup<'_>, message: &Unthreaded) -> Result<Decision, StoreError> {
    let mut ids = message.references.clone();
    ids.extend(message.message_id.iter().cloned());
    let mut join = lookup.threads_of(&ids)?;
    let base_subject = if message.references.is_empty() {
        Some(base_subject(&message.subject)).filter(|base| joins_by_subject(base))
    } else {
        None
    };
    if let Some(base) = &base_subject {
        let from = message.internal_date.saturating_sub(SUBJECT_WINDOW_SECS);
        let to = message.internal_date.saturating_add(SUBJECT_WINDOW_SECS);
        for other in lookup.same_subject(base, from, to)? {
            if other.people.iter().any(|p| message.people.contains(p)) {
                join.push(other.thread);
            }
        }
    }
    Ok(Decision { join, base_subject })
}

/// Whether a base subject may join two messages.
fn joins_by_subject(base: &str) -> bool {
    base.chars().filter(|c| !c.is_whitespace()).count() >= SHORTEST_SUBJECT
        && !stop_list().iter().any(|s| s == base)
}

/// The subject without its leading reply and forward prefixes and list
/// tags, folded as the index folds: `TR: RE : Devis 2024` and `AW: Devis
/// 2024` are both `devis 2024`.
pub fn base_subject(subject: &str) -> String {
    let mut rest = subject.trim();
    loop {
        if let Some(after) = strip_tag(rest)
            .map(|(_, after)| after)
            .or_else(|| strip_prefix(rest))
        {
            rest = after.trim_start();
            continue;
        }
        break;
    }
    words(&fold(rest))
}

/// A conversation's message, or a placeholder for a parent that is not
/// here, with its replies.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Node {
    /// `None` for a placeholder.
    pub message: Option<LocalId>,
    /// The Message-ID it is known by, if any.
    pub message_id: Option<String>,
    /// Oldest first.
    pub children: Vec<Node>,
}

/// One message, or a missing one some message names.
struct Container {
    member: Option<usize>,
    message_id: Option<String>,
    parent: Option<usize>,
    children: Vec<usize>,
}

/// The tree of a conversation's messages (JWZ): each reference chain
/// links its ids parent to child, the last reference is the message's
/// parent, a link that would make a loop is ignored, and a missing parent
/// is a placeholder. A placeholder with no reply goes, one with a single
/// reply gives way to it, and one at the root holding several stays.
/// Messages joined by their subject alone hang under the oldest root.
pub fn tree(members: &[Member]) -> Vec<Node> {
    let mut containers: Vec<Container> = Vec::new();
    let mut by_id: HashMap<String, usize> = HashMap::new();
    let mut of_member = Vec::with_capacity(members.len());
    for (i, m) in members.iter().enumerate() {
        let known = m.message_id.as_ref().and_then(|id| by_id.get(id).copied());
        let c = match known {
            Some(c) if containers.get(c).is_some_and(|x| x.member.is_none()) => c,
            // A second message with the same id is a message of its own.
            _ => new_container(&mut containers, m.message_id.clone()),
        };
        if let Some(x) = containers.get_mut(c) {
            x.member = Some(i);
        }
        if let Some(id) = &m.message_id {
            by_id.entry(id.clone()).or_insert(c);
        }
        of_member.push(c);
    }
    for (m, &own) in members.iter().zip(&of_member) {
        let mut previous: Option<usize> = None;
        for reference in &m.references {
            let c = *by_id
                .entry(reference.clone())
                .or_insert_with(|| new_container(&mut containers, Some(reference.clone())));
            if let Some(p) = previous
                && containers.get(c).is_some_and(|x| x.parent.is_none())
                && !makes_loop(&containers, p, c)
            {
                link(&mut containers, p, c);
            }
            previous = Some(c);
        }
        if let Some(parent) = previous
            && containers
                .get(own)
                .is_some_and(|x| x.parent != Some(parent))
            && !makes_loop(&containers, parent, own)
        {
            unlink(&mut containers, own);
            link(&mut containers, parent, own);
        }
    }
    let date = |c: usize| earliest(&containers, members, c);
    let mut roots: Vec<Node> = containers
        .iter()
        .enumerate()
        .filter(|(_, x)| x.parent.is_none())
        .flat_map(|(c, _)| node(&containers, members, c, true, &date))
        .collect();
    roots.sort_by_key(|n| subtree_date(n, members));
    if roots.len() > 1 {
        let rest = roots.split_off(1);
        if let Some(first) = roots.first_mut() {
            first.children.extend(rest);
            first.children.sort_by_key(|n| subtree_date(n, members));
        }
    }
    roots
}

fn new_container(containers: &mut Vec<Container>, message_id: Option<String>) -> usize {
    containers.push(Container {
        member: None,
        message_id,
        parent: None,
        children: Vec::new(),
    });
    containers.len() - 1
}

/// Whether making `parent` the parent of `child` would close a loop: the
/// walk up is bounded, so even a broken chain cannot hang it.
fn makes_loop(containers: &[Container], parent: usize, child: usize) -> bool {
    let mut at = Some(parent);
    for _ in 0..=containers.len() {
        match at {
            Some(c) if c == child => return true,
            Some(c) => at = containers.get(c).and_then(|x| x.parent),
            None => return false,
        }
    }
    true
}

fn link(containers: &mut [Container], parent: usize, child: usize) {
    if let Some(x) = containers.get_mut(child) {
        x.parent = Some(parent);
    }
    if let Some(x) = containers.get_mut(parent) {
        x.children.push(child);
    }
}

fn unlink(containers: &mut [Container], child: usize) {
    if let Some(parent) = containers.get_mut(child).and_then(|x| x.parent.take())
        && let Some(x) = containers.get_mut(parent)
    {
        x.children.retain(|&c| c != child);
    }
}

fn earliest(containers: &[Container], members: &[Member], c: usize) -> i64 {
    let Some(container) = containers.get(c) else {
        return i64::MAX;
    };
    let own = container
        .member
        .and_then(|m| members.get(m))
        .map(|m| m.internal_date);
    container
        .children
        .iter()
        .map(|&child| earliest(containers, members, child))
        .chain(own)
        .min()
        .unwrap_or(i64::MAX)
}

fn subtree_date(node: &Node, members: &[Member]) -> i64 {
    let own = node
        .message
        .and_then(|id| members.iter().find(|m| m.id == id))
        .map(|m| m.internal_date);
    node.children
        .iter()
        .map(|n| subtree_date(n, members))
        .chain(own)
        .min()
        .unwrap_or(i64::MAX)
}

/// The container as nodes: itself, or its children in its place when it
/// is a placeholder that gives way.
fn node(
    containers: &[Container],
    members: &[Member],
    c: usize,
    root: bool,
    date: &dyn Fn(usize) -> i64,
) -> Vec<Node> {
    let Some(container) = containers.get(c) else {
        return Vec::new();
    };
    let mut order = container.children.clone();
    order.sort_by_key(|&child| date(child));
    let children: Vec<Node> = order
        .into_iter()
        .flat_map(|child| node(containers, members, child, false, date))
        .collect();
    match container.member.and_then(|m| members.get(m)) {
        Some(member) => vec![Node {
            message: Some(member.id),
            message_id: member.message_id.clone(),
            children,
        }],
        None if children.is_empty() => Vec::new(),
        None if children.len() == 1 || !root => children,
        None => vec![Node {
            message: None,
            message_id: container.message_id.clone(),
            children,
        }],
    }
}
