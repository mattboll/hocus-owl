//! The search index (ticket 2.7): one folding for what is indexed and what
//! is searched (CONT-52), only the visible text, written in the message's
//! transaction, attachments' text later.

use std::os::unix::process::ExitStatusExt;

use owl_store::{FOLD_VERSION, NewAttachment, NewMessage, Step, Store, TextStatus, fold};
use unicode_normalization::UnicodeNormalization;

use crate::common::{Bench, Mail, Writer, assert_consistent};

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

#[test]
fn cont_52s_sentence_in_nfd_is_found() {
    let nfd: String = CONT_52.nfd().collect();
    assert_ne!(nfd, CONT_52, "the sentence must be stored decomposed");
    let bench = Bench::new();
    let mut store = bench.open();
    put(&mut store, nfd.as_bytes(), 1, "Planning", &nfd);
    put(&mut store, b"other", 2, "Autre chose", "Rien à voir, mardi");
    for query in [
        "ete",
        "été",
        "oeuvre",
        "œuvre",
        "reunion",
        "l'été",
        "l’été",
        "lundi",
    ] {
        let found = store.search(query, 10).unwrap();
        assert_eq!(found.count, 1, "`{query}` does not find the sentence");
        assert_eq!(found.hits[0].subject, "Planning", "`{query}`");
        // The same, typed in NFD.
        let typed: String = query.nfd().collect();
        assert_eq!(
            store.search(&typed, 10).unwrap().count,
            1,
            "`{query}` in NFD"
        );
    }
    // A lone letter, an elided article alone, FTS5's own syntax: no error.
    for query in [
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
        store
            .search(query, 10)
            .unwrap_or_else(|e| panic!("`{query}` failed: {e}"));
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
    assert_eq!(store.search("bonjour", 10).unwrap().count, 1);
    assert_eq!(store.search("motcache", 10).unwrap().count, 0);
    assert_eq!(store.search("motc*", 10).unwrap().count, 0);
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

    let found = store.search("fact*", 10).unwrap();
    assert_eq!(found.count, 3);
    let order: Vec<_> = found.hits.iter().map(|h| h.id).collect();
    assert_eq!(order, [new, mid, old], "newest first");
    assert_eq!(found.hits[0].internal_date, 3_000);

    // The count is every hit; the list stops at the limit.
    let found = store.search("fact*", 2).unwrap();
    assert_eq!((found.count, found.hits.len()), (3, 2));

    // Words: each must be there, anywhere.
    assert_eq!(store.search("facture", 10).unwrap().count, 2);
    assert_eq!(store.search("revue sprint", 10).unwrap().count, 2);
    // A phrase: in that order, together.
    let found = store.search("\"revue de sprint\"", 10).unwrap();
    assert_eq!(found.hits.iter().map(|h| h.id).collect::<Vec<_>>(), [old]);
    // A phrase's last word as a prefix.
    assert_eq!(store.search("\"revue de spr\"*", 10).unwrap().count, 1);
    // A word cut by punctuation stays a phrase.
    assert_eq!(store.search("sprint-revue", 10).unwrap().count, 1);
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
    assert_eq!(store.search("energie", 10).unwrap().count, 1);
    assert_eq!(store.search("thermique", 10).unwrap().count, 0);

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
        )
        .unwrap();
    let found = store.search("thermique", 10).unwrap();
    assert_eq!((found.count, found.hits[0].id), (1, id));
    assert_eq!(store.search("energetique", 10).unwrap().count, 1);
    // A word of the mail and a word of its attachment: one hit.
    assert_eq!(store.search("diagnostic thermique", 10).unwrap().count, 1);
    assert_eq!(store.next_pending_attachment().unwrap(), None);

    // Extracted again: the old text leaves the index.
    store
        .set_attachment_text(attachment, TextStatus::Text, Some("Autre texte"))
        .unwrap();
    assert_eq!(store.search("thermique", 10).unwrap().count, 0);
    assert_eq!(store.search("autre", 10).unwrap().count, 1);
    store
        .set_attachment_text(attachment, TextStatus::Bomb, None)
        .unwrap();
    assert_eq!(store.search("autre", 10).unwrap().count, 0);
    assert_eq!(store.search("diagnostic", 10).unwrap().count, 1);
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
    assert_eq!(store.search(&Mail::new(3).token(), 10).unwrap().count, 0);
    assert_eq!(store.search(&Mail::new(2).token(), 10).unwrap().count, 1);
    assert_eq!(store.search("bonjour", 10).unwrap().count, 2);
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
