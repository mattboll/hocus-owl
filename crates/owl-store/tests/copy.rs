//! What the copy asks of the store (ticket 3.4): header-only messages
//! found by their headers, then completed in place and found by their
//! words, never twice; a blob a kill left after its fetch log's row,
//! adopted without a fetch; the ledger's rolling sum across a restart;
//! places gone and re-mapped; the queue; the copy's state.

use std::num::NonZeroU32;
use std::os::unix::process::ExitStatusExt;
use std::process::{Command, Stdio};

use owl_bench::Helper;
use owl_store::faults::{Fault, arm};
use owl_store::{
    Content, CopyPhase, MessageState, NewMessage, Put, ReadError, Step, Store, SyncState,
    TransferKind, WINDOW_SECS, Walk,
};
use owl_types::{LocalId, Uid, UidValidity};

use crate::common::{Bench, Mail, account, assert_consistent, blob_files};

const ALL_MAIL: &str = "[Gmail]/All Mail";

/// Mail `n` as the copy's first phase sees it: its headers only.
fn headers(mail: &Mail) -> NewMessage<'_> {
    NewMessage {
        content: Content::Headers {
            size: mail.raw.len() as u64,
        },
        visible_text: String::new(),
        attachments: Vec::new(),
        fetch: None,
        ..mail.message()
    }
}

fn floor(uid: u32) -> Uid {
    Uid {
        mailbox: ALL_MAIL.to_owned(),
        validity: UidValidity(NonZeroU32::new(7).unwrap()),
        uid: NonZeroU32::new(uid).unwrap(),
    }
}

#[test]
fn a_header_only_message_is_found_then_completed_once() {
    let bench = Bench::new();
    let mut store = bench.open();
    let mails: Vec<Mail> = (1..=3).map(Mail::new).collect();
    let batch: Vec<NewMessage<'_>> = mails.iter().map(headers).collect();
    let puts = store.put_headers(&batch, Some(&floor(1))).unwrap();
    assert!(puts.iter().all(|p| matches!(p, Put::Stored(_))));
    let id = puts[1].id();
    let validity = UidValidity(NonZeroU32::new(7).unwrap());
    assert_eq!(
        store.headers_floor(ALL_MAIL, validity).unwrap(),
        NonZeroU32::new(1)
    );

    // Listed, counted, found by its headers; its words are not here yet.
    assert_eq!(store.count().unwrap(), 3);
    for query in ["Message 2", "ada2", "Lovelace ada2"] {
        let found = store.search(query, 10).unwrap();
        assert_eq!(found.count, 1, "{query}");
        assert_eq!(found.hits[0].id, id, "{query}");
    }
    assert_eq!(store.search("jeton2", 10).unwrap().count, 0);
    assert!(matches!(store.read_raw(id), Err(ReadError::HeadersOnly(_))));
    // The same headers again: known, nothing doubled.
    let again = store.put_headers(&batch[1..2], None).unwrap();
    assert_eq!(again, [Put::Known(id)]);

    // The queue: newest first, cut by count and by bytes.
    let queue = store.queue(None, 200, 20_000_000).unwrap();
    assert_eq!(
        queue.iter().map(|q| q.id).collect::<Vec<_>>(),
        [puts[2].id(), puts[1].id(), puts[0].id()]
    );
    assert_eq!(queue[0].at, floor(3));
    assert_eq!(store.queue(None, 2, 20_000_000).unwrap().len(), 2);
    let one = mails[0].raw.len() as u64;
    assert_eq!(store.queue(None, 200, one).unwrap().len(), 1);
    let since = mails[1].message().internal_date;
    assert_eq!(store.queue(Some(since), 200, u64::MAX).unwrap().len(), 2);

    // Whole: the same row, found by its words, by its headers once.
    let whole = mails[1].with_fetch_message();
    assert_eq!(store.complete(id, &whole).unwrap(), Put::Stored(id));
    for query in ["jeton2", "Message 2", "ada2"] {
        let found = store.search(query, 10).unwrap();
        assert_eq!(found.count, 1, "{query}");
        assert_eq!(found.hits[0].id, id, "{query}");
    }
    assert_eq!(store.read_raw(id).unwrap(), mails[1].raw);
    assert_eq!(store.complete(id, &whole).unwrap(), Put::Known(id));
    assert_eq!(store.count().unwrap(), 3);
    assert_eq!(
        store
            .queue(None, 200, u64::MAX)
            .unwrap()
            .iter()
            .map(|q| q.id)
            .collect::<Vec<_>>(),
        [puts[2].id(), puts[0].id()]
    );
    let sql = bench.sql();
    let addresses: i64 = sql
        .query_row(
            "SELECT count(*) FROM addresses WHERE message = ?1",
            [id.0],
            |r| r.get(0),
        )
        .unwrap();
    assert_eq!(addresses, 2, "the headers' addresses replaced, not doubled");
    drop(store);
    let after = assert_consistent(&bench);
    assert_eq!(after.rows, 3);
}

