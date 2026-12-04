//! The people a recipients' field suggests (writing.md, section 2;
//! CONT-57): those this account wrote to (To 1, Cc 0.5), or who wrote to
//! it and were answered, each mail counting less as it ages (a year
//! halves it). Never an address only received from, a list's, a "via"
//! name, a `noreply`, nor one from a suspect mail: facts the copy holds,
//! not a guess.

use std::collections::HashMap;

use rusqlite::{Connection, params_from_iter};

use crate::error::StoreError;
use crate::important::suspect;

/// A year, in seconds: a mail's weight halves with each.
const HALF_LIFE: f64 = 365.25 * 24.0 * 3600.0;

/// Someone the account writes to, with what ranks them.
#[derive(Debug, Clone, PartialEq)]
pub struct Correspondent {
    /// The newest name the mail gave them, `None` when none did.
    pub name: Option<String>,
    pub address: String,
    pub score: f64,
}

/// Everyone the account wrote to or answered, best first. `me` is the
/// account's addresses: what it sent is mail from them. `now` is seconds
/// since the epoch.
pub(crate) fn correspondents(
    db: &Connection,
    me: &[String],
    now: i64,
) -> Result<Vec<Correspondent>, StoreError> {
    let me: Vec<String> = me
        .iter()
        .map(|a| a.trim().to_lowercase())
        .filter(|a| !a.is_empty())
        .collect();
    if me.is_empty() {
        return Ok(Vec::new());
    }
    let err = |e| StoreError::sqlite("reading the people written to")(e);
    let marks = vec!["?"; me.len()].join(",");
    // What the account sent: mail from one of its addresses, not a draft.
    let mine = format!(
        "SELECT DISTINCT m.id, m.gm_thrid, m.thread, coalesce(m.date, m.internal_date) AS at
         FROM addresses f JOIN messages m ON m.id = f.message
         WHERE f.role = 'from' AND f.normalised IN ({marks})
           AND m.state = 'present' AND instr(m.flags, '\\Draft') = 0"
    );
    let sql = format!(
        "WITH mine AS ({mine})
         SELECT a.normalised, a.address, a.name,
                CASE a.role WHEN 'to' THEN 1.0 ELSE 0.5 END, mine.at
         FROM mine JOIN addresses a ON a.message = mine.id AND a.role IN ('to', 'cc')
         UNION ALL
         SELECT a.normalised, a.address, a.name, 1.0, coalesce(r.date, r.internal_date)
         FROM messages r JOIN addresses a ON a.message = r.id AND a.role = 'from'
         WHERE r.id IN (
                 SELECT r.id FROM mine s JOIN messages r
                   ON (s.gm_thrid IS NOT NULL AND r.gm_thrid = s.gm_thrid)
                 WHERE r.id <> s.id AND s.at >= coalesce(r.date, r.internal_date)
                 UNION
                 SELECT r.id FROM mine s JOIN messages r
                   ON (s.thread IS NOT NULL AND r.thread = s.thread)
                 WHERE r.id <> s.id AND s.at >= coalesce(r.date, r.internal_date))
           AND r.state = 'present' AND r.automated = 0
           AND instr(r.flags, '\\Draft') = 0 AND NOT ({})",
        suspect("r")
    );
    let mut statement = db.prepare(&sql).map_err(err)?;
    let rows = statement
        .query_map(params_from_iter(me.iter()), |r| {
            Ok((
                r.get::<_, String>(0)?,
                r.get::<_, String>(1)?,
                r.get::<_, Option<String>>(2)?,
                r.get::<_, f64>(3)?,
                r.get::<_, i64>(4)?,
            ))
        })
        .map_err(err)?;
    // By address: the score, the newest hit's name and spelling.
    let mut by: HashMap<String, (Correspondent, i64)> = HashMap::new();
    for row in rows {
        let (normalised, address, name, weight, at) = row.map_err(err)?;
        if me.contains(&normalised) {
            continue;
        }
        let age = (now - at).max(0) as f64;
        let counted = weight * 0.5f64.powf(age / HALF_LIFE);
        let name = name.filter(|n| !n.trim().is_empty() && !via(n));
        let entry = by.entry(normalised).or_insert_with(|| {
            (
                Correspondent {
                    name: None,
                    address: address.clone(),
                    score: 0.0,
                },
                i64::MIN,
            )
        });
        entry.0.score += counted;
        if at >= entry.1 && name.is_some() {
            entry.0.name = name;
            entry.0.address = address;
            entry.1 = at;
        }
    }
    let mut listy = db
        .prepare_cached(
            "SELECT EXISTS (SELECT 1 FROM addresses a JOIN messages m ON m.id = a.message
                            WHERE a.normalised = ?1 AND a.role = 'from'
                              AND lower(coalesce(a.name, '')) LIKE '% via %')
                 OR (EXISTS (SELECT 1 FROM addresses a JOIN messages m ON m.id = a.message
                             WHERE a.normalised = ?1
                               AND a.role IN ('from', 'sender', 'reply_to')
                               AND m.automated = 1)
                     AND NOT EXISTS (SELECT 1 FROM addresses a JOIN messages m ON m.id = a.message
                                     WHERE a.normalised = ?1 AND a.role = 'from'
                                       AND m.automated = 0))",
        )
        .map_err(err)?;
    let mut people = Vec::with_capacity(by.len());
    for (normalised, (person, _)) in by {
        if owl_facts::no_reply(&normalised) {
            continue;
        }
        // A list's address, or a "via" name's: what a list or a program
        // sends from, never what a person writes from.
        let list: bool = listy.query_row([&normalised], |r| r.get(0)).map_err(err)?;
        if !list {
            people.push(person);
        }
    }
    people.sort_by(|a, b| {
        b.score
            .total_cmp(&a.score)
            .then_with(|| a.address.cmp(&b.address))
    });
    Ok(people)
}

