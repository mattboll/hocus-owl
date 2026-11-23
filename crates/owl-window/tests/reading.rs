//! The stores, read-only (window-reading.md, section 2): a session of
//! reading leaves the store's files as they were, byte for byte; a file
//! altered on disk is reported, and the background process marks it.

use std::collections::BTreeMap;
use std::fs;
use std::path::Path;
use std::time::{Duration, Instant};

use owl_store::MessageState;
use owl_window::link::LinkEvent;
use owl_window::stores::{Raw, Store, raw};

use crate::common::{Bench, Linked, WAIT, id};

const TRAVAIL: &str = "alex.martin@ondine.example";

/// Every file under `dir`, by its hash; but SQLite's shared-memory index,
/// which readers of a WAL database write by design, and an empty WAL, which
/// SQLite makes for a reader when none is there (no page written).
fn files(dir: &Path) -> BTreeMap<String, String> {
    let mut out = BTreeMap::new();
    let mut todo = vec![dir.to_owned()];
    while let Some(folder) = todo.pop() {
        for entry in fs::read_dir(&folder).unwrap() {
            let path = entry.unwrap().path();
            if path.is_dir() {
                todo.push(path);
            } else {
                let bytes = fs::read(&path).unwrap();
                let name = path.to_string_lossy();
                if name.ends_with("-shm") || (name.ends_with("-wal") && bytes.is_empty()) {
                    continue;
                }
                let hash = owl_store::hash_of(&bytes).to_string();
                let name = path
                    .strip_prefix(dir)
                    .unwrap()
                    .to_string_lossy()
                    .into_owned();
                out.insert(name, hash);
            }
        }
    }
    out
}

#[tokio::test]
async fn a_session_of_reading_leaves_the_store_as_it_was() {
    let bench = Bench::new();
    let ids = bench.seed_world("travail", TRAVAIL);
    let dir = bench.store_dir("travail");
    let before = files(&dir);
    assert!(before.contains_key("store.sqlite"));

    let store = Store::open(id("travail"), dir.clone()).await.unwrap();
    for message in &ids {
        assert!(
            matches!(raw(&store, None, *message).await, Raw::Whole(_)),
            "message {}",
            message.0
        );
    }
    let (count, found) = store
        .read(|reader| {
            (
                reader.count().unwrap(),
                reader
                    .query(
                        &owl_query::parse("devis", owl_query::Clock::at(0, 0)).unwrap(),
                        &owl_store::Audience::User,
                        50,
                        None,
                    )
                    .unwrap()
                    .page
                    .len(),
            )
        })
        .await
        .unwrap();
    assert_eq!(count, ids.len() as u64);
    assert!(found > 0);
    store
        .read(|reader| {
            reader.inbox_unread().unwrap();
            reader.last_seq().unwrap();
        })
        .await
        .unwrap();
    drop(store);

    assert_eq!(files(&dir), before);
}

#[tokio::test]
async fn a_file_altered_on_disk_is_reported_and_marked() {
    let mut bench = Bench::new();
    bench.configure_world();
    let ids = bench.seed_world("travail", TRAVAIL);
    // The first message's file, altered as a failing disk would.
    let first = owl_bench::fixture_messages("world/travail").remove(0);
    let hash = owl_store::hash_of(&fs::read(first).unwrap()).to_string();
    let blob = bench
        .store_dir("travail")
        .join("blobs")
        .join(&hash[..2])
        .join(format!("{hash}.zst"));
    let mut bytes = fs::read(&blob).unwrap();
    let middle = bytes.len() / 2;
    bytes[middle] ^= 0xFF;
    fs::write(&blob, bytes).unwrap();

    let _daemon = bench.start_daemon().await;
    let mut link = Linked::start(bench.setup());
    let connection = link
        .until(|e| match e {
            LinkEvent::Connected(c) => Some(c.clone()),
            _ => None,
        })
        .await;
    let store = Store::open(id("travail"), bench.store_dir("travail"))
        .await
        .unwrap();
    assert_eq!(
        raw(&store, Some(&connection.client), ids[0]).await,
        Raw::Damaged
    );
    // The background process checked it again and marked it.
    let deadline = Instant::now() + WAIT;
    loop {
        let message = ids[0];
        let state = store
            .read(move |reader| reader.message_state(message).unwrap())
            .await
            .unwrap();
        if state == Some(MessageState::Damaged) {
            break;
        }
        assert!(Instant::now() < deadline, "not marked damaged: {state:?}");
        tokio::time::sleep(Duration::from_millis(20)).await;
    }
    // The others read whole.
    assert!(matches!(raw(&store, None, ids[1]).await, Raw::Whole(_)));
}
