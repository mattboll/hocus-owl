//! What the tray's dot reads (daily-use.md, section 7; #132): mail new
//! since the user last looked, as the store keeps it. New mail keeping up
//! stores, and a Plus tard return, count until he looks, read or not; the
//! copy's mail never; read or archived since (here or elsewhere), it no
//! longer counts; the look kept never goes back.

use owl_store::{InboxNew, Reader, Store, Who};
use owl_types::{Gesture, GestureKind, LocalId};

use crate::common::Bench;
use crate::notify::{DIRECT, Kind, conversation, gesture, now, open, owl_sync_day, put};

/// A list's mail: new, never important by itself.
const ORDINARY: Kind = Kind {
    direct: false,
    ..DIRECT
};

fn now_ms() -> i64 {
    std::time::SystemTime::now()
        .duration_since(std::time::UNIX_EPOCH)
        .unwrap()
        .as_millis() as i64
}

fn reader(bench: &Bench) -> Reader {
    Reader::open(&bench.dir, &bench.account).unwrap()
}

/// What the tray reads, from the look the store keeps.
fn new_since_look(bench: &Bench) -> InboxNew {
    let reader = reader(bench);
    reader.inbox_new(reader.looked_at().unwrap()).unwrap()
}

fn arrived_at(bench: &Bench, id: LocalId) -> Option<i64> {
    bench
        .sql()
        .query_row(
            "SELECT arrived_at FROM messages WHERE id = ?1",
            [id.0],
            |r| r.get(0),
        )
        .unwrap()
}

fn on(bench: &Bench, kind: GestureKind, id: LocalId) -> Gesture {
    Gesture::on(kind, vec![conversation(bench, id)])
}

/// A look, then a while: the next mail comes after it, as in life.
fn look(store: &mut Store) -> i64 {
    let at = now_ms();
    store.set_looked_at(at).unwrap();
    std::thread::sleep(std::time::Duration::from_millis(5));
    at
}

#[test]
fn new_mail_counts_until_he_looks_read_or_not() {
    let bench = Bench::new();
    let mut store = open(&bench);
    let copied = put(&mut store, 1, DIRECT, false);
    assert_eq!(arrived_at(&bench, copied), None, "the copy's mail");
    assert_eq!(new_since_look(&bench), InboxNew::default());
    assert_eq!(reader(&bench).looked_at().unwrap(), None);

    let before = now_ms();
    let direct = put(&mut store, 2, DIRECT, true);
    put(&mut store, 3, ORDINARY, true);
    assert!(arrived_at(&bench, direct).is_some_and(|at| at >= before));
    assert_eq!(
        new_since_look(&bench),
        InboxNew {
            new: 2,
            important: 1
        }
    );

    // He looks: nothing is new, though both stay unread.
    let looked = look(&mut store);
    assert_eq!(reader(&bench).looked_at().unwrap(), Some(looked));
    assert_eq!(new_since_look(&bench), InboxNew::default());
    assert_eq!(reader(&bench).inbox_unread().unwrap().unread, 3);
    // An older look, written late, takes nothing back.
    store.set_looked_at(looked - 60_000).unwrap();
    assert_eq!(store.looked_at().unwrap(), Some(looked));

    // New mail after the look: new again; read or archived, it no longer
    // counts (a gesture not sent yet as the server's word).
    let read = put(&mut store, 4, ORDINARY, true);
    let archived = put(&mut store, 5, DIRECT, true);
    assert_eq!(
        new_since_look(&bench),
        InboxNew {
            new: 2,
            important: 1
        }
    );
    gesture(
        &mut store,
        &Who::user(),
        on(&bench, GestureKind::MarkRead, read),
    );
    assert_eq!(
        new_since_look(&bench),
        InboxNew {
            new: 1,
            important: 1
        }
    );
    gesture(
        &mut store,
        &Who::user(),
        on(&bench, GestureKind::Archive, archived),
    );
    assert_eq!(new_since_look(&bench), InboxNew::default());
    // Without a look kept, every mail that came new and is unread in the
    // inbox counts.
    assert_eq!(
        reader(&bench).inbox_new(None).unwrap(),
        InboxNew {
            new: 2,
            important: 1
        }
    );
}

/// Choice 7: a Plus tard return lights the dot, red when important.
#[test]
fn a_plus_tard_return_is_new() {
    let bench = Bench::new();
    let mut store = open(&bench);
    let important = put(&mut store, 1, DIRECT, true);
    let ordinary = put(&mut store, 2, ORDINARY, true);
    let until = now() + 120;
    let day = format!("Plus tard/{}", owl_sync_day(until));
    for id in [important, ordinary] {
        gesture(
            &mut store,
            &Who::user(),
            on(&bench, GestureKind::Later, id)
                .until(until)
                .with_label(&day),
        );
    }
    look(&mut store);
    assert_eq!(new_since_look(&bench), InboxNew::default(), "set aside");

    let back = until + 5;
    let tick = store
        .later_tick(back, None, Some(back - 1), &|_| None)
        .unwrap();
    assert_eq!(tick.returned.len(), 2);
    assert_eq!(
        new_since_look(&bench),
        InboxNew {
            new: 2,
            important: 1
        }
    );
    look(&mut store);
    assert_eq!(new_since_look(&bench), InboxNew::default());
}