/// A list's munged From: "Jean Martin via dev-list".
fn via(name: &str) -> bool {
    name.to_lowercase().contains(" via ")
}

/// The first `most` of `people` (best first) whose address, or a word of
/// whose name, starts with `typed`, case aside.
pub fn suggestions<'a>(
    people: &'a [Correspondent],
    typed: &str,
    most: usize,
) -> Vec<&'a Correspondent> {
    let typed = typed.trim().to_lowercase();
    if typed.is_empty() {
        return Vec::new();
    }
    let starts = |text: &str| {
        text.to_lowercase()
            .split(|c: char| !c.is_alphanumeric())
            .any(|word| word.starts_with(&typed))
    };
    people
        .iter()
        .filter(|p| {
            p.address.to_lowercase().starts_with(&typed)
                || starts(&p.address)
                || p.name.as_deref().is_some_and(starts)
        })
        .take(most)
        .collect()
}

/// What [`crate::Reader::sent_by_gmail`] reads. Gmail's page and app end
/// the Message-ID they write with `@mail.gmail.com`; ours carry the From
/// domain (writing.md section 5), so ours are never taken.
pub(crate) fn sent_by_gmail(
    db: &Connection,
    address: &str,
    limit: u32,
) -> Result<Vec<(owl_types::LocalId, i64)>, StoreError> {
    let err = |e| StoreError::sqlite("reading the mail Gmail sent")(e);
    let mut statement = db
        .prepare_cached(
            "SELECT m.id, coalesce(m.date, m.internal_date) AS at
             FROM addresses f JOIN messages m ON m.id = f.message
             WHERE f.role = 'from' AND f.normalised = ?1 AND m.draft = 0
               AND m.content = 'full' AND m.state != 'damaged'
               AND rtrim(lower(m.message_id), '>') LIKE '%@mail.gmail.com'
               AND (EXISTS (SELECT 1 FROM labels g WHERE g.message = m.id AND g.label = '\\Sent')
                 OR EXISTS (SELECT 1 FROM locations l JOIN mailboxes b ON b.id = l.mailbox
                            WHERE l.message = m.id AND b.special_use = '\\Sent'))
             ORDER BY at DESC LIMIT ?2",
        )
        .map_err(err)?;
    let rows = statement
        .query_map(
            rusqlite::params![address.trim().to_lowercase(), limit],
            |r| Ok((owl_types::LocalId(r.get(0)?), r.get(1)?)),
        )
        .and_then(|rows| rows.collect())
        .map_err(err)?;
    Ok(rows)
}

