//! Spike 9: the same synthetic corpus indexed by SQLite FTS5 and by tantivy;
//! size, insert rate and the latency of the mockup's searches.
//!
//! bench9 gen <n>                time to generate and fold the corpus alone
//! bench9 fts5 <n> <dir>         build, measure, query
//! bench9 tantivy <n> <dir>      build, measure, query
//! bench9 query-fts5 <dir>       query an existing index
//! bench9 query-tantivy <dir>

use owl_spike_store::corpus::{Corpus, Msg};
use owl_spike_store::text::{fold, query_terms};
use rusqlite::{Connection, params};
use std::path::Path;
use std::time::Instant;
use tantivy::collector::{Count, TopDocs};
use tantivy::query::{BooleanQuery, Occur, PhraseQuery, Query, RangeQuery, RegexQuery, TermQuery};
use tantivy::schema::{FAST, Field, INDEXED, IndexRecordOption, STORED, Schema, TEXT};
use tantivy::{Index, Order, Term, doc};

/// 2024-01-01, for `before:`.
const BEFORE: i64 = 1_704_067_200;

fn dir_size(p: &Path) -> u64 {
    let mut n = 0;
    for e in std::fs::read_dir(p).unwrap() {
        let e = e.unwrap();
        let m = e.metadata().unwrap();
        n += if m.is_dir() { dir_size(&e.path()) } else { m.len() };
    }
    n
}

fn rss_mb() -> u64 {
    let s = std::fs::read_to_string("/proc/self/status").unwrap_or_default();
    s.lines().find(|l| l.starts_with("VmHWM")).and_then(|l| l.split_whitespace().nth(1)).and_then(|v| v.parse::<u64>().ok()).unwrap_or(0) / 1024
}

struct Folded {
    subject: String,
    from: String,
    to: String,
    body: String,
    att_names: String,
    att_text: String,
}

fn folded(m: &Msg) -> Folded {
    Folded { subject: fold(&m.subject), from: fold(&m.from()), to: fold(&m.to), body: fold(&m.body), att_names: fold(&m.att_names), att_text: fold(&m.att_text) }
}

/// The searches of the mockup, and a rare word.
fn searches(c: &Corpus) -> Vec<(&'static str, String)> {
    vec![
        ("one word, common (facture)", "facture".into()),
        ("one word, rare (rank 100,000)", c.fr_word(100_000).to_owned()),
        ("prefix (fact*)", "fact*".into()),
        ("phrase (\"revue de sprint\")", "\"revue de sprint\"".into()),
        ("from:lenoir before:2024 devis", "from:lenoir before:2024 devis".into()),
    ]
}

fn stats(mut v: Vec<f64>) -> (f64, f64, f64) {
    let first = v[0];
    v.sort_by(|a, b| a.partial_cmp(b).unwrap());
    (first, v[v.len() / 2], v[(v.len() * 95) / 100])
}

// ---------------------------------------------------------------- FTS5

fn fts5_open(dir: &Path) -> Connection {
    std::fs::create_dir_all(dir).unwrap();
    let db = Connection::open(dir.join("index.sqlite")).unwrap();
    db.execute_batch(
        "PRAGMA journal_mode=WAL; PRAGMA synchronous=NORMAL; PRAGMA cache_size=-200000;
         CREATE TABLE IF NOT EXISTS messages(id INTEGER PRIMARY KEY, date INTEGER, from_addr TEXT, unread INTEGER, has_att INTEGER);
         CREATE INDEX IF NOT EXISTS messages_date ON messages(date);
         CREATE VIRTUAL TABLE IF NOT EXISTS fts USING fts5(subject, from_, to_, body, att_names, att_text,
             content='', contentless_delete=1, tokenize='unicode61 remove_diacritics 2');",
    )
    .unwrap();
    db
}

