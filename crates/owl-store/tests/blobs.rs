//! Blobs read back with their hash checked, the full check, the free-space
//! reserve, a message seen twice stored once (ticket 2.6).

use owl_store::{
    MessageState, Options, Pause, Put, PutError, ReadError, Reader, Store, StoreState, hash_of,
};

use crate::common::{Bench, Mail, blob_files};

fn blob_path(bench: &Bench, mail: &Mail) -> std::path::PathBuf {
    let hash = hash_of(&mail.raw).to_string();
    bench
        .dir
        .join("blobs")
        .join(&hash[..2])
        .join(format!("{hash}.zst"))
}

#[test]
fn a_blob_reads_back_as_written() {
    let bench = Bench::new();
    let mut store = bench.open();
    for n in [1, 50] {
        let mail = Mail::new(n);
        let id = store.put(&mail.message()).unwrap().id();
        assert_eq!(store.read_raw(id).unwrap(), mail.raw);
        assert!(blob_path(&bench, &mail).is_file());
    }
}

#[test]
fn a_corrupted_blob_is_damaged_never_returned() {
    let bench = Bench::new();
    let mut store = bench.open();
    let (altered, garbled, missing) = (Mail::new(1), Mail::new(2), Mail::new(3));
    let ids: Vec<_> = [&altered, &garbled, &missing, &Mail::new(4)]
        .iter()
        .map(|m| store.put(&m.message()).unwrap().id())
        .collect();
    // Valid zstd of other bytes; not zstd at all; gone.
    std::fs::write(
        blob_path(&bench, &altered),
        zstd_of(b"From: someone else\r\n\r\nother bytes"),
    )
    .unwrap();
    std::fs::write(blob_path(&bench, &garbled), b"not zstd").unwrap();
    std::fs::remove_file(blob_path(&bench, &missing)).unwrap();

    // A reader says so, and cannot mark it.
    let reader = Reader::open(&bench.dir, &bench.account).unwrap();
    assert!(matches!(
        reader.read_raw(ids[1]),
        Err(ReadError::Damaged(_))
    ));
    assert_eq!(
        reader.message_state(ids[1]).unwrap(),
        Some(MessageState::Present)
    );

    // The writer marks it.
    let refused = store.read_raw(ids[0]).unwrap_err();
    assert!(
        matches!(refused, ReadError::Damaged(id) if id == ids[0]),
        "{refused}"
    );
    assert!(refused.to_string().contains("damaged"), "{refused}");
    assert_eq!(
        store.message_state(ids[0]).unwrap(),
        Some(MessageState::Damaged)
    );

    // The full check finds the three.
    let checked = store.check().unwrap();
    assert_eq!(checked.messages, 4);
    assert_eq!(checked.damaged, &ids[..3]);
    assert_eq!((checked.good_blobs, checked.altered_blobs), (1, 2));
    for id in &ids[..3] {
        assert_eq!(
            store.message_state(*id).unwrap(),
            Some(MessageState::Damaged)
        );
        assert!(matches!(store.read_raw(*id), Err(ReadError::Damaged(_))));
    }
    assert_eq!(store.read_raw(ids[3]).unwrap(), Mail::new(4).raw);
}

fn zstd_of(bytes: &[u8]) -> Vec<u8> {
    zstd::encode_all(bytes, 3).unwrap()
}

#[test]
fn under_the_reserve_nothing_is_written() {
    let bench = Bench::new();
    let mut store = Store::open(
        &bench.dir,
        &bench.account,
        Options {
            reserve: u64::MAX / 2,
        },
    )
    .unwrap();
    let refused = store.put(&Mail::new(1).message()).unwrap_err();
    assert!(
        matches!(refused, PutError::Paused(Pause::DiskFull)),
        "{refused}"
    );
    assert_eq!(store.state().to_string(), "paused: disk full");
    assert_eq!(blob_files(&bench.dir), 0);
    assert!(!store.resume_if_space(), "resumed without the reserve free");

    store.set_reserve(0);
    assert!(store.resume_if_space());
    assert_eq!(store.state(), StoreState::Writing);
    store.put(&Mail::new(1).message()).unwrap();
    assert_eq!(store.count().unwrap(), 1);
}

#[test]
fn a_message_seen_twice_is_stored_once() {
    let bench = Bench::new();
    let mut store = bench.open();
    let mail = Mail::new(1);
    let first = store.put(&mail.message()).unwrap();
    assert!(matches!(first, Put::Stored(_)));
    assert_eq!(store.put(&mail.message()).unwrap(), Put::Known(first.id()));
    // Same bytes, another Gmail id: one blob for two rows.
    let mut other = mail.message();
    other.gm_msgid = Some(owl_types::GmMsgId(42));
    other.locations[0].uid = std::num::NonZeroU32::new(9_999).unwrap();
    assert!(matches!(store.put(&other).unwrap(), Put::Stored(_)));
    assert_eq!(store.count().unwrap(), 2);
    assert_eq!(blob_files(&bench.dir), 1);
}
