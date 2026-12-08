//! Importance (triage.md, section 9): the red dot when a person wrote to
//! the user directly (Sprint 5's fact) or when the mark is on, nothing
//! else. The mark is set by agents on the server, so the phone and a
//! reinstall keep it: on Gmail hocus-owl's label (`Marqué important`,
//! named in the account's language at first use), on a plain server the
//! keyword `$Important` (RFC 8457). Never Gmail's own `\Important`.
//!
//! A suspect mail (both checks failed, Sprint 5) is never important, even
//! marked: an agent fooled by a phishing mail must not make it red. Nor is
//! a spam (spam.md): what Gmail or the user filed there is not someone
//! waiting for an answer, whoever it names.
//!
//! One rule for every reader (the inbox's rows and folds, the tray's dot,
//! the reason line), by conversation, as the user sees it: the server's
//! labels with the gestures not done yet applied over them (foundations'
//! rule 9), so "Pas important" takes the dot away the moment it is
//! recorded.

use std::collections::{HashMap, HashSet};

use owl_types::{AgentName, ConversationId, IMPORTANT_KEYWORD, IMPORTANT_LABELS, LocalId};
use rusqlite::{Connection, params};

use crate::error::StoreError;
use crate::journal::Waiting;
use crate::reading::members;

/// The names that are the mark on Gmail: both languages' (a reinstall, or
/// the phone, may meet either), and any other this store's records set (a
/// name the configuration was given by hand). A plain server's mark is
/// [`IMPORTANT_KEYWORD`].
pub(crate) fn mark_labels(db: &Connection) -> Result<Vec<String>, StoreError> {
    let mut names: Vec<String> = IMPORTANT_LABELS.iter().map(|n| (*n).to_owned()).collect();
    let own: Vec<String> = db
        .prepare_cached("SELECT name FROM own_labels WHERE kind = 'mark' ORDER BY name")
        .and_then(|mut s| s.query_map([], |r| r.get(0))?.collect())
        .map_err(StoreError::sqlite("reading the mark's names"))?;
    for name in own {
        if !names.contains(&name) {
            names.push(name);
        }
    }
    Ok(names)
}

/// The mark as readers see it: its names, and what the gestures not done
/// yet change of it, by message.
pub(crate) struct Mark {
    labels: Vec<String>,
    waiting: HashMap<LocalId, bool>,
    /// In Spam or out of it by a gesture not done yet, by message.
    spam: HashMap<LocalId, bool>,
}

impl Mark {
    pub(crate) fn read(db: &Connection) -> Result<Mark, StoreError> {
        let labels = mark_labels(db)?;
        let waiting = Waiting::read(db)?;
        let is_mark = |name: &str| name == IMPORTANT_KEYWORD || labels.iter().any(|l| l == name);
        // A gesture names one of the mark's names: on when it sets one.
        let marks = waiting
            .labels
            .iter()
            .filter_map(|(id, changes)| {
                let mut ours = changes.iter().filter(|(name, _)| is_mark(name)).peekable();
                ours.peek()?;
                Some((*id, ours.any(|(_, on)| *on)))
            })
            .collect();
        let spam = waiting.spam.clone();
        Ok(Mark {
            labels,
            waiting: marks,
            spam,
        })
    }

    /// SQL: the message `x` (a `messages` row's alias) carries the mark.
    /// The keyword counts off Gmail only (no X-GM-MSGID): Gmail's mark is
    /// its label.
    pub(crate) fn on(&self, x: &str) -> String {
        let names: Vec<String> = self.labels.iter().map(|n| literal(n)).collect();
        let server = format!(
            "EXISTS (SELECT 1 FROM labels l WHERE l.message = {x}.id AND l.label IN ({}))
             OR ({x}.gm_msgid IS NULL AND instr(' ' || {x}.flags || ' ', {}) > 0)",
            names.join(", "),
            literal(&format!(" {IMPORTANT_KEYWORD} "))
        );
        override_by(&self.waiting, x, server)
    }