impl Mail {
    fn with_fetch_message(&self) -> NewMessage<'_> {
        let mut m = self.message();
        m.fetch = Some(owl_store::Fetch {
            mailbox: ALL_MAIL.to_owned(),
            uidvalidity: 7,
            uid: self.n as u32,
            day: "2026-11-21".to_owned(),
        });
        m
    }
}

/// The child the adoption test kills: the headers of mail 1 to 3, then
/// each completed, with a fetch log's row.
#[test]
#[ignore = "started by the tests of this file"]
fn completer() {
    let Some(dir) = std::env::var_os("OWL_STORE_DIR") else {
        return;
    };
    let nth: u64 = std::env::var("OWL_STORE_KILL_AT").unwrap().parse().unwrap();
    let mut store = Store::open(
        std::path::Path::new(&dir),
        &account("travail"),
        owl_store::Options::default(),
    )
    .unwrap();
    let mails: Vec<Mail> = (1..=3).map(Mail::new).collect();
    let batch: Vec<NewMessage<'_>> = mails.iter().map(headers).collect();
    let puts = store.put_headers(&batch, Some(&floor(1))).unwrap();
    arm(Step::FetchLogged, Fault::Kill, nth);
    for (mail, put) in mails.iter().zip(puts) {
        store
            .complete(put.id(), &mail.with_fetch_message())
            .unwrap();
    }
}

#[test]
fn a_blob_fetch_logged_before_its_completion_is_adopted() {
    let bench = Bench::new();
    let mut command = Command::new(std::env::current_exe().unwrap());
    command
        .args(["copy::completer", "--exact", "--ignored", "--nocapture"])
        .env_clear()
        .envs(bench.sandbox.vars())
        .env("OWL_STORE_DIR", &bench.dir)
        .env("OWL_STORE_KILL_AT", "2")
        .stdout(Stdio::null())
        .stderr(Stdio::null());
    let mut child = Helper::spawn("store completer", command);
    let status = child.child().wait().unwrap();
    assert_eq!(status.signal(), Some(9), "the completer was not killed");

    let mut store = bench.open();
    assert_eq!(store.recovered().fetch_logged_kept, 1);
    assert_eq!(store.recovered().orphans_swept, 0);
    let adoptable = store.adoptable().unwrap();
    assert_eq!(adoptable.len(), 1);
    let adopted = &adoptable[0];
    assert_eq!(adopted.fetch.uid, 2);
    let id = adopted.message;
    assert_eq!(store.search("jeton2", 5).unwrap().count, 0);

    // Completed from the bytes on disk: no fetch, no second log row, no
    // second blob.
    let mail = Mail::new(2);
    assert_eq!(adopted.raw, mail.raw);
    let message = NewMessage {
        content: Content::Full(&adopted.raw),
        fetch: Some(adopted.fetch.clone()),
        ..mail.message()
    };
    assert_eq!(store.complete(id, &message).unwrap(), Put::Stored(id));
    assert_eq!(store.search("jeton2", 5).unwrap().count, 1);
    assert_eq!(store.adoptable().unwrap(), []);
    drop(store);
    let fetches: i64 = bench
        .sql()
        .query_row("SELECT count(*) FROM fetches", [], |r| r.get(0))
        .unwrap();
    assert_eq!(fetches, 2, "mail 1 and the adopted mail 2, once each");
    assert_eq!(blob_files(&bench.dir), 2);
    let after = assert_consistent(&bench);
    assert_eq!((after.rows, after.recovered.fetch_logged_kept), (3, 0));
}

#[test]
fn the_ledger_sums_24_hours_across_a_restart() {
    let bench = Bench::new();
    let now = 1_795_000_000;
    let mut store = bench.open();
    // A day and more ago: out of the window.
    let old = store
        .reserve_bytes(TransferKind::Headers, 1_000, now - WINDOW_SECS - 10)
        .unwrap();
    store.settle_bytes(old, 900).unwrap();
    let hour_ago = store
        .reserve_bytes(TransferKind::Bodies, 500, now - 3_600)
        .unwrap();
    store.settle_bytes(hour_ago, 450).unwrap();
    // Reserved, then the process killed before it settled: counted whole.
    store
        .reserve_bytes(TransferKind::NewMail, 300, now - 60)
        .unwrap();
    assert_eq!(store.spent_bytes(now).unwrap(), 750);
    drop(store);

    let store = bench.open();
    assert_eq!(store.spent_bytes(now).unwrap(), 750);
    // Rolling: an hour short of a day later, the hour-old row has left.
    assert_eq!(store.spent_bytes(now - 3_600 + WINDOW_SECS).unwrap(), 300);
    assert_eq!(store.spent_bytes(now + WINDOW_SECS).unwrap(), 0);
}

