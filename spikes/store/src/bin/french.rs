//! Spike 9, French (CONT-52): the test sentence stored in NFD, searched the
//! ways a French user types. Three setups: FTS5 with our folding, tantivy
//! with our folding, and FTS5 alone on the raw NFD text (what `unicode61
//! remove_diacritics 2` does by itself).

use owl_spike_store::corpus::cont52_nfd;
use owl_spike_store::text::{fold, query_terms};
use rusqlite::{Connection, params};
use tantivy::collector::Count;
use tantivy::query::{BooleanQuery, Query, TermQuery};
use tantivy::schema::{IndexRecordOption, Schema, TEXT};
use tantivy::{Index, Term, doc};

const QUERIES: &[&str] = &["ete", "été", "oeuvre", "œuvre", "reunion", "l'été", "l’été", "lundi", "a"];

fn fts5(raw: bool) -> Vec<(String, String)> {
    let db = Connection::open_in_memory().unwrap();
    db.execute_batch("CREATE VIRTUAL TABLE fts USING fts5(body, tokenize='unicode61 remove_diacritics 2')").unwrap();
    let text = if raw { cont52_nfd() } else { fold(&cont52_nfd()) };
    db.execute("INSERT INTO fts(rowid, body) VALUES (1, ?1)", params![text]).unwrap();
    QUERIES
        .iter()
        .map(|q| {
            let m = if raw {
                // What a naive client sends: the user's words, quoted.
                q.split(['\'', '’']).filter(|w| !w.is_empty()).map(|w| format!("\"{w}\"")).collect::<Vec<_>>().join(" AND ")
            } else {
                query_terms(q).iter().map(|w| format!("\"{w}\"")).collect::<Vec<_>>().join(" AND ")
            };
            let r = if m.is_empty() {
                "no terms (fine)".to_owned()
            } else {
                match db.query_row("SELECT count(*) FROM fts WHERE fts MATCH ?1", params![m], |r| r.get::<_, i64>(0)) {
                    Ok(1) => "found".into(),
                    Ok(_) => "NOT found".into(),
                    Err(e) => format!("error: {e}"),
                }
            };
            (q.to_string(), r)
        })
        .collect()
}

fn tantivy() -> Vec<(String, String)> {
    let mut b = Schema::builder();
    let body = b.add_text_field("body", TEXT);
    let index = Index::create_in_ram(b.build());
    let mut w = index.writer_with_num_threads(1, 15_000_000).unwrap();
    w.add_document(doc!(body => fold(&cont52_nfd()))).unwrap();
    w.commit().unwrap();
    let s = index.reader().unwrap().searcher();
    QUERIES
        .iter()
        .map(|q| {
            let t = query_terms(q);
            let r = if t.is_empty() {
                "no terms (fine)".to_owned()
            } else {
                let qq = BooleanQuery::intersection(t.iter().map(|w| Box::new(TermQuery::new(Term::from_field_text(body, w), IndexRecordOption::Basic)) as Box<dyn Query>).collect());
                if s.search(&qq, &Count).unwrap() == 1 { "found".into() } else { "NOT found".into() }
            };
            (q.to_string(), r)
        })
        .collect()
}

fn main() {
    println!("stored (NFD): {:?}", cont52_nfd());
    println!("folded: {:?}", fold(&cont52_nfd()));
    let (a, b, c) = (fts5(false), tantivy(), fts5(true));
    println!("| query | FTS5 + our folding | tantivy + our folding | FTS5 alone on NFD |");
    for i in 0..QUERIES.len() {
        println!("| `{}` | {} | {} | {} |", a[i].0, a[i].1, b[i].1, c[i].1);
    }
}
