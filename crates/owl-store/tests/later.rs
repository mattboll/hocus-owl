//! Plus tard in the store (triage.md, section 8; ticket 6.5): each
//! conversation set aside keeps its time; the clock records its return
//! when due, back unread and at the top, late past ten minutes (S12, S13);
//! a label of that form set elsewhere comes back that day at 9:00; a
//! snooze replaced; a label the phone removed or a Plus tard undone brings
//! nothing back; a conversation put back in the inbox elsewhere is marked
//! (S15); and the past, unused days' labels hocus-owl created are the only
//! ones offered for removal. Beside them, the other local mark: "Non lu"
//! keeps a conversation at the top of the inbox until it is opened (S14).
//! And a catch-up's INBOX place read before a settle is held back (#189).

use std::num::NonZeroU32;
use std::time::Instant;

use owl_store::{
    Attribute, CaughtUp, Changed, EntryKind, Later, List, Marks, Pace, Reader, RecordId,
    RecordState, Store, Tick, UndoneHow, Who,
};
use owl_types::{
    ConversationId, Gesture, GestureKind, GmMsgId, Origin, ThreadId, Uid, UidValidity,
};

use crate::common::Bench;
use crate::journal::{TIDY, send};

/// The conversation of three: Ada's first mail, read; her second, unread;
/// the user's reply, sent, newest. Hers are in the inbox.
const THREE: ConversationId = ConversationId::Thread(ThreadId(1));
/// One mail, read, archived.
const ARCHIVED: ConversationId = ConversationId::Thread(ThreadId(2));
/// One mail in the inbox, unread, newer than all the others.
const NEWER: ConversationId = ConversationId::Thread(ThreadId(3));

// The days' names are the test's own: `nine` gives each its time, from a
// day a year after the run, so a gesture's time is always to come
// whatever the date (the store refuses a `later` in the past).
const DAY: &str = "Plus tard/2026-12-03";
const DAY2: &str = "Plus tard/2026-12-04";

/// "2026-12-03" at 9:00 UTC: a day a year after the run.
fn until() -> i64 {
    let now = std::time::SystemTime::now()
        .duration_since(std::time::UNIX_EPOCH)
        .unwrap()
        .as_secs() as i64;
    let day = 24 * 3600;
    (now / day + 365) * day + 9 * 3600
}

/// "2026-12-04", at 18:00.
fn until2() -> i64 {
    until() + 24 * 3600 + 9 * 3600
}

/// "2026-12-05", at 9:00.
fn nine5() -> i64 {
    until() + 2 * 24 * 3600
}

/// 9:00 of the days the tests name, in UTC.
fn nine(day: &str) -> Option<i64> {
    match day {
        "2026-12-03" => Some(until()),
        "2026-12-05" => Some(nine5()),
        "2026-12-06" => Some(nine5() + 24 * 3600),
        "2026-12-07" => Some(nine5() + 2 * 24 * 3600),
        _ => None,
    }
}

fn label(name: &str) -> Attribute {
    Attribute::Label(name.to_owned())
}

/// A Gmail store as the copy leaves it, rows only.
fn seed(bench: &Bench) -> Store {
    let store = bench.open();
    bench
        .sql()
        .execute_batch(
            r"UPDATE meta SET apart_version = 1;
              INSERT INTO mailboxes (id, name, special_use, uidvalidity) VALUES
                  (1, '[Gmail]/All Mail', '\All', 7), (2, 'INBOX', NULL, 8),
                  (3, '[Gmail]/Sent Mail', '\Sent', 9);
              INSERT INTO threads (id, gm_thrid) VALUES (1, 500), (2, 600), (3, 700);
              INSERT INTO messages (id, gm_msgid, gm_thrid, thread, blob, size, internal_date,
                                    date_source, flags, apart_version, message_id) VALUES
                  (1, 5001, 500, 1, 'none', 1, 100, 'internal', '\Seen', 1, '<1@example.com>'),
                  (2, 5002, 500, 1, 'none', 1, 200, 'internal', '', 1, '<2@example.com>'),
                  (3, 5003, 500, 1, 'none', 1, 300, 'internal', '\Seen', 1, '<3@example.com>'),
                  (4, 6001, 600, 2, 'none', 1, 50, 'internal', '\Seen', 1, '<4@example.com>'),
                  (5, 7001, 700, 3, 'none', 1, 1000, 'internal', '', 1, '<5@example.com>');
              INSERT INTO labels (message, label) VALUES
                  (1, '\Inbox'), (2, '\Inbox'), (3, '\Sent'), (5, '\Inbox');
              INSERT INTO locations (message, mailbox, uid) VALUES
                  (1, 1, 11), (2, 1, 12), (3, 1, 13), (4, 1, 14), (5, 1, 15),
                  (1, 2, 21), (2, 2, 22), (5, 2, 25), (3, 3, 33);",
        )
        .unwrap();
    store
}

