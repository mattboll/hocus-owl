//! The search index (ticket 2.7): one folding for what is indexed and what
//! is searched (CONT-52), only the visible text, written in the message's
//! transaction, attachments' text later; read through Sprint 4's query.

use std::num::NonZeroU32;
use std::os::unix::process::ExitStatusExt;
use std::time::{Duration, Instant};

use owl_store::{
    Address, AddressRole, Apart, Audience, Content, FOLD_VERSION, Listed, NewAttachment,
    NewMessage, Results, Step, Store, TextStatus, fold,
};
use owl_types::{AgentsRead, GmMsgId, Uid, UidValidity};
use unicode_normalization::UnicodeNormalization;

use crate::common::{Bench, Mail, Writer, assert_consistent, clock, search};
use crate::corpus::Corpus;

const CONT_52: &str = "Réunion à l’été chez Œuvre & Cie, jusqu’à lundi";

fn put(
    store: &mut Store,
    raw: &[u8],
    date: i64,
    subject: &str,
    visible: &str,
) -> owl_types::LocalId {
    store
        .put(&NewMessage {
            content: owl_store::Content::Full(raw),
            internal_date: date,
            subject: subject.to_owned(),
            visible_text: visible.to_owned(),
            ..NewMessage::default()
        })
        .unwrap()
        .id()
}

/// The conversations found, by their newest message, newest first.
fn newest(found: &Results) -> Vec<owl_types::LocalId> {
    found.page.iter().map(|c| c.newest).collect()
}

#[test]
fn cont_52s_sentence_in_nfd_is_found() {
    let nfd: String = CONT_52.nfd().collect();
    assert_ne!(nfd, CONT_52, "the sentence must be stored decomposed");
    let bench = Bench::new();
    let mut store = bench.open();
    put(&mut store, nfd.as_bytes(), 1, "Planning", &nfd);
    put(&mut store, b"other", 2, "Autre chose", "Rien à voir, mardi");
    for input in [
        "ete",
        "été",
        "oeuvre",
        "œuvre",
        "reunion",
        "l'été",
        "l’été",
        "lundi",
    ] {
        let found = search(&store, input, 10);
        assert_eq!(found.messages, 1, "`{input}` does not find the sentence");
        assert_eq!(
            found.page[0].subject.as_deref(),
            Some("Planning"),
            "`{input}`"
        );
        // The same, typed in NFD.
        let typed: String = input.nfd().collect();
        assert_eq!(search(&store, &typed, 10).messages, 1, "`{input}` in NFD");
    }
    // A lone letter, an elided article alone, FTS5's own syntax: refused
    // in words by the query language, or searched for, never an error of
    // the index.
    for input in [
        "a",
        "l'",
        "\"",
        "*",
        "NOT",
        "a AND",
        "(",
        "-x",
        "\"unclosed phrase",
        "^",
    ] {
        if let Ok(query) = owl_query::parse(input, clock()) {
            store
                .query(&query, &Audience::User, 10, None)
                .unwrap_or_else(|e| panic!("`{input}` failed: {e}"));
        }
    }
    assert_eq!(
        fold("Œuvre ÆSIR Straße l’été"),
        "oeuvre aesir strasse l ete"
    );
}

#[test]
fn a_hidden_word_finds_nothing() {
    let bench = Bench::new();
    let mut store = bench.open();
    // The raw bytes hold a word no reader sees; the caller gives the
    // visible text without it.
    let raw = b"Content-Type: text/html\r\n\r\n<p>Bonjour</p><span style=\"display:none\">motcache</span>";
    put(&mut store, raw, 1, "Newsletter", "Bonjour");
    assert_eq!(search(&store, "bonjour", 10).messages, 1);
    assert_eq!(search(&store, "motcache", 10).messages, 0);
    assert_eq!(search(&store, "motc*", 10).messages, 0);
}

#[test]
fn words_prefixes_and_phrases_newest_first() {
    let bench = Bench::new();
    let mut store = bench.open();
    let old = put(
        &mut store,
        b"1",
        1_000,
        "Facture de mars",
        "La revue de sprint est lundi.",
    );
    let new = put(
        &mut store,
        b"2",
        3_000,
        "Facturation",
        "Sprint revue, de la facture.",
    );
    let mid = put(&mut store, b"3", 2_000, "Factures", "Rien.");

    let found = search(&store, "fact*", 10);
    assert_eq!(found.messages, 3);
    assert_eq!(newest(&found), [new, mid, old], "newest first");
    assert_eq!(found.page[0].date, 3_000);

    // The count is every hit; the page stops at the limit.
    let found = search(&store, "fact*", 2);
    assert_eq!((found.messages, found.page.len()), (3, 2));

    // Words: each must be there, anywhere.
    assert_eq!(search(&store, "facture", 10).messages, 2);
    assert_eq!(search(&store, "revue sprint", 10).messages, 2);
    // A phrase: in that order, together.
    assert_eq!(newest(&search(&store, "\"revue de sprint\"", 10)), [old]);
    // A word cut by punctuation stays a phrase.
    assert_eq!(search(&store, "sprint-revue", 10).messages, 1);
}