/// An address Gmail sent the account's mail from (richer-writing.md
/// section 3.1): what the settings list, and what a reply to all leaves
/// out.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct SentFrom {
    /// Lower case.
    pub address: String,
    /// The newest mail's display name.
    pub name: Option<String>,
    pub count: u32,
    /// The newest mail's date, seconds since the epoch.
    pub newest: i64,
}

/// What [`crate::Reader::sent_from`] reads: the From addresses of the
/// mails in Sent that Gmail itself wrote (Message-ID `@mail.gmail.com`),
/// other than `own`, the most used first. Gmail rewrites a From it does
/// not accept to the account's, so each was accepted at its mail's time;
/// ours carry our own Message-ID, never Gmail's, and are never taken.
pub(crate) fn sent_from(db: &Connection, own: &str) -> Result<Vec<SentFrom>, StoreError> {
    let err = |e| StoreError::sqlite("reading the addresses Gmail sent from")(e);
    // SQLite gives a bare column the row of max()'s: the newest name.
    let mut statement = db
        .prepare_cached(
            "SELECT lower(f.address), f.name, count(*), max(coalesce(m.date, m.internal_date))
             FROM addresses f JOIN messages m ON m.id = f.message
             WHERE f.role = 'from' AND m.draft = 0 AND m.state != 'damaged'
               AND rtrim(lower(m.message_id), '>') LIKE '%@mail.gmail.com'
               AND (EXISTS (SELECT 1 FROM labels g WHERE g.message = m.id AND g.label = '\\Sent')
                 OR EXISTS (SELECT 1 FROM locations l JOIN mailboxes b ON b.id = l.mailbox
                            WHERE l.message = m.id AND b.special_use = '\\Sent'))
             GROUP BY lower(f.address)
             ORDER BY count(*) DESC, lower(f.address)",
        )
        .map_err(err)?;
    let rows: Vec<SentFrom> = statement
        .query_map([], |r| {
            Ok(SentFrom {
                address: r.get(0)?,
                name: r
                    .get::<_, Option<String>>(1)?
                    .filter(|n| !n.trim().is_empty()),
                count: r.get(2)?,
                newest: r.get(3)?,
            })
        })
        .and_then(|rows| rows.collect())
        .map_err(err)?;
    Ok(rows
        .into_iter()
        .filter(|f| !owl_types::same_identity(&f.address, own))
        .collect())
}

#[cfg(test)]
mod tests {
    use super::*;

    fn person(name: Option<&str>, address: &str) -> Correspondent {
        Correspondent {
            name: name.map(str::to_owned),
            address: address.to_owned(),
            score: 1.0,
        }
    }

    #[test]
    fn a_name_s_word_or_the_address_s_start() {
        let people = [
            person(Some("Hélène Vauquois"), "hv@client.example"),
            person(None, "jean.martin@client.example"),
            person(Some("Ines"), "ines@perso.example"),
        ];
        let found = |typed| {
            suggestions(&people, typed, 6)
                .into_iter()
                .map(|p| p.address.as_str())
                .collect::<Vec<_>>()
        };
        assert_eq!(found("vau"), ["hv@client.example"]);
        assert_eq!(found("HÉL"), ["hv@client.example"]);
        assert_eq!(found("mart"), ["jean.martin@client.example"]);
        assert_eq!(found("in"), ["ines@perso.example"]);
        assert!(found("  ").is_empty());
        assert_eq!(found("client").len(), 2);
        assert_eq!(suggestions(&people, "e", 1).len(), 1);
    }

    #[test]
    fn a_via_name_is_a_list_s() {
        assert!(via("Jean Martin via dev-list"));
        assert!(!via("Octavia Viazzi"));
    }
}