fn record(store: &mut Store, gesture: &Gesture) -> RecordId {
    store
        .record(
            &Who::user(),
            gesture,
            &TIDY,
            &mut Pace::new(),
            Instant::now(),
        )
        .unwrap()
        .id
}

fn later(store: &mut Store, on: ConversationId, until: i64, day: &str) -> RecordId {
    record(
        store,
        &Gesture::on(GestureKind::Later, vec![on])
            .until(until)
            .with_label(day),
    )
}

/// One look at `now`, just after the hocus-owl started (no look before).
fn tick(store: &mut Store, now: i64, since: Option<i64>) -> Tick {
    store.later_tick(now, since, None, &nine).unwrap()
}

/// The phone changes the server, as the copy writes it: rows, and the
/// change feed's entry a catch-up leaves.
fn phone(bench: &Bench, sql: &str, messages: &[i64]) {
    let db = bench.sql();
    db.execute_batch(sql).unwrap();
    for m in messages {
        db.execute(
            "INSERT INTO changes (what, message) VALUES ('message', ?1)",
            [m],
        )
        .unwrap();
    }
}

fn reader(bench: &Bench) -> Reader {
    Reader::open(&bench.dir, &bench.account).unwrap()
}

/// The inbox's conversations, in the list's order.
fn inbox(bench: &Bench) -> Vec<ConversationId> {
    reader(bench)
        .list(List::Inbox, None)
        .unwrap()
        .entries
        .into_iter()
        .filter_map(|e| match e.kind {
            EntryKind::Conversation { id, .. } => Some(id),
            EntryKind::Fold(_) => None,
        })
        .collect()
}

fn targets(store: &Store, id: RecordId) -> Vec<(i64, Vec<(Attribute, bool)>)> {
    store
        .record_of(id)
        .unwrap()
        .unwrap()
        .targets
        .into_iter()
        .map(|t| (t.message.0, t.before.into_iter().collect()))
        .collect()
}