fn fts5_build(n: u64, dir: &Path) {
    let c = Corpus::new();
    let mut db = fts5_open(dir);
    let t = Instant::now();
    let mut text = 0usize;
    let mut id = 1u64;
    while id <= n {
        let tx = db.transaction().unwrap();
        {
            let mut m_ins = tx.prepare_cached("INSERT INTO messages(id, date, from_addr, unread, has_att) VALUES (?1, ?2, ?3, ?4, ?5)").unwrap();
            let mut f_ins = tx.prepare_cached("INSERT INTO fts(rowid, subject, from_, to_, body, att_names, att_text) VALUES (?1, ?2, ?3, ?4, ?5, ?6, ?7)").unwrap();
            for _ in 0..10_000 {
                if id > n {
                    break;
                }
                let m = c.msg(id);
                text += m.text_bytes();
                let f = folded(&m);
                m_ins.execute(params![id as i64, m.date, m.from_addr, m.unread, !m.att_names.is_empty()]).unwrap();
                f_ins.execute(params![id as i64, f.subject, f.from, f.to, f.body, f.att_names, f.att_text]).unwrap();
                id += 1;
            }
        }
        tx.commit().unwrap();
        if id % 100_000 == 1 {
            eprintln!("fts5 {} {:.0}s", id - 1, t.elapsed().as_secs_f64());
        }
    }
    db.execute_batch("PRAGMA wal_checkpoint(TRUNCATE)").unwrap();
    let secs = t.elapsed().as_secs_f64();
    let opt = Instant::now();
    db.execute_batch("INSERT INTO fts(fts) VALUES('optimize'); PRAGMA wal_checkpoint(TRUNCATE)").unwrap();
    let opt = opt.elapsed().as_secs_f64();
    let fts: i64 = db.query_row("SELECT sum(pgsize) FROM dbstat WHERE name LIKE 'fts%'", [], |r| r.get(0)).unwrap_or(-1);
    println!("fts5 n={n} text_mb={} build_s={secs:.0} msgs_per_s={:.0} optimize_s={opt:.0} file_mb={} fts_mb={} peak_rss_mb={}", text >> 20, n as f64 / secs, dir_size(dir) >> 20, fts >> 20, rss_mb());
    drop(db);
    fts5_query(dir);
}

fn fts5_match(q: &str) -> (String, Option<String>) {
    // Operators to SQL, words to FTS5, the same folding as the index.
    let (mut words, mut from) = (Vec::new(), None);
    for part in q.split_whitespace() {
        if let Some(v) = part.strip_prefix("from:") {
            from = Some(fold(v).trim().to_owned());
        } else if part.starts_with("before:") {
        } else {
            words.push(part.to_owned());
        }
    }
    let joined = words.join(" ");
    let m = if joined.starts_with('"') {
        format!("\"{}\"", query_terms(&joined).join(" "))
    } else if let Some(p) = joined.strip_suffix('*') {
        format!("{}*", fold(p).trim())
    } else {
        query_terms(&joined).join(" AND ")
    };
    let m = match &from {
        Some(f) => format!("from_ : {f} AND {m}"),
        None => m,
    };
    (m, q.contains("before:").then(|| BEFORE.to_string()))
}

fn fts5_query(dir: &Path) {
    let db = fts5_open(dir);
    let c = Corpus::new();
    for (name, q) in searches(&c) {
        let (m, before) = fts5_match(&q);
        let mut times = Vec::new();
        let (mut hits, mut top) = (0i64, 0usize);
        for _ in 0..21 {
            let t = Instant::now();
            let before_v: i64 = before.as_deref().map(|b| b.parse().unwrap()).unwrap_or(i64::MAX);
            hits = db.query_row("SELECT count(*) FROM messages WHERE date < ?2 AND id IN (SELECT rowid FROM fts WHERE fts MATCH ?1)", params![m, before_v], |r| r.get(0)).unwrap();
            let mut st = db.prepare_cached("SELECT id FROM messages WHERE date < ?2 AND id IN (SELECT rowid FROM fts WHERE fts MATCH ?1) ORDER BY date DESC LIMIT 50").unwrap();
            top = st.query_map(params![m, before_v], |r| r.get::<_, i64>(0)).unwrap().count();
            times.push(t.elapsed().as_secs_f64() * 1000.0);
        }
        let (first, p50, p95) = stats(times);
        println!("fts5 | {name} | hits={hits} top={top} | first={first:.1}ms p50={p50:.1}ms p95={p95:.1}ms | match: {m}");
    }
}

// ---------------------------------------------------------------- tantivy

struct F {
    subject: Field,
    from: Field,
    to: Field,
    body: Field,
    att_names: Field,
    att_text: Field,
    date: Field,
    id: Field,
}

fn schema() -> (Schema, F) {
    let mut b = Schema::builder();
    let f = F {
        subject: b.add_text_field("subject", TEXT),
        from: b.add_text_field("from", TEXT),
        to: b.add_text_field("to", TEXT),
        body: b.add_text_field("body", TEXT),
        att_names: b.add_text_field("att_names", TEXT),
        att_text: b.add_text_field("att_text", TEXT),
        date: b.add_i64_field("date", INDEXED | FAST),
        id: b.add_u64_field("id", FAST | STORED),
    };
    (b.build(), f)
}

