//! A search of words, prefixes and phrases over both indexes, newest
//! first, with the hit count (foundations.md, section 3; spike 9). The
//! query language (`from:`, `before:`…) is Sprint 4's.

use owl_types::LocalId;
use rusqlite::{Connection, params_from_iter};

use crate::error::StoreError;
use crate::fold::query_tokens;

/// One message found.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Hit {
    pub id: LocalId,
    /// INTERNALDATE, seconds since the epoch, UTC: what lists sort by.
    pub internal_date: i64,
    pub subject: String,
}

/// What a search found: how many in all, and the newest of them.
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct Found {
    pub count: u64,
    pub hits: Vec<Hit>,
}

/// The FTS5 terms for what the user typed: each word, `word*` prefix and
/// `"quoted phrase"`, folded as the index is. Every token is quoted, so
/// nothing the user types is FTS5 syntax. Empty when nothing is left to
/// look for (`l'` alone).
pub(crate) fn terms(query: &str) -> Vec<String> {
    let mut terms = Vec::new();
    let mut rest = query;
    while let Some(start) = rest.find(|c: char| !c.is_whitespace()) {
        rest = &rest[start..];
        let (text, prefix, after) = if let Some(quoted) = rest.strip_prefix('"') {
            let end = quoted.find('"').unwrap_or(quoted.len());
            let after = quoted.get(end + 1..).unwrap_or("");
            let prefix = after.starts_with('*');
            (&quoted[..end], prefix, after.trim_start_matches('*'))
        } else {
            let end = rest.find(char::is_whitespace).unwrap_or(rest.len());
            let word = &rest[..end];
            let stem = word.trim_end_matches('*');
            (stem, stem.len() < word.len(), &rest[end..])
        };
        rest = after;
        let tokens = query_tokens(text);
        if tokens.is_empty() {
            continue;
        }
        // A word that folds into several tokens (`e-mail`) stays a phrase.
        let mut term = format!("\"{}\"", tokens.join(" "));
        if prefix {
            term.push('*');
        }
        terms.push(term);
    }
    terms
}

pub(crate) fn search(db: &Connection, query: &str, limit: u32) -> Result<Found, StoreError> {
    let terms = terms(query);
    if terms.is_empty() {
        return Ok(Found::default());
    }
    // Every term must match, each in the mail's own entry or in one of its
    // attachments' text: a word of the mail and a word of its PDF find it.
    let hits = (1..=terms.len())
        .map(|i| {
            format!(
                "SELECT id FROM (
                    SELECT rowid AS id FROM fts_messages WHERE fts_messages MATCH ?{i}
                    UNION
                    SELECT a.message FROM fts_attachments f JOIN attachments a ON a.id = f.rowid
                    WHERE fts_attachments MATCH ?{i})"
            )
        })
        .collect::<Vec<_>>()
        .join(" INTERSECT ");
    let hits = format!("WITH hits(id) AS ({hits})");
    let count = db
        .query_row(
            &format!("{hits} SELECT count(*) FROM hits"),
            params_from_iter(&terms),
            |r| r.get::<_, i64>(0),
        )
        .map(|n| n as u64)
        .map_err(StoreError::sqlite("counting a search's hits"))?;
    let mut statement = db
        .prepare(&format!(
            "{hits} SELECT m.id, m.internal_date, m.subject FROM messages m JOIN hits h ON h.id = m.id
             ORDER BY m.internal_date DESC, m.id DESC LIMIT {limit}"
        ))
        .map_err(StoreError::sqlite("preparing a search"))?;
    let hits = statement
        .query_map(params_from_iter(&terms), |r| {
            Ok(Hit {
                id: LocalId(r.get(0)?),
                internal_date: r.get(1)?,
                subject: r.get(2)?,
            })
        })
        .and_then(|rows| rows.collect::<Result<Vec<_>, _>>())
        .map_err(StoreError::sqlite("searching"))?;
    Ok(Found { count, hits })
}