#[test]
fn a_return_comes_due_unread_at_the_top_and_annuler_skips_it() {
    let bench = Bench::new();
    let mut store = seed(&bench);
    let read = record(&mut store, &Gesture::on(GestureKind::MarkRead, vec![THREE]));
    send(&mut store, read);
    let id = later(&mut store, THREE, until(), DAY);
    assert_eq!(
        store.later().unwrap(),
        [Later {
            conversation: THREE,
            due: until(),
            label: DAY.to_owned(),
            record: Some(id),
        }]
    );
    send(&mut store, id);
    assert_eq!(inbox(&bench), [NEWER]);

    let early = tick(&mut store, until() - 60, None);
    assert!(early.returned.is_empty(), "{early:?}");
    let due = tick(&mut store, until() + 30, Some(early.cursor));
    assert_eq!((due.returned.len(), due.late), (1, 0), "{due:?}");
    let back = due.returned[0];
    let record = store.record_of(back).unwrap().unwrap();
    assert_eq!(record.who.origin, Origin::Later);
    assert_eq!(record.kind, GestureKind::MoveToInbox);
    assert_eq!(record.state, RecordState::Waiting);
    assert!(!record.undoable, "Annuler skips a return");
    // Her two mails back in the inbox, the label gone, the newest unread;
    // the user's reply untouched.
    assert_eq!(
        targets(&store, back),
        [
            (1, vec![(Attribute::Inbox, false), (label(DAY), true)]),
            (
                2,
                vec![
                    (Attribute::Seen, true),
                    (Attribute::Inbox, false),
                    (label(DAY), true)
                ]
            ),
        ]
    );
    assert!(store.later().unwrap().is_empty());
    assert_eq!(
        store.marks(THREE).unwrap(),
        Some(Marks {
            back_at: Some(until() + 30),
            back_planned: Some(until()),
            ..Marks::default()
        })
    );
    // Shown at once, before the server has it: back at the top, unread.
    assert_eq!(inbox(&bench), [THREE, NEWER]);
    let view = reader(&bench).view(owl_types::LocalId(2)).unwrap().unwrap();
    assert!(view.inbox && !view.seen, "{view:?}");
    // Once: the next look finds nothing due.
    assert!(
        tick(&mut store, until() + 90, Some(due.cursor))
            .returned
            .is_empty()
    );
    // Annuler goes to the Plus tard itself, never the return.
    let undone = store.undo(&Who::user(), &TIDY).unwrap();
    assert_eq!(undone.record, id);
}

#[test]
fn a_return_more_than_ten_minutes_late_is_late() {
    let bench = Bench::new();
    let mut store = seed(&bench);
    let id = later(&mut store, THREE, until(), DAY);
    send(&mut store, id);
    // The computer was off at 9:00; the first look is at 11:00.
    let due = tick(&mut store, until() + 2 * 3600, None);
    assert_eq!((due.returned.len(), due.late), (1, 1), "{due:?}");
    let marks = store.marks(THREE).unwrap().unwrap();
    assert!(marks.back_late, "{marks:?}");
    assert_eq!(marks.back_planned, Some(until()));
    // Ten minutes is not late yet.
    let bench = Bench::new();
    let mut store = seed(&bench);
    let id = later(&mut store, THREE, until(), DAY);
    send(&mut store, id);
    assert_eq!(tick(&mut store, until() + 600, None).late, 0);
}

#[test]
fn a_label_set_elsewhere_comes_back_that_day_at_nine() {
    let bench = Bench::new();
    let mut store = seed(&bench);
    // Another computer, or the phone, set the archived mail aside.
    phone(
        &bench,
        "INSERT INTO labels (message, label) VALUES (4, 'Later/2026-12-05')",
        &[4],
    );
    let first = tick(&mut store, until(), None);
    assert!(first.returned.is_empty());
    assert_eq!(
        store.later().unwrap(),
        [Later {
            conversation: ARCHIVED,
            due: nine5(),
            label: "Later/2026-12-05".to_owned(),
            record: None,
        }]
    );
    // One set since the last look is found by the change feed.
    phone(
        &bench,
        "DELETE FROM labels WHERE message = 5 AND label = '\\Inbox';
         INSERT INTO labels (message, label) VALUES (5, 'Plus tard/2026-12-06')",
        &[5],
    );
    let second = tick(&mut store, until() + 60, Some(first.cursor));
    assert_eq!(
        store
            .later()
            .unwrap()
            .iter()
            .map(|l| (l.conversation, l.due))
            .collect::<Vec<_>>(),
        [(ARCHIVED, nine5()), (NEWER, nine5() + 24 * 3600)]
    );
    let due = tick(&mut store, nine5() + 60, Some(second.cursor));
    assert_eq!((due.returned.len(), due.late), (1, 0));
    assert_eq!(
        targets(&store, due.returned[0]),
        [(
            4,
            vec![
                (Attribute::Seen, true),
                (Attribute::Inbox, false),
                (label("Later/2026-12-05"), true)
            ]
        )]
    );
}