    /// SQL: the message `x` is in Spam as the user sees it: located in
    /// `\Junk`, with the gestures not done yet applied over it.
    pub(crate) fn spam(&self, x: &str) -> String {
        let server = format!(
            "EXISTS (SELECT 1 FROM locations sl JOIN mailboxes sb ON sb.id = sl.mailbox
                     WHERE sl.message = {x}.id AND sb.special_use = '\\Junk')"
        );
        override_by(&self.spam, x, server)
    }

    /// SQL: the message `x` is important: written to the user directly
    /// (a fact never true of a suspect mail), or marked and not suspect.
    pub(crate) fn important(&self, x: &str) -> String {
        format!(
            "(({x}.direct = 1 OR (({}) AND NOT ({}))) AND NOT ({}))",
            self.on(x),
            suspect(x),
            self.spam(x)
        )
    }

    /// SQL: the conversation of key `c` (`coalesce(thread, -id)`) has an
    /// important mail: what a row's dot, a fold and the tray's count say.
    pub(crate) fn conversation(&self, c: &str) -> String {
        let i = self.important("i");
        format!(
            "CASE WHEN {c} > 0 THEN EXISTS (SELECT 1 FROM messages i
                                            WHERE i.thread = {c} AND i.draft = 0 AND {i})
                  ELSE EXISTS (SELECT 1 FROM messages i WHERE i.id = -({c}) AND {i}) END"
        )
    }
}

/// SQL: `server`, the server's state of the message `x`, with `waiting`'s
/// values (the gestures not done yet) over it.
fn override_by(waiting: &HashMap<LocalId, bool>, x: &str, server: String) -> String {
    if waiting.is_empty() {
        return server;
    }
    let mut expression = "CASE".to_owned();
    for value in [true, false] {
        let ids: Vec<String> = waiting
            .iter()
            .filter(|(_, on)| **on == value)
            .map(|(id, _)| id.0.to_string())
            .collect();
        if !ids.is_empty() {
            expression.push_str(&format!(
                " WHEN {x}.id IN ({}) THEN {}",
                ids.join(","),
                u8::from(value)
            ));
        }
    }
    format!("{expression} ELSE ({server}) END")
}

/// SQL: the message `x` is suspect, as [`owl_facts::Auth::fails`] and
/// [`owl_facts::links::from_column`] read its columns: a check failed
/// (`fail`, `softfail`) and it has a deceptive link.
pub(crate) fn suspect(x: &str) -> String {
    format!(
        "(instr(' ' || coalesce({x}.auth, '') || ' ', '=fail ') > 0
          OR instr(' ' || coalesce({x}.auth, '') || ' ', '=softfail ') > 0)
         AND instr(coalesce({x}.deceptive_links, ''), ' ') > 0"
    )
}

/// The same, in Rust, for one message's columns.
fn is_suspect(auth: Option<&str>, deceptive: Option<&str>) -> bool {
    auth.map(owl_facts::Auth::from_column)
        .is_some_and(|a| a.fails())
        && !owl_facts::links::from_column(deceptive.unwrap_or("")).is_empty()
}

/// A string as an SQL literal: the mark's names may be the user's words.
fn literal(s: &str) -> String {
    format!("'{}'", s.replace('\'', "''"))
}

/// Why a conversation is important (triage.md, section 9's reason line):
/// the first that holds.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum Important {
    /// A person wrote to the user directly: the newest such mail's sender,
    /// as lists show it.
    Direct { sender: String },
    /// The mark is on: the agent whose record set it when this computer's
    /// journal holds one, else only the label's name ("marqué important
    /// (libellé « … »)"): hocus-owl says no more of where a mark came from
    /// than it knows. Off Gmail the label is the keyword `$Important`.
    Marked {
        by: Option<AgentName>,
        label: String,
    },
}

pub(crate) fn why(
    db: &Connection,
    conversation: ConversationId,
) -> Result<Option<Important>, StoreError> {
    let ids = members(db, conversation)?;
    // A spam is never important (spam.md): its members in Spam as the
    // user sees them give no reason.
    let views = crate::journal::views(db, &ids)?;
    let ids: Vec<LocalId> = ids
        .into_iter()
        .filter(|id| !views.get(id).is_some_and(|v| v.spam))
        .collect();
    if ids.is_empty() {
        return Ok(None);
    }
    let list = ids
        .iter()
        .map(|id| id.0.to_string())
        .collect::<Vec<_>>()
        .join(",");
    let err = StoreError::sqlite;
    let direct: Option<String> = db
        .prepare(&format!(
            "SELECT sender FROM messages WHERE id IN ({list}) AND direct = 1
             ORDER BY internal_date DESC, id DESC LIMIT 1"
        ))
        .and_then(|mut s| s.query_map([], |r| r.get(0))?.next().transpose())
        .map_err(err("reading who wrote directly"))?;
    if let Some(sender) = direct {
        return Ok(Some(Important::Direct { sender }));
    }
    let Some(label) = carried(db, &ids)? else {
        return Ok(None);
    };
    // The newest mark or unmark of the conversation that still stands (not
    // cancelled, not undone; an undo is not one: it puts back the mark it
    // took away, whoever set that).
    let actor: Option<(String, String)> = db
        .prepare(&format!(
            "SELECT j.kind, j.actor FROM journal j
             WHERE j.kind IN ('mark_important', 'unmark_important')
               AND j.state IN ('waiting', 'sending', 'checking', 'done', 'refused')
               AND (CASE WHEN json_valid(j.args) THEN json_extract(j.args, '$.undoes') END)
                   IS NULL
               AND EXISTS (SELECT 1 FROM journal_targets t
                           WHERE t.record = j.id AND t.message IN ({list})
                             AND t.state IN ('waiting', 'done', 'refused'))
             ORDER BY j.id DESC LIMIT 1"
        ))
        .and_then(|mut s| {
            s.query_map([], |r| Ok((r.get(0)?, r.get(1)?)))?
                .next()
                .transpose()
        })
        .map_err(err("reading who marked a conversation"))?;
    let by = actor.and_then(|(kind, actor)| match owl_types::Actor::try_from(actor) {
        Ok(owl_types::Actor::Agent(name)) if kind == "mark_important" => Some(name),
        _ => None,
    });
    Ok(Some(Important::Marked { by, label }))
}

