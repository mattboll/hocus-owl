//! The one deletion of mail here (triage.md, section 12, "Safety", case
//! 2): a message the user trashed and the server purged is erased; any
//! other is kept.

use std::time::Instant;

use owl_store::{ChangeKind, EraseError, Kept, Pace, RecordId, Store, UndoneHow, Who};
use owl_types::{Gesture, GestureKind, LocalId};

use crate::common::{Bench, Mail, assert_consistent, blob_files};
use crate::journal::{TIDY, send};

fn stored(store: &mut Store, n: u64) -> LocalId {
    store
        .put(&Mail::new(n).with_fetch().message())
        .unwrap()
        .id()
}

fn record(store: &mut Store, kind: GestureKind, id: LocalId) -> RecordId {
    store
        .record(
            &Who::user(),
            &Gesture::on_messages(kind, vec![id]),
            &TIDY,
            &mut Pace::new(),
            Instant::now(),
        )
        .unwrap()
        .id
}

fn count(bench: &Bench, sql: &str, id: LocalId) -> i64 {
    bench.sql().query_row(sql, [id.0], |r| r.get(0)).unwrap()
}

/// The server's Trash, as the copy lists it: without one, no Corbeille.
fn with_trash(bench: &Bench) {
    bench
        .sql()
        .execute(
            "INSERT INTO mailboxes (name, uidvalidity, special_use)
             VALUES ('[Gmail]/Trash', 10, '\\Trash')",
            [],
        )
        .unwrap();
}

/// What a complete enumeration of the server's mailboxes leaves of a
/// message no longer there: no place, `deleted_on_server`.
fn purged(bench: &Bench, id: LocalId) {
    bench
        .sql()
        .execute_batch(&format!(
            "DELETE FROM locations WHERE message = {0};
             UPDATE messages SET state = 'deleted_on_server' WHERE id = {0};",
            id.0
        ))
        .unwrap();
}

#[test]
fn a_message_the_user_trashed_and_the_server_purged_is_erased() {
    let bench = Bench::new();
    let mut store = bench.open();
    with_trash(&bench);
    let kept = stored(&mut store, 1);
    // The 50th has an attachment, and is the newest.
    let gone = stored(&mut store, 50);
    let files = blob_files(&bench.dir);
    let trash = record(&mut store, GestureKind::Trash, gone);
    send(&mut store, trash);
    // Still on the server: kept.
    assert!(matches!(
        store.erase(gone),
        Err(EraseError::Kept(Kept::OnServer))
    ));
    assert!(store.trashed_and_gone().unwrap().is_empty());
    purged(&bench, gone);
    let candidates = store.trashed_and_gone().unwrap();
    assert_eq!(
        candidates.iter().map(|c| c.message).collect::<Vec<_>>(),
        [gone]
    );
    assert!(candidates[0].message_id.is_some());
    let seq = store.last_seq().unwrap();

    let erased = store.erase(gone).unwrap();
    assert!(erased.blob_removed);
    assert_eq!(blob_files(&bench.dir), files - 1);
    for (table, sql) in [
        ("messages", "SELECT count(*) FROM messages WHERE id = ?1"),
        (
            "locations",
            "SELECT count(*) FROM locations WHERE message = ?1",
        ),
        ("labels", "SELECT count(*) FROM labels WHERE message = ?1"),
        (
            "addresses",
            "SELECT count(*) FROM addresses WHERE message = ?1",
        ),
        (
            "attachments",
            "SELECT count(*) FROM attachments WHERE message = ?1",
        ),
        (
            "index",
            "SELECT count(*) FROM fts_messages WHERE rowid = ?1",
        ),
    ] {
        assert_eq!(count(&bench, sql, gone), 0, "{table}");
    }
    assert_eq!(
        count(
            &bench,
            "SELECT count(*) FROM fetches WHERE uid = 50 AND ?1 > 0",
            gone
        ),
        0,
        "its fetch log's row, or the sweep would keep its file"
    );
    // Its record stays, for diagnosis.
    assert_eq!(
        count(
            &bench,
            "SELECT count(*) FROM journal_targets WHERE message = ?1",
            gone
        ),
        1
    );
    let feed = store.changes_since(seq, 10).unwrap();
    assert_eq!(
        feed.iter().map(|c| (c.what, c.message)).collect::<Vec<_>>(),
        [(ChangeKind::Erased, Some(gone))]
    );
    // Its id is never given again, though it was the highest.
    let next = stored(&mut store, 2);
    assert!(next > gone, "{next:?} after {gone:?}");
    assert!(store.view(kept).unwrap().is_some());
    drop(store);
    let consistent = assert_consistent(&bench);
    assert_eq!(consistent.rows, 2);
    assert_eq!(consistent.recovered.orphans_swept, 0);
}

#[test]
fn a_message_is_kept_unless_the_users_own_trash_is_its_last_gesture() {
    let bench = Bench::new();
    let mut store = bench.open();
    let ids: Vec<LocalId> = (1..=5).map(|n| stored(&mut store, n)).collect();
    let [never, archived, elsewhere, put_back, waiting] = ids[..] else {
        unreachable!()
    };
    // No Corbeille without the server's Trash.
    let refused = store.record(
        &Who::user(),
        &Gesture::on_messages(GestureKind::Trash, vec![never]),
        &TIDY,
        &mut Pace::new(),
        Instant::now(),
    );
    assert!(
        matches!(&refused, Err(owl_store::GestureError::Refused(r)) if r.code() == "no_trash"),
        "{refused:?}"
    );
    // Archived here, never trashed.
    let archive = record(&mut store, GestureKind::Archive, archived);
    send(&mut store, archive);
    // Trashed on the phone: in the Trash, by nobody here.
    with_trash(&bench);
    bench
        .sql()
        .execute_batch(&format!(
            "UPDATE locations SET mailbox = (SELECT id FROM mailboxes WHERE name = '[Gmail]/Trash')
             WHERE message = {};",
            elsewhere.0
        ))
        .unwrap();
    // Trashed here, then put back by Annuler.
    let trash = record(&mut store, GestureKind::Trash, put_back);
    send(&mut store, trash);
    let undone = store.undo(&Who::user(), &TIDY).unwrap();
    assert!(matches!(undone.how, UndoneHow::Reversed(_)), "{undone:?}");
    // Trashed here, not yet on the server.
    record(&mut store, GestureKind::Trash, waiting);
    // Each gone from the server since: still kept.
    for id in &ids {
        purged(&bench, *id);
    }
    assert!(store.trashed_and_gone().unwrap().is_empty());

    for (id, why) in [
        (never, Kept::NotTrashedHere),
        (archived, Kept::NotTrashedHere),
        (elsewhere, Kept::NotTrashedHere),
        (put_back, Kept::TouchedSince),
        (waiting, Kept::TrashNotDone),
        (LocalId(99), Kept::NoSuchMessage),
    ] {
        match store.erase(id) {
            Err(EraseError::Kept(kept)) => assert_eq!(kept, why, "{id:?}"),
            other => panic!("{id:?} not kept: {other:?}"),
        }
    }
    assert_eq!(store.count().unwrap(), 5, "every one kept");
}