/// Late is a time hocus-owl missed. A day's label set elsewhere after its
/// 9:00, while hocus-owl was looking, comes back at the next look as
/// planned; one set before 9:00 while hocus-owl was off comes back late.
#[test]
fn a_label_set_elsewhere_is_late_only_when_its_time_was_missed() {
    let label_later = |bench: &Bench| {
        phone(
            bench,
            "INSERT INTO labels (message, label) VALUES (4, 'Plus tard/2026-12-05')",
            &[4],
        );
    };
    // Running all morning: the phone sets it at 11:00, seen at 11:01.
    let bench = Bench::new();
    let mut store = seed(&bench);
    let before = store
        .later_tick(nine5() + 2 * 3600, None, Some(nine5() - 60), &nine)
        .unwrap();
    label_later(&bench);
    let back = store
        .later_tick(
            nine5() + 2 * 3600 + 60,
            Some(before.cursor),
            Some(nine5() + 2 * 3600),
            &nine,
        )
        .unwrap();
    assert_eq!((back.returned.len(), back.late), (1, 0), "{back:?}");
    let marks = store.marks(ARCHIVED).unwrap().unwrap();
    assert!(
        !marks.back_late && marks.back_planned == Some(nine5()),
        "{marks:?}"
    );

    // Set at 8:00; hocus-owl off from 8:30 to 11:00: late.
    let bench = Bench::new();
    let mut store = seed(&bench);
    label_later(&bench);
    let back = store
        .later_tick(nine5() + 2 * 3600, None, None, &nine)
        .unwrap();
    assert_eq!((back.returned.len(), back.late), (1, 1), "{back:?}");
    assert!(store.marks(ARCHIVED).unwrap().unwrap().back_late);

    // Seen at 8:00, then asleep from 8:30 to 11:00: late too.
    let bench = Bench::new();
    let mut store = seed(&bench);
    label_later(&bench);
    let seen = store.later_tick(nine5() - 3600, None, None, &nine).unwrap();
    assert!(seen.returned.is_empty());
    let back = store
        .later_tick(
            nine5() + 2 * 3600,
            Some(seen.cursor),
            Some(nine5() - 1800),
            &nine,
        )
        .unwrap();
    assert_eq!((back.returned.len(), back.late), (1, 1), "{back:?}");
}

#[test]
fn the_phone_removing_or_moving_the_label_is_followed() {
    let bench = Bench::new();
    let mut store = seed(&bench);
    let id = later(&mut store, THREE, until(), DAY);
    send(&mut store, id);
    let first = tick(&mut store, until() - 3600, None);
    // The phone moves it to another day: that day at 9:00.
    phone(
        &bench,
        "UPDATE labels SET label = 'Plus tard/2026-12-07' WHERE label = 'Plus tard/2026-12-03'",
        &[1, 2],
    );
    let moved = tick(&mut store, until() - 1800, Some(first.cursor));
    assert!(moved.returned.is_empty());
    let kept = store.later().unwrap();
    assert_eq!(kept.len(), 1);
    assert_eq!(
        (kept[0].due, kept[0].label.as_str(), kept[0].record),
        (nine5() + 2 * 24 * 3600, "Plus tard/2026-12-07", None)
    );
    // Then dealt with on the phone: the label gone, nothing comes back.
    phone(
        &bench,
        "DELETE FROM labels WHERE label = 'Plus tard/2026-12-07'",
        &[1, 2],
    );
    let gone = tick(&mut store, until() + 60, Some(moved.cursor));
    assert!(gone.returned.is_empty());
    assert!(store.later().unwrap().is_empty());
    assert!(
        tick(&mut store, nine5() + 3 * 24 * 3600, None)
            .returned
            .is_empty()
    );
}