#[test]
fn attachment_text_added_later_finds_its_message() {
    let bench = Bench::new();
    let mut store = bench.open();
    let id = store
        .put(&NewMessage {
            content: owl_store::Content::Full(b"with an attachment"),
            internal_date: 1,
            subject: "Le diagnostic".to_owned(),
            attachments: vec![NewAttachment {
                part: "2".to_owned(),
                name: Some("diagnostic-énergie.pdf".to_owned()),
                mime_type: "application/pdf".to_owned(),
                size: 12_000,
            }],
            ..NewMessage::default()
        })
        .unwrap()
        .id();
    // Its name is indexed with the mail; its text is not read yet.
    assert_eq!(search(&store, "energie", 10).messages, 1);
    assert_eq!(search(&store, "thermique", 10).messages, 0);

    let (attachment, part) = store.attachments_of(id).unwrap().remove(0);
    assert_eq!(part, "2");
    // The worker's queue holds it until its status is set.
    let pending = store.next_pending_attachment().unwrap().unwrap();
    assert_eq!((pending.id, pending.message), (attachment, id));
    store
        .set_attachment_text(
            attachment,
            TextStatus::Text,
            Some("Bilan thermique, classe énergétique D"),
            Apart::default(),
        )
        .unwrap();
    assert_eq!(newest(&search(&store, "thermique", 10)), [id]);
    assert_eq!(search(&store, "energetique", 10).messages, 1);
    // A word of the mail and a word of its attachment: one hit.
    assert_eq!(search(&store, "diagnostic thermique", 10).messages, 1);
    assert_eq!(store.next_pending_attachment().unwrap(), None);

    // Extracted again: the old text leaves the index.
    store
        .set_attachment_text(
            attachment,
            TextStatus::Text,
            Some("Autre texte"),
            Apart::default(),
        )
        .unwrap();
    assert_eq!(search(&store, "thermique", 10).messages, 0);
    assert_eq!(search(&store, "autre", 10).messages, 1);
    store
        .set_attachment_text(attachment, TextStatus::Bomb, None, Apart::default())
        .unwrap();
    assert_eq!(search(&store, "autre", 10).messages, 0);
    assert_eq!(search(&store, "diagnostic", 10).messages, 1);
}

#[test]
fn a_message_killed_before_commit_is_neither_stored_nor_indexed() {
    let bench = Bench::new();
    let (status, _) = Writer {
        from: 1,
        count: 3,
        fetch: false,
        fault: Some(format!("{}:kill:3", Step::InTransaction.name())),
        file_size_limit: None,
        bench: &bench,
    }
    .run();
    assert_eq!(status.signal(), Some(9));
    let after = assert_consistent(&bench);
    assert_eq!(after.rows, 2);
    let store = bench.open();
    assert_eq!(search(&store, &Mail::new(3).token(), 10).messages, 0);
    assert_eq!(search(&store, &Mail::new(2).token(), 10).messages, 1);
    assert_eq!(search(&store, "bonjour", 10).messages, 2);
}

#[test]
fn the_folding_is_recorded() {
    let bench = Bench::new();
    drop(bench.open());
    let recorded: i64 = bench
        .sql()
        .query_row("SELECT fold_version FROM meta", [], |r| r.get(0))
        .unwrap();
    assert_eq!(recorded, FOLD_VERSION);
}

/// Spike 9's corpus of `n` messages in `bench`'s store, as the copy's
/// first phase writes them, with the text the second would add: what the
/// budgets run on. How long it took.
pub(crate) fn spike_9_store(bench: &Bench, corpus: &Corpus, n: u64) -> (Store, Duration) {
    let mut store = bench.open();
    store
        .mailboxes_listed(&[Listed {
            name: "[Gmail]/All Mail",
            special_use: Some("\\All"),
            synced: true,
        }])
        .unwrap();
    let validity = UidValidity(NonZeroU32::new(1).unwrap());
    // Checked by the rules as the writer stores them, one in a hundred
    // set apart: what an agent's search reads.
    store.set_apart_version(1).unwrap();
    let started = Instant::now();
    let mut first = 1;
    while first <= n {
        let last = (first + 1_999).min(n);
        let mails: Vec<_> = (first..=last).map(|i| corpus.msg(i)).collect();
        // Their headers and text, one transaction a batch: what the copy's
        // first phase writes, with the text the second would add.
        let batch: Vec<NewMessage<'_>> = mails
            .iter()
            .map(|m| NewMessage {
                content: Content::Headers { size: 10_000 },
                gm_msgid: Some(GmMsgId(m.id)),
                // Conversations of three.
                gm_thrid: Some(m.id.div_ceil(3)),
                internal_date: m.date,
                subject: m.subject.clone(),
                sender: m.from_name.clone(),
                flags: if m.unread {
                    Vec::new()
                } else {
                    vec!["\\Seen".to_owned()]
                },
                locations: vec![Uid {
                    mailbox: "[Gmail]/All Mail".to_owned(),
                    validity,
                    uid: NonZeroU32::new(m.id as u32).unwrap(),
                }],
                addresses: vec![
                    Address {
                        role: AddressRole::From,
                        name: Some(m.from_name.clone()),
                        address: m.from_addr.clone(),
                    },
                    Address {
                        role: AddressRole::To,
                        name: None,
                        address: m.to.clone(),
                    },
                ],
                attachments: if m.att_names.is_empty() {
                    Vec::new()
                } else {
                    vec![NewAttachment {
                        part: "2".to_owned(),
                        name: Some(m.att_names.clone()),
                        mime_type: "application/pdf".to_owned(),
                        size: 50_000,
                    }]
                },
                visible_text: m.body.clone(),
                apart: Apart {
                    reasons: u8::from(m.id % 100 == 0),
                    version: 1,
                },
                ..NewMessage::default()
            })
            .collect();
        let puts = store.put_headers(&batch, None).unwrap();
        for (m, put) in mails.iter().zip(puts) {
            if !m.att_text.is_empty() {
                let (attachment, _) = store.attachments_of(put.id()).unwrap().remove(0);
                let checked = Apart {
                    reasons: 0,
                    version: 1,
                };
                store
                    .set_attachment_text(attachment, TextStatus::Text, Some(&m.att_text), checked)
                    .unwrap();
            }
        }
        first = last + 1;
    }
    (store, started.elapsed())
}