fn tantivy_build(n: u64, dir: &Path) {
    std::fs::create_dir_all(dir).unwrap();
    let (s, f) = schema();
    let index = Index::create_in_dir(dir, s).unwrap();
    let mut w = index.writer_with_num_threads(4, 1_000_000_000).unwrap();
    let c = Corpus::new();
    let t = Instant::now();
    let mut text = 0usize;
    for id in 1..=n {
        let m = c.msg(id);
        text += m.text_bytes();
        let x = folded(&m);
        w.add_document(doc!(f.subject => x.subject, f.from => x.from, f.to => x.to, f.body => x.body, f.att_names => x.att_names, f.att_text => x.att_text, f.date => m.date, f.id => id))
            .unwrap();
        if id % 100_000 == 0 {
            w.commit().unwrap();
            eprintln!("tantivy {id} {:.0}s", t.elapsed().as_secs_f64());
        }
    }
    w.commit().unwrap();
    w.wait_merging_threads().unwrap();
    let secs = t.elapsed().as_secs_f64();
    println!("tantivy n={n} text_mb={} build_s={secs:.0} msgs_per_s={:.0} dir_mb={} peak_rss_mb={}", text >> 20, n as f64 / secs, dir_size(dir) >> 20, rss_mb());
    tantivy_query(dir);
}

fn tantivy_query(dir: &Path) {
    let index = Index::open_in_dir(dir).unwrap();
    let schema = index.schema();
    let fld = |n: &str| schema.get_field(n).unwrap();
    let all = ["subject", "from", "to", "body", "att_names", "att_text"].map(fld);
    let reader = index.reader().unwrap();
    let searcher = reader.searcher();
    println!("tantivy segments={}", searcher.segment_readers().len());
    let any = |w: &str| -> Box<dyn Query> {
        Box::new(BooleanQuery::union(all.iter().map(|f| Box::new(TermQuery::new(Term::from_field_text(*f, w), IndexRecordOption::Basic)) as Box<dyn Query>).collect()))
    };
    let c = Corpus::new();
    for (name, q) in searches(&c) {
        let query: Box<dyn Query> = if q.starts_with('"') {
            let terms = query_terms(&q);
            Box::new(BooleanQuery::union(
                [fld("subject"), fld("body")]
                    .iter()
                    .map(|f| Box::new(PhraseQuery::new(terms.iter().map(|t| Term::from_field_text(*f, t)).collect())) as Box<dyn Query>)
                    .collect(),
            ))
        } else if let Some(p) = q.strip_suffix('*') {
            let p = fold(p).trim().to_owned();
            Box::new(BooleanQuery::union(all.iter().map(|f| Box::new(RegexQuery::from_pattern(&format!("{p}.*"), *f).unwrap()) as Box<dyn Query>).collect()))
        } else if q.starts_with("from:") {
            let date = fld("date");
            Box::new(BooleanQuery::new(vec![
                (Occur::Must, Box::new(TermQuery::new(Term::from_field_text(fld("from"), "lenoir"), IndexRecordOption::Basic)) as Box<dyn Query>),
                (Occur::Must, Box::new(RangeQuery::new(std::ops::Bound::Unbounded, std::ops::Bound::Excluded(Term::from_field_i64(date, BEFORE))))),
                (Occur::Must, any("devis")),
            ]))
        } else {
            any(&query_terms(&q)[0])
        };
        let mut times = Vec::new();
        let (mut hits, mut top) = (0usize, 0usize);
        for _ in 0..21 {
            let t = Instant::now();
            let (n, docs) = searcher.search(&*query, &(Count, TopDocs::with_limit(50).order_by_fast_field::<i64>("date", Order::Desc))).unwrap();
            hits = n;
            top = docs.len();
            times.push(t.elapsed().as_secs_f64() * 1000.0);
        }
        let (first, p50, p95) = stats(times);
        println!("tantivy | {name} | hits={hits} top={top} | first={first:.1}ms p50={p50:.1}ms p95={p95:.1}ms");
    }
}

fn main() {
    let a: Vec<String> = std::env::args().collect();
    match a[1].as_str() {
        "gen" => {
            let n: u64 = a[2].parse().unwrap();
            let c = Corpus::new();
            let t = Instant::now();
            let mut text = 0;
            for id in 1..=n {
                let m = c.msg(id);
                let f = folded(&m);
                text += f.body.len() + f.att_text.len() + f.subject.len();
            }
            println!("gen n={n} folded_mb={} s={:.0}", text >> 20, t.elapsed().as_secs_f64());
        }
        "fts5" => fts5_build(a[2].parse().unwrap(), Path::new(&a[3])),
        "tantivy" => tantivy_build(a[2].parse().unwrap(), Path::new(&a[3])),
        "query-fts5" => fts5_query(Path::new(&a[2])),
        "query-tantivy" => tantivy_query(Path::new(&a[2])),
        _ => eprintln!("bench9 gen|fts5|tantivy|query-fts5|query-tantivy"),
    }
}