#[test]
fn a_snooze_replaced_comes_back_at_its_new_time_only() {
    let bench = Bench::new();
    let mut store = seed(&bench);
    let first = later(&mut store, THREE, until(), DAY);
    send(&mut store, first);
    // From the Plus tard place: the day's label replaced.
    let again = later(&mut store, THREE, until2(), DAY2);
    assert_eq!(
        targets(&store, again),
        [
            (1, vec![(label(DAY), true), (label(DAY2), false)]),
            (2, vec![(label(DAY), true), (label(DAY2), false)]),
        ]
    );
    assert_eq!(
        store
            .later()
            .unwrap()
            .iter()
            .map(|l| (l.due, l.label.as_str(), l.record))
            .collect::<Vec<_>>(),
        [(until2(), DAY2, Some(again))]
    );
    send(&mut store, again);
    assert!(tick(&mut store, until() + 60, None).returned.is_empty());
    let due = tick(&mut store, until2() + 60, None);
    assert_eq!(due.returned.len(), 1);
    assert!(
        targets(&store, due.returned[0])
            .iter()
            .all(|(_, before)| before.contains(&(label(DAY2), true))
                && !before.contains(&(label(DAY), true)))
    );
}

#[test]
fn a_plus_tard_undone_brings_nothing_back() {
    for sent in [false, true] {
        let bench = Bench::new();
        let mut store = seed(&bench);
        let id = later(&mut store, THREE, until(), DAY);
        if sent {
            send(&mut store, id);
        }
        let undone = store.undo(&Who::user(), &TIDY).unwrap();
        match undone.how {
            UndoneHow::Cancelled => assert!(!sent),
            UndoneHow::Reversed(_) => assert!(sent),
            other => panic!("{other:?}"),
        }
        let look = tick(&mut store, until() - 60, None);
        assert!(store.later().unwrap().is_empty(), "sent {sent}");
        assert!(
            tick(&mut store, until() + 60, Some(look.cursor))
                .returned
                .is_empty()
        );
    }
}

/// S15: an archived conversation gets `\Inbox` back from elsewhere, no
/// record of ours on it: marked, at the top, and no record made.
#[test]
fn a_conversation_put_back_elsewhere_is_marked_and_sorted_then() {
    let bench = Bench::new();
    let mut store = seed(&bench);
    let records = || -> i64 {
        bench
            .sql()
            .query_row("SELECT count(*) FROM journal", [], |r| r.get(0))
            .unwrap()
    };
    let changed = [Changed {
        uid: 14,
        flags: Some(vec!["\\Seen".to_owned()]),
        labels: Some(vec!["\\Inbox".to_owned()]),
        modseq: None,
    }];
    let all_mail = CaughtUp {
        mailbox: "[Gmail]/All Mail",
        validity: UidValidity(NonZeroU32::new(7).unwrap()),
        changed: &changed,
        gone: &[],
        highest_modseq: None,
        uid_next: None,
        exists: None,
        full_read_at: None,
        began: None,
    };
    let before = records();
    store.caught_up(&all_mail).unwrap();
    let marks = store.marks(ARCHIVED).unwrap().unwrap();
    assert!(marks.back_elsewhere && marks.back_at.is_some(), "{marks:?}");
    assert_eq!(marks.back_planned, None);
    assert_eq!(records(), before, "no record of ours");
    assert_eq!(inbox(&bench)[0], ARCHIVED);

    // Ours, not settled yet: not "from elsewhere".
    let bench = Bench::new();
    let mut store = seed(&bench);
    record(
        &mut store,
        &Gesture::on(GestureKind::MoveToInbox, vec![ARCHIVED]),
    );
    store.caught_up(&all_mail).unwrap();
    assert_eq!(store.marks(ARCHIVED).unwrap(), None);
}

/// A catch-up that read the server before our return's answer writes the
/// conversation out of the inbox again; the next one finds it back: ours,
/// not "from elsewhere", and still "revenu en retard".
#[test]
fn our_own_return_read_late_by_a_catch_up_is_not_from_elsewhere() {
    let bench = Bench::new();
    let mut store = seed(&bench);
    let id = later(&mut store, THREE, until(), DAY);
    send(&mut store, id);
    let due = tick(&mut store, until() + 2 * 3600, None);
    send(&mut store, due.returned[0]);
    let catch_up = |store: &mut Store, labels: &[&str]| {
        let changed: Vec<Changed> = [11, 12]
            .into_iter()
            .map(|uid| Changed {
                uid,
                flags: None,
                labels: Some(labels.iter().map(|l| (*l).to_owned()).collect()),
                modseq: None,
            })
            .collect();
        store
            .caught_up(&CaughtUp {
                mailbox: "[Gmail]/All Mail",
                validity: UidValidity(NonZeroU32::new(7).unwrap()),
                changed: &changed,
                gone: &[],
                highest_modseq: None,
                uid_next: None,
                exists: None,
                full_read_at: None,
                began: None,
            })
            .unwrap();
    };
    catch_up(&mut store, &[DAY]);
    catch_up(&mut store, &["\\Inbox"]);
    let marks = store.marks(THREE).unwrap().unwrap();
    assert!(marks.back_late && !marks.back_elsewhere, "{marks:?}");
    // Nor does the stale label make it come back again.
    catch_up(&mut store, &[DAY]);
    assert!(
        tick(&mut store, until() + 3 * 3600, None)
            .returned
            .is_empty()
    );
}