/// The mark's name one of `ids` carries as the user sees it, if any; a
/// suspect mail's is not.
fn carried(db: &Connection, ids: &[LocalId]) -> Result<Option<String>, StoreError> {
    let labels = mark_labels(db)?;
    let waiting = Waiting::read(db)?;
    let mut row = db
        .prepare_cached(
            "SELECT gm_msgid IS NOT NULL, flags, auth, deceptive_links FROM messages WHERE id = ?1",
        )
        .map_err(StoreError::sqlite("reading a message's mark"))?;
    let mut labelled = db
        .prepare_cached("SELECT label FROM labels WHERE message = ?1")
        .map_err(StoreError::sqlite("reading a message's mark"))?;
    for id in ids {
        type Row = (bool, String, Option<String>, Option<String>);
        let (gmail, flags, auth, deceptive): Row = row
            .query_row(params![id.0], |r| {
                Ok((r.get(0)?, r.get(1)?, r.get(2)?, r.get(3)?))
            })
            .map_err(StoreError::sqlite("reading a message's mark"))?;
        if is_suspect(auth.as_deref(), deceptive.as_deref()) {
            continue;
        }
        let mut names: HashSet<String> = if gmail {
            labelled
                .query_map(params![id.0], |r| r.get::<_, String>(0))
                .and_then(|rows| rows.collect::<Result<HashSet<_>, _>>())
                .map_err(StoreError::sqlite("reading a message's mark"))?
        } else {
            flags.split(' ').map(str::to_owned).collect()
        };
        for (name, on) in waiting.labels.get(id).into_iter().flatten() {
            if *on {
                names.insert(name.clone());
            } else {
                names.remove(name);
            }
        }
        let found = if gmail {
            labels.iter().find(|l| names.contains(*l)).cloned()
        } else {
            names
                .contains(IMPORTANT_KEYWORD)
                .then(|| IMPORTANT_KEYWORD.to_owned())
        };
        if found.is_some() {
            return Ok(found);
        }
    }
    Ok(None)
}

#[cfg(test)]
mod tests {
    use super::*;

    /// The SQL reads the columns as owl-facts does.
    #[test]
    fn suspect_in_sql_is_owl_facts_rule() {
        let db = Connection::open_in_memory().unwrap();
        db.execute_batch("CREATE TABLE m (auth TEXT, deceptive_links TEXT)")
            .unwrap();
        let link = Some("bank.example evil.example");
        let cases = [
            (Some("spf=pass dkim=fail dmarc=none"), link),
            (Some("spf=softfail"), link),
            (Some("spf=softfail dkim=pass"), Some("")),
            (Some("spf=pass dkim=pass dmarc=pass"), link),
            (Some("spf=failure"), link),
            (None, link),
            (Some("dmarc=fail"), None),
            (
                Some("dkim=fail"),
                Some("a.example b.example\nc.example d.example"),
            ),
        ];
        for (auth, deceptive) in cases {
            let sql: bool = db
                .query_row(
                    &format!(
                        "SELECT {} FROM (SELECT ?1 AS auth, ?2 AS deceptive_links) m",
                        suspect("m")
                    ),
                    params![auth, deceptive],
                    |r| r.get(0),
                )
                .unwrap();
            assert_eq!(sql, is_suspect(auth, deceptive), "{auth:?} {deceptive:?}");
        }
    }
}
