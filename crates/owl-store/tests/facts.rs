//! A message's facts (window-reading.md, section 14): committed with its
//! index entry, replaced when a header-only message is made whole; the
//! rescan's walk, newest first, skipping what is done, its changes said
//! once a step; the store's version once the walk reached the oldest.

use owl_facts::{Facts, Fold, VERSION};
use owl_store::{ChangeKind, Content, NewMessage, RescanAt, Store};
use owl_types::LocalId;

use crate::common::{Bench, Mail};

fn newsletter() -> Facts {
    Facts {
        automated: true,
        fold: Some(Fold {
            source: "lettre.colibri.example".to_owned(),
            title: "Lettre de Colibri".to_owned(),
        }),
        ..Facts::default()
    }
}

/// Each message's facts as its columns hold them, and their version.
fn columns(bench: &Bench, id: LocalId) -> (bool, bool, Option<String>, Option<String>, u32) {
    bench
        .sql()
        .query_row(
            "SELECT automated, direct, fold_source, fold_title, facts_version
             FROM messages WHERE id = ?1",
            [id.0],
            |r| Ok((r.get(0)?, r.get(1)?, r.get(2)?, r.get(3)?, r.get(4)?)),
        )
        .unwrap()
}

#[test]
fn facts_come_with_the_message_and_with_its_whole_bytes() {
    let bench = Bench::new();
    let mut store = bench.open();
    let mail = Mail::new(1);
    let headers = NewMessage {
        content: Content::Headers {
            size: mail.raw.len() as u64,
        },
        visible_text: String::new(),
        facts: Some(Facts {
            direct: true,
            ..Facts::default()
        }),
        ..mail.message()
    };
    let id = store.put_headers(&[headers], None).unwrap()[0].id();
    assert_eq!(columns(&bench, id), (false, true, None, None, VERSION));
    // Whole, what its bytes say replaces what its headers said.
    let whole = NewMessage {
        facts: Some(newsletter()),
        ..mail.message()
    };
    store.complete(id, &whole).unwrap();
    assert_eq!(
        columns(&bench, id),
        (
            true,
            false,
            Some("lettre.colibri.example".to_owned()),
            Some("Lettre de Colibri".to_owned()),
            VERSION
        )
    );
    // Not worked out: left to the rescan.
    let later = store.put(&Mail::new(2).message()).unwrap().id();
    assert_eq!(columns(&bench, later), (false, false, None, None, 0));
}

/// Ten messages, three with their facts already: the walk gives the seven
/// others newest first, a page at a time; a step whose facts change
/// something says so once in the change feed; at the oldest, the store's
/// version is the rules'.
#[test]
fn the_rescan_walks_newest_first_and_ends_at_the_rules_version() {
    let bench = Bench::new();
    let mut store = bench.open();
    let mails: Vec<Mail> = (1..=10).map(Mail::new).collect();
    let mut ids = Vec::new();
    for mail in &mails {
        let mut message = mail.message();
        if [2, 5, 9].contains(&mail.n) {
            message.facts = Some(Facts::default());
        }
        ids.push(store.put(&message).unwrap().id());
    }
    assert!(store.facts_left().unwrap());

    let seq = |store: &Store| store.changes_since(0, 1_000).unwrap();
    let before = seq(&store).len();
    let mut seen = Vec::new();
    let mut at: Option<RescanAt> = None;
    loop {
        let page = store.facts_due(at, 3, 2).unwrap();
        assert!(page.to_check.len() <= 2);
        let worked: Vec<(LocalId, Facts)> = page
            .to_check
            .iter()
            .map(|m| {
                seen.push(m.id.0);
                // Odd ones are newsletters; even ones have nothing to say.
                let facts = if m.id.0 % 2 == 1 {
                    newsletter()
                } else {
                    Facts::default()
                };
                (m.id, facts)
            })
            .collect();
        store.set_facts(&worked).unwrap();
        match page.next {
            Some(next) => at = Some(next),
            None => break,
        }
    }
    store.facts_done().unwrap();
    let expected: Vec<i64> = ids
        .iter()
        .rev()
        .map(|id| id.0)
        .filter(|id| ![ids[1].0, ids[4].0, ids[8].0].contains(id))
        .collect();
    assert_eq!(seen, expected);
    for id in &ids {
        assert_eq!(columns(&bench, *id).4, VERSION);
        assert_eq!(
            columns(&bench, *id).0,
            seen.contains(&id.0) && id.0 % 2 == 1
        );
    }
    // Four steps ([10, 8], [7, 6], [4, 3], [1]): the first, its two
    // messages having nothing new to say, said nothing.
    let facts_changes: Vec<_> = seq(&store)[before..]
        .iter()
        .filter(|c| c.what == ChangeKind::Facts)
        .map(|c| c.message)
        .collect();
    assert_eq!(facts_changes, [None, None, None]);
    assert!(!store.facts_left().unwrap());
    assert_eq!(store.facts_due(None, 100, 100).unwrap().to_check, []);
}