/// #99: a catch-up's read older than what the store holds is not written:
/// by MODSEQ where the place has one; where none is known, a message the
/// sender settled since the read began is left, and All Mail's
/// HIGHESTMODSEQ stays where it was, for the next catch-up to read it
/// again.
#[test]
fn a_catch_up_never_writes_a_read_older_than_the_store_s() {
    let bench = Bench::new();
    let mut store = seed(&bench);
    bench
        .sql()
        .execute_batch(
            "UPDATE locations SET modseq = 40 WHERE mailbox = 1 AND uid = 12;
             UPDATE mailboxes SET highestmodseq = 30 WHERE id = 1;",
        )
        .unwrap();
    let began = store.last_seq().unwrap();
    // An answer without MODSEQ, written while the catch-up read.
    bench
        .sql()
        .execute(
            "INSERT INTO changes (what, message) VALUES ('settled', 4)",
            [],
        )
        .unwrap();
    let catch_up = |store: &mut Store, rows: &[(u32, u64)], highest: u64, began: i64| {
        let changed: Vec<Changed> = rows
            .iter()
            .map(|(uid, modseq)| Changed {
                uid: *uid,
                flags: Some(vec!["\\Flagged".to_owned()]),
                labels: None,
                modseq: Some(*modseq),
            })
            .collect();
        store
            .caught_up(&CaughtUp {
                mailbox: "[Gmail]/All Mail",
                validity: UidValidity(NonZeroU32::new(7).unwrap()),
                changed: &changed,
                gone: &[],
                highest_modseq: Some(highest),
                uid_next: None,
                exists: None,
                full_read_at: None,
                began: Some(began),
            })
            .unwrap()
    };
    let state = || -> Vec<(String, Option<i64>)> {
        bench
            .sql()
            .prepare(
                "SELECT m.flags, l.modseq FROM messages m
                 JOIN locations l ON l.message = m.id AND l.mailbox = 1
                 WHERE m.id IN (2, 4, 5) ORDER BY m.id",
            )
            .unwrap()
            .query_map([], |r| Ok((r.get(0)?, r.get(1)?)))
            .unwrap()
            .map(Result::unwrap)
            .collect()
    };
    let highest = || -> i64 {
        bench
            .sql()
            .query_row(
                "SELECT highestmodseq FROM mailboxes WHERE id = 1",
                [],
                |r| r.get(0),
            )
            .unwrap()
    };

    let applied = catch_up(&mut store, &[(12, 35), (14, 36), (15, 38)], 45, began);
    assert_eq!((applied.changed, applied.older), (1, 2));
    assert_eq!(
        state(),
        [
            (String::new(), Some(40)),
            ("\\Seen".to_owned(), None),
            ("\\Flagged".to_owned(), Some(38)),
        ]
    );
    assert_eq!(highest(), 30, "the checkpoint held");

    // The next catch-up reads them again, newer: written.
    let began = store.last_seq().unwrap();
    let applied = catch_up(&mut store, &[(12, 41), (14, 46)], 47, began);
    assert_eq!((applied.changed, applied.older), (2, 0));
    assert_eq!(
        state(),
        [
            ("\\Flagged".to_owned(), Some(41)),
            ("\\Flagged".to_owned(), Some(46)),
            ("\\Flagged".to_owned(), Some(38)),
        ]
    );
    assert_eq!(highest(), 47);
}