/// The search's budget (search-mcp.md, section 3; decision 0004), the
/// user's and an agent's (#51): a common word, its counts and first page,
/// under 100 ms at 150,000 messages and under 300 ms at a million, warm, on
/// spike 9's corpus. A benchmark, run
/// on purpose, on a quiet machine:
///
/// ```sh
/// OWL_BUDGET_MESSAGES=150000 taskset -c 0-3 cargo nextest run -p owl-store \
///     search::budget --run-ignored only --no-capture
/// ```
#[test]
#[ignore = "a benchmark, run on purpose"]
fn budget() {
    let n: u64 = std::env::var("OWL_BUDGET_MESSAGES")
        .ok()
        .and_then(|v| v.parse().ok())
        .unwrap_or(150_000);
    let corpus = Corpus::new();
    let bench = Bench::new();
    let (store, indexed) = spike_9_store(&bench, &corpus, n);
    bench
        .sql()
        .execute_batch("PRAGMA wal_checkpoint(TRUNCATE);")
        .unwrap();
    let size = std::fs::metadata(bench.dir.join("store.sqlite"))
        .unwrap()
        .len();
    println!(
        "{n} messages stored and indexed in {:.1} s; store.sqlite {} MB",
        indexed.as_secs_f64(),
        size / 1_000_000
    );

    let agent = Audience::Agent {
        read: AgentsRead::AllButSetApart,
        mask: 0b11,
        senders: Vec::new(),
    };
    let rare = corpus.fr_word(100_000).to_owned();
    let searches: [(&str, &str, &Audience); 10] = [
        ("one word, common", "facture", &Audience::User),
        ("one word, rare", &rare, &Audience::User),
        ("a prefix", "fact*", &Audience::User),
        ("a phrase", "\"revue de sprint\"", &Audience::User),
        (
            "from: before: and a word",
            "from:lenoir before:2024 devis",
            &Audience::User,
        ),
        ("is:unread and a word", "is:unread facture", &Audience::User),
        ("no word, a year", "after:2025 before:2026", &Audience::User),
        ("two words, either", "facture OR devis", &Audience::User),
        (
            "a word, then unread or a prefix",
            "devis (is:unread OR fact*)",
            &Audience::User,
        ),
        ("one word, common, an agent", "facture", &agent),
    ];
    let mut common = Duration::ZERO;
    let mut agent_time = Duration::ZERO;
    for (what, input, audience) in searches {
        let query = owl_query::parse(input, clock()).unwrap();
        let mut times = Vec::new();
        let mut found = None;
        // One to warm the cache, then nine.
        for _ in 0..10 {
            let start = Instant::now();
            let results = store.query(&query, audience, 50, None).unwrap();
            times.push(start.elapsed());
            assert!(results.page.len() <= 50);
            found = Some((results.conversations, results.messages));
        }
        times.remove(0);
        times.sort();
        let (conversations, messages) = found.unwrap();
        println!(
            "{what} ({input}): {conversations} conversations, {messages} messages; \
             p50 {:.1} ms, max {:.1} ms",
            times[4].as_secs_f64() * 1e3,
            times[8].as_secs_f64() * 1e3
        );
        match what {
            "one word, common" => common = times[4],
            "one word, common, an agent" => agent_time = times[4],
            _ => {}
        }
    }
    let bound = Duration::from_millis(if n <= 150_000 { 100 } else { 300 });
    assert!(
        common < bound,
        "a common word took {common:?} at {n} messages: over {bound:?}"
    );
    assert!(
        agent_time < bound,
        "an agent's common word took {agent_time:?} at {n} messages: over {bound:?}"
    );
}