#[test]
fn the_budget_frees_when_enough_bytes_are_a_day_old() {
    let bench = Bench::new();
    let now = 1_795_000_000;
    let mut store = bench.open();
    for (bytes, ago) in [(400, 7_200), (300, 3_600), (200, 60)] {
        let id = store
            .reserve_bytes(TransferKind::Bodies, bytes, now - ago)
            .unwrap();
        store.settle_bytes(id, bytes).unwrap();
    }
    // 900 spent of 1,000.
    assert_eq!(store.budget_frees_at(now, 100, 1_000).unwrap(), now);
    // 300 more fit once the oldest row is a day old; 600 once two are.
    assert_eq!(
        store.budget_frees_at(now, 300, 1_000).unwrap(),
        now - 7_200 + WINDOW_SECS
    );
    assert_eq!(
        store.budget_frees_at(now, 600, 1_000).unwrap(),
        now - 3_600 + WINDOW_SECS
    );
    // More than the whole budget waits for an empty window.
    assert_eq!(
        store.budget_frees_at(now, 5_000, 1_000).unwrap(),
        now - 60 + WINDOW_SECS
    );
}

/// After a UIDVALIDITY change, a place matched by nothing is fetched
/// again; its bytes are a stored message's, which takes the place back.
#[test]
fn a_header_only_row_whose_bytes_are_stored_merges_into_them() {
    let bench = Bench::new();
    let mut store = bench.open();
    let mail = Mail::new(1);
    let stored = store.put(&mail.message()).unwrap().id();
    let hash = owl_store::hash_of(&mail.raw).to_string();
    // Still placed: not taken for one left without a place.
    assert_eq!(store.placeless_with_blob(&hash).unwrap(), None);
    let validity = UidValidity(NonZeroU32::new(8).unwrap());
    store.remap(ALL_MAIL, validity, &[], Walk::Again).unwrap();
    assert_eq!(store.placeless_with_blob(&hash).unwrap(), Some(stored));

    let at = Uid {
        mailbox: ALL_MAIL.to_owned(),
        validity,
        uid: NonZeroU32::new(30).unwrap(),
    };
    let row = NewMessage {
        gm_msgid: None,
        locations: vec![at.clone()],
        ..headers(&mail)
    };
    let row = store.put_headers(&[row], None).unwrap()[0].id();
    assert_ne!(row, stored);
    assert_eq!(store.count().unwrap(), 2);
    // A whole message is never merged away.
    assert!(store.merge_headers_into(stored, row).is_err());
    store.merge_headers_into(row, stored).unwrap();
    assert_eq!(store.count().unwrap(), 1);
    assert_eq!(store.placeless_with_blob(&hash).unwrap(), None);
    assert_eq!(store.search("Message 1", 5).unwrap().count, 1);
    assert_eq!(
        store.message_state(stored).unwrap(),
        Some(MessageState::Present)
    );
}

#[test]
fn a_place_gone_or_re_mapped_keeps_its_message() {
    let bench = Bench::new();
    let mut store = bench.open();
    let ids: Vec<LocalId> = (1..=3)
        .map(|n| store.put(&Mail::new(n).message()).unwrap().id())
        .collect();

    // Gone from the server: kept, found, marked.
    assert_eq!(store.mark_gone(&floor(1)).unwrap(), Some(ids[0]));
    assert_eq!(
        store.message_state(ids[0]).unwrap(),
        Some(MessageState::DeletedOnServer)
    );
    assert_eq!(store.search("jeton1", 5).unwrap().count, 1);
    assert_eq!(store.mark_gone(&floor(1)).unwrap(), None);

    // A new UIDVALIDITY: the matched places under it, the old ones gone,
    // every message kept as it was.
    let validity = UidValidity(NonZeroU32::new(8).unwrap());
    store
        .remap(
            ALL_MAIL,
            validity,
            &[(ids[1], NonZeroU32::new(20).unwrap())],
            Walk::Again,
        )
        .unwrap();
    assert_eq!(store.mark_gone(&floor(2)).unwrap(), None);
    let moved = Uid {
        mailbox: ALL_MAIL.to_owned(),
        validity,
        uid: NonZeroU32::new(20).unwrap(),
    };
    // Known at its new place.
    let mail = Mail::new(2);
    let again = NewMessage {
        gm_msgid: None,
        locations: vec![moved.clone()],
        ..mail.message()
    };
    assert_eq!(store.put(&again).unwrap(), Put::Known(ids[1]));
    assert_eq!(store.count().unwrap(), 3);
    for id in &ids[1..] {
        assert_eq!(
            store.message_state(*id).unwrap(),
            Some(MessageState::Present)
        );
    }
}

#[test]
fn a_paused_copy_stays_paused() {
    let bench = Bench::new();
    let mut store = bench.open();
    assert_eq!(store.sync_state().unwrap(), SyncState::default());
    let state = SyncState {
        phase: CopyPhase::Recent,
        paused: true,
        survey: Some(r#"{"messages":3}"#.to_owned()),
        warnings: Some("[]".to_owned()),
    };
    store.set_sync_state(&state).unwrap();
    drop(store);
    assert_eq!(bench.open().sync_state().unwrap(), state);
}