/// Only a past day's label hocus-owl created, that nothing here carries
/// nor names, is offered for removal.
/// INBOX's places read by a catch-up while the sender settled a message
/// (#189): its place read before is not taken (archived since, it would
/// be back in the inbox until the next catch-up); it is named, for the
/// catch-up to read it again. Another message's place is taken.
#[test]
fn a_place_read_before_a_settle_is_held_back() {
    let bench = Bench::new();
    let mut store = seed(&bench);
    let began = store.last_seq().unwrap();
    bench
        .sql()
        .execute(
            "INSERT INTO changes (what, message) VALUES ('settled', 4)",
            [],
        )
        .unwrap();
    let at = |uid: u32| Uid {
        mailbox: "INBOX".to_owned(),
        validity: UidValidity(NonZeroU32::new(8).unwrap()),
        uid: NonZeroU32::new(uid).unwrap(),
    };
    let places = [(GmMsgId(6001), at(24)), (GmMsgId(7001), at(26))];
    let inbox_uids = |message: i64| -> Vec<i64> {
        bench
            .sql()
            .prepare("SELECT uid FROM locations WHERE message = ?1 AND mailbox = 2 ORDER BY uid")
            .unwrap()
            .query_map([message], |r| r.get(0))
            .unwrap()
            .map(Result::unwrap)
            .collect()
    };
    assert_eq!(
        store.locate(&places, Some(began)).unwrap(),
        vec![GmMsgId(6001)]
    );
    assert_eq!(inbox_uids(4), Vec::<i64>::new());
    assert_eq!(inbox_uids(5), vec![25, 26]);
    // Read again after the settle: taken.
    let began = store.last_seq().unwrap();
    assert_eq!(store.locate(&places, Some(began)).unwrap(), vec![]);
    assert_eq!(inbox_uids(4), vec![24]);
}

#[test]
fn only_past_unused_days_hocus_owl_created_are_offered_for_removal() {
    let bench = Bench::new();
    let mut store = seed(&bench);
    bench
        .sql()
        .execute_batch(
            "INSERT INTO own_labels (name, kind, created_at) VALUES
                 ('Plus tard/2026-11-19', 'later', 1), ('Plus tard/2026-11-18', 'later', 1),
                 ('Plus tard/2026-11-21', 'later', 1), ('Marqué important', 'mark', 1);
             INSERT INTO labels (message, label) VALUES (4, 'Plus tard/2026-11-18');",
        )
        .unwrap();
    // A record still waiting names another past day.
    later(&mut store, NEWER, until(), "Plus tard/2026-11-20");
    assert_eq!(
        store.own_later_past("2026-11-21").unwrap(),
        ["Plus tard/2026-11-19"]
    );
    store.forget_own("Plus tard/2026-11-19").unwrap();
    assert!(store.own_later_past("2026-11-21").unwrap().is_empty());
}

/// The window's "Plus tard" place (ticket 6.11): soonest first, each
/// entry at its due time with its row's line, the root of its labels
/// said; rows tell when one comes back, and how one came back.
#[test]
fn the_plus_tard_place_lists_by_due_time_and_rows_say_when() {
    let bench = Bench::new();
    let mut store = seed(&bench);
    later(&mut store, NEWER, until2(), DAY2);
    later(&mut store, ARCHIVED, until(), DAY);
    let listing = reader(&bench).list(List::Later, None).unwrap();
    let entries: Vec<(ConversationId, i64, bool)> = listing
        .entries
        .iter()
        .filter_map(|e| match e.kind {
            EntryKind::Conversation { id, chips, .. } => Some((id, e.date, chips)),
            EntryKind::Fold(_) => None,
        })
        .collect();
    assert_eq!(
        entries,
        [(ARCHIVED, until(), true), (NEWER, until2(), true)]
    );
    assert_eq!(listing.later_root.as_deref(), Some("Plus tard"));
    assert_eq!(reader(&bench).places(None).unwrap().later, 2);
    let rows = reader(&bench)
        .rows(&[(NEWER, owl_types::LocalId(5))], None)
        .unwrap();
    assert_eq!((rows[0].later, rows[0].back), (Some(until2()), None));

    // Back from elsewhere: its row says it, and has its third line.
    bench
        .sql()
        .execute(
            "INSERT INTO conversation_marks (gm_thrid, back_at, back_elsewhere) VALUES (500, 400, 1)",
            [],
        )
        .unwrap();
    let rows = reader(&bench)
        .rows(&[(THREE, owl_types::LocalId(2))], None)
        .unwrap();
    assert_eq!(
        rows[0].back,
        Some(owl_store::Back {
            at: 400,
            planned: None,
            late: false,
            elsewhere: true,
        })
    );
    let inbox = reader(&bench).list(List::Inbox, None).unwrap();
    assert!(inbox.entries.iter().any(|e| matches!(
        e.kind,
        EntryKind::Conversation {
            id: THREE,
            chips: true,
            ..
        }
    )));
}

/// "Non lu" keeps a conversation of the inbox at its top, newest mark
/// first, until it is opened or the gesture undone (S14, issue #121); one
/// out of the inbox gets no mark.
#[test]
fn non_lu_keeps_a_conversation_on_top_until_it_is_opened() {
    let bench = Bench::new();
    let mut store = seed(&bench);
    assert_eq!(inbox(&bench), [NEWER, THREE]);
    let before = wall_now();
    record(
        &mut store,
        &Gesture::on(GestureKind::MarkUnread, vec![THREE]),
    );
    let since = store.marks(THREE).unwrap().and_then(|m| m.on_top_since);
    assert!(since.is_some_and(|t| t >= before), "{since:?}");
    assert_eq!(inbox(&bench), [THREE, NEWER]);
    let entry = reader(&bench).list(List::Inbox, None).unwrap().entries[0];
    assert!(
        matches!(
            entry.kind,
            EntryKind::Conversation {
                id: THREE,
                on_top: true,
                ..
            }
        ),
        "{entry:?}"
    );
    // Out of the inbox: no mark.
    record(
        &mut store,
        &Gesture::on(GestureKind::MarkUnread, vec![ARCHIVED]),
    );
    assert_eq!(store.marks(ARCHIVED).unwrap(), None);

    // Both on top: the newest mark first.
    record(
        &mut store,
        &Gesture::on(GestureKind::MarkUnread, vec![NEWER]),
    );
    bench
        .sql()
        .execute(
            "UPDATE conversation_marks SET on_top_since = on_top_since - 60 WHERE gm_thrid = 500",
            [],
        )
        .unwrap();
    assert_eq!(inbox(&bench), [NEWER, THREE]);
    bench
        .sql()
        .execute(
            "UPDATE conversation_marks SET on_top_since = on_top_since - 120 WHERE gm_thrid = 700",
            [],
        )
        .unwrap();
    assert_eq!(inbox(&bench), [THREE, NEWER]);

    // Opened: back in its place, the mark gone.
    store.record_opening(THREE, false).unwrap();
    assert_eq!(store.marks(THREE).unwrap(), None);
    assert_eq!(inbox(&bench), [NEWER, THREE]);

    // Annuler on a "Non lu" ends its top too.
    store.record_opening(NEWER, false).unwrap();
    let unread = record(
        &mut store,
        &Gesture::on(GestureKind::MarkUnread, vec![THREE]),
    );
    assert_eq!(inbox(&bench), [THREE, NEWER]);
    assert_eq!(store.undo(&Who::user(), &TIDY).unwrap().record, unread);
    assert_eq!(store.marks(THREE).unwrap(), None);
    assert_eq!(inbox(&bench), [NEWER, THREE]);
}

/// Now, as the store writes its marks: seconds since the epoch, UTC.
fn wall_now() -> i64 {
    std::time::SystemTime::now()
        .duration_since(std::time::UNIX_EPOCH)
        .unwrap()
        .as_secs() as i64
}
