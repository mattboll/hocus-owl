//! Plus tard on the bench (triage.md sections 8, 12 and 14; ticket 6.5):
//! the day's label first, then out of the inbox, and back unread at its
//! time (S12); on a plain server, a day's folder, made when missing; the
//! account's runner stopped before the time and started two hours after
//! it: back once, late, at the top (SYNC-35, S13); two computers on one
//! account: one effect; a label set by the phone comes back that day at
//! 9:00; a snooze replaced; a return after the phone took the label off
//! does nothing; a conversation put back in the inbox elsewhere marked
//! (S15); and the one deletion on a server this sprint allows: a past,
//! empty day's label hocus-owl created, on Gmail only (section 12,
//! "Safety", case 1).
//!
//! The time is the test clock's: nothing waits for real minutes.

use std::time::Duration;

use owl_bench::Sandbox;
use owl_imap::{Owned, Wire};
use owl_store::{Options, RecordId, RecordState, Store, TargetState, Tick};
use owl_sync::{Copy, Outbox, Sender, Sent, Storage, StoreThread};
use owl_types::{ConversationId, Gesture, GestureKind, LATER_LABELS};

use crate::bench::{BUDGET, PATIENCE, account, db, eventually, mail, settings};
use crate::sending::{Kind, Lot, changing, credentials, run, server, until_state};

/// 3 December 2030, 9:00 UTC (the tests run in UTC): the record's time
/// must be ahead of the real clock, which the store checks.
const UNTIL: i64 = 1_922_518_800;
const DAY: &str = "Plus tard/2030-12-03";
const UNTIL2: i64 = UNTIL + 24 * 3600 + 9 * 3600;
const DAY2: &str = "Plus tard/2030-12-04";

/// What hocus-owl owns on the bench's accounts: Plus tard's roots.
fn owned() -> Owned {
    Owned {
        later: LATER_LABELS.iter().map(|r| (*r).to_owned()).collect(),
        ..Owned::default()
    }
}

/// When a day is at 9:00 here (UTC in the tests).
fn nine(day: &str) -> Option<i64> {
    let date = chrono::NaiveDate::parse_from_str(day, "%Y-%m-%d").ok()?;
    Some(date.and_hms_opt(9, 0, 0)?.and_utc().timestamp())
}

/// One look of the Plus tard clock at `now`.
async fn tick(storage: &StoreThread, now: i64) -> Tick {
    storage
        .run(move |s| s.later_tick(now, None, None, &nine))
        .await
        .unwrap()
        .unwrap()
}

/// Sends what waits over a new gesture session under Plus tard's roots;
/// with `today`, the past days' labels tidied once nothing waits.
async fn send_from(storage: &StoreThread, addr: std::net::SocketAddr, today: Option<&str>) {
    let mut session =
        owl_imap::connect_gestures(&server(addr), &credentials(), &Wire::default(), &owned())
            .await
            .expect("a gesture session");
    let sent = Sender::new(storage)
        .tidying(today.map(str::to_owned))
        .send(&mut session)
        .await
        .expect("sent");
    assert_eq!(sent, Sent::All);
    let _ = session.logout().await;
}

async fn send(lot: &Lot<'_>) {
    send_from(&lot.storage, lot.bench.proxy.addr(), None).await;
}

fn later(on: ConversationId, until: i64, day: &str) -> Gesture {
    Gesture::on(GestureKind::Later, vec![on])
        .until(until)
        .with_label(day)
}

/// The changing commands sent since `from`.
fn sent_since(lot: &Lot<'_>, from: usize) -> Vec<String> {
    changing(&lot.commands_since(from))
}

/// Gmail's labels and flags of the message `msgid`.
async fn gmail_of(lot: &Lot<'_>, msgid: u64) -> (Vec<String>, Vec<String>) {
    lot.gmail_state().await[&msgid].clone()
}

fn has(list: &[String], item: &str) -> bool {
    list.iter().any(|x| x == item)
}

fn returns(lot: &Lot<'_>) -> i64 {
    db(&lot.bench.store)
        .query_row(
            "SELECT count(*) FROM journal WHERE origin = 'later'",
            [],
            |r| r.get(0),
        )
        .unwrap()
}

/// `n` read mails in the inbox, copied: on Gmail one conversation of
/// them all (a plain server's need References for that, which the bench's
/// mail has not: there, `n` is 1). Its id, and the mails' UIDs in INBOX,
/// newest first.
async fn read_mails(lot: &Lot<'_>, seed: u32, n: u32) -> (ConversationId, Vec<u32>) {
    assert!(n == 1 || lot.kind == Kind::Gmail);
    let uids = lot.seed(seed, n);
    if lot.kind == Kind::Gmail {
        lot.thread(&uids);
    }
    for uid in &uids {
        lot.bench.dovecot.phone().flag("INBOX", *uid, "\\Seen");
    }
    lot.copy().await;
    (lot.conversation(seed, 1), uids)
}

// --- S12, on Gmail and on a plain server ---

/// On Gmail: the day's label, then `\Inbox` off; at its time, `\Inbox`
/// back, the newest mail unread, the label off, read from the server
/// first.
#[tokio::test]
async fn s12_on_gmail_the_label_first_then_back_unread_at_its_time() {
    let sandbox = Sandbox::new();
    let lot = Lot::new(&sandbox, Kind::Gmail);
    let (conversation, uids) = read_mails(&lot, 70, 2).await;
    let msgids: Vec<u64> = uids
        .iter()
        .map(|u| lot.bench.dovecot.msgid("INBOX", *u))
        .collect();
    let from = lot.bench.proxy.commands().len();
    let id = lot.record(later(conversation, UNTIL, DAY)).await;
    send(&lot).await;
    let sent = sent_since(&lot, from);
    assert_eq!(sent.len(), 2, "{sent:?}");
    assert!(
        sent[0].ends_with(&format!(" +X-GM-LABELS (\"{DAY}\")")),
        "{sent:?}"
    );
    assert!(sent[1].ends_with(" -X-GM-LABELS (\\Inbox)"), "{sent:?}");
    assert_eq!(lot.record_of(id).await.state, RecordState::Done);
    for msgid in &msgids {
        let (_, labels) = gmail_of(&lot, *msgid).await;
        assert!(has(&labels, DAY) && !has(&labels, "\\Inbox"), "{labels:?}");
    }

    assert!(tick(&lot.storage, UNTIL - 60).await.returned.is_empty());
    let due = tick(&lot.storage, UNTIL + 30).await;
    assert_eq!((due.returned.len(), due.late), (1, 0));
    let from = lot.bench.proxy.commands().len();
    send(&lot).await;
    let sent = sent_since(&lot, from);
    assert_eq!(sent.len(), 3, "{sent:?}");
    assert!(sent[0].contains("UNCHANGEDSINCE") && sent[0].ends_with(" +X-GM-LABELS (\\Inbox)"));
    assert!(sent[1].contains("UNCHANGEDSINCE") && sent[1].ends_with(" -FLAGS (\\Seen)"));
    assert!(
        sent[2].ends_with(&format!(" -X-GM-LABELS (\"{DAY}\")")),
        "{sent:?}"
    );
    let back = lot.record_of(due.returned[0]).await;
    assert_eq!(back.state, RecordState::Done);
    for (i, msgid) in msgids.iter().enumerate() {
        let (flags, labels) = gmail_of(&lot, *msgid).await;
        assert!(has(&labels, "\\Inbox") && !has(&labels, DAY), "{labels:?}");
        // The newest (the first seeded is the newest) back unread.
        assert_eq!(has(&flags, "\\Seen"), i != 0, "{i}: {flags:?}");
    }
}

/// On a plain server: a day's folder, made when missing, the mail moved
/// there; a gesture recorded after it no longer waits behind it; at its
/// time, back to INBOX unread. The folder stays: a plain server's folder
/// is never deleted.
#[tokio::test]
async fn s12_on_a_plain_server_a_day_s_folder_and_back() {
    let sandbox = Sandbox::new();
    let lot = Lot::new(&sandbox, Kind::Plain);
    let (conversation, _) = read_mails(&lot, 71, 1).await;
    let other = lot.seed(72, 1);
    lot.catch_up().await;
    let from = lot.bench.proxy.commands().len();
    let id = lot.record(later(conversation, UNTIL, DAY)).await;
    let after = lot
        .record(Gesture::on(
            GestureKind::MarkRead,
            vec![lot.conversation(72, 1)],
        ))
        .await;
    send(&lot).await;
    let sent = sent_since(&lot, from);
    assert_eq!(sent.len(), 3, "{sent:?}");
    assert_eq!(sent[0], format!("CREATE \"{DAY}\""));
    assert!(sent[1].starts_with("UID MOVE ") && sent[1].ends_with(&format!(" \"{DAY}\"")));
    assert!(sent[2].ends_with(" +FLAGS (\\Seen)"), "{sent:?}");
    assert_eq!(lot.record_of(id).await.state, RecordState::Done);
    assert_eq!(lot.record_of(after).await.state, RecordState::Done);
    assert_eq!(lot.bench.dovecot.uids(DAY).len(), 1);
    assert_eq!(lot.bench.dovecot.uids("INBOX"), other);

    let due = tick(&lot.storage, UNTIL + 30).await;
    assert_eq!(due.returned.len(), 1);
    let from = lot.bench.proxy.commands().len();
    send(&lot).await;
    let sent = sent_since(&lot, from);
    assert_eq!(sent.len(), 2, "{sent:?}");
    assert!(sent[0].ends_with(" -FLAGS (\\Seen)"), "{sent:?}");
    assert!(
        sent[1].starts_with("UID MOVE ") && sent[1].ends_with(" \"INBOX\""),
        "{sent:?}"
    );
    assert_eq!(
        lot.record_of(due.returned[0]).await.state,
        RecordState::Done
    );
    let state = lot.plain_state(71, &["INBOX", DAY]);
    assert_eq!(state[&1], [("INBOX".to_owned(), Vec::<String>::new())]);
    assert!(lot.bench.dovecot.uids(DAY).is_empty());
    assert!(
        lot.bench
            .proxy
            .commands()
            .iter()
            .all(|c| c.verb != "DELETE")
    );
}

// --- SYNC-35, S13 ---

/// The account's runner stopped before the time and started two hours
/// after it: before anything else is sent, the return; once, late, at the
/// top of the inbox, unread; and no other look brings it back again.
#[tokio::test]
async fn sync_35_s13_off_at_its_time_back_once_late_at_the_top() {
    let sandbox = Sandbox::new();
    let lot = Lot::new(&sandbox, Kind::Gmail);
    let (conversation, uids) = read_mails(&lot, 73, 2).await;
    let newer = lot.seed(74, 1);
    lot.catch_up().await;
    let msgid = lot.bench.dovecot.msgid("INBOX", uids[0]);
    let clock = lot.bench.clock();
    clock.set(UNTIL - 3600);
    let id = lot.record(later(conversation, UNTIL, DAY)).await;
    let outbox = Outbox::default();
    let owned = tokio::sync::watch::channel(owned()).1;
    let running = run(&lot, owl_config::Presence::Notify, &outbox, owned.clone());
    until_state(&lot, id, RecordState::Done, PATIENCE).await;
    running.stop().await;
    assert_eq!(returns(&lot), 0);

    // Off at 9:00; on again at 11:00.
    clock.set(UNTIL + 2 * 3600);
    let running = run(&lot, owl_config::Presence::Notify, &outbox, owned);
    eventually(PATIENCE, "the return recorded", || returns(&lot) == 1).await;
    let back: i64 = db(&lot.bench.store)
        .query_row("SELECT id FROM journal WHERE origin = 'later'", [], |r| {
            r.get(0)
        })
        .unwrap();
    until_state(&lot, RecordId(back), RecordState::Done, PATIENCE).await;
    // A few more looks of the clock, and catch-ups: nothing more.
    tokio::time::sleep(Duration::from_millis(1_500)).await;
    running.stop().await;
    assert_eq!(returns(&lot), 1, "back once");
    // A catch-up may have read the server just before the return and
    // written it after: the next one, as the runner would, sets it right.
    lot.catch_up().await;
    let (flags, labels) = gmail_of(&lot, msgid).await;
    assert!(has(&labels, "\\Inbox") && !has(&labels, DAY), "{labels:?}");
    assert!(!has(&flags, "\\Seen"), "back unread: {flags:?}");
    let reader = owl_store::Reader::open(&lot.bench.store, &account()).unwrap();
    let marks = reader.marks(conversation).unwrap().unwrap();
    assert!(marks.back_late && !marks.back_elsewhere, "{marks:?}");
    assert_eq!(marks.back_planned, Some(UNTIL));
    let inbox = reader.list(owl_store::List::Inbox, None).unwrap();
    let first = match inbox.entries[0].kind {
        owl_store::EntryKind::Conversation { id, .. } => id,
        owl_store::EntryKind::Fold(_) => panic!("a fold"),
    };
    assert_eq!(first, conversation, "at the top, above newer mail");
    assert_eq!(inbox.entries.len(), 1 + newer.len());
}

/// Two computers, one account: the first to send brings it back; the
/// other's return, read from the server, finds the label gone and does
/// nothing; neither brings it back again.
#[tokio::test]
async fn sync_35_two_computers_one_effect_no_flapping() {
    let sandbox = Sandbox::new();
    let lot = Lot::new(&sandbox, Kind::Gmail);
    let (conversation, uids) = read_mails(&lot, 75, 2).await;
    let msgid = lot.bench.dovecot.msgid("INBOX", uids[0]);
    lot.record(later(conversation, UNTIL, DAY)).await;
    send(&lot).await;

    // The other computer's copy, made since: it finds the label set
    // elsewhere, due that day at 9:00, the time chosen here.
    let other_dir = sandbox.root().join("other-store");
    let other = StoreThread::spawn(other_store(&other_dir));
    let clock = lot.bench.clock();
    {
        let copy = Copy::new(&other, &clock, settings(BUDGET));
        let mut session = lot.reading().await;
        copy.run(&mut session).await.expect("the other copy");
        let _ = session.logout().await;
        other
            .run(owl_sync::threads::thread_new)
            .await
            .unwrap()
            .unwrap();
    }
    assert_eq!(tick(&other, UNTIL - 3600).await.returned.len(), 0);
    let kept = other.run(|s| s.later()).await.unwrap().unwrap();
    assert_eq!(kept.len(), 1);
    assert_eq!((kept[0].due, kept[0].record), (UNTIL, None));

    // Both look at 9:01: two returns, one effect.
    let here = tick(&lot.storage, UNTIL + 60).await;
    let there = tick(&other, UNTIL + 60).await;
    assert_eq!((here.returned.len(), there.returned.len()), (1, 1));
    let from = lot.bench.proxy.commands().len();
    send(&lot).await;
    assert_eq!(sent_since(&lot, from).len(), 3);
    let from = lot.bench.proxy.commands().len();
    send_from(&other, lot.bench.proxy.addr(), None).await;
    assert!(sent_since(&lot, from).is_empty(), "the other sends nothing");
    let theirs = other
        .run(move |s| s.record_of(there.returned[0]))
        .await
        .unwrap()
        .unwrap()
        .unwrap();
    assert_eq!(theirs.state, RecordState::Done);
    assert!(theirs.targets.iter().all(|t| t.state == TargetState::Moot));
    let (flags, labels) = gmail_of(&lot, msgid).await;
    assert!(has(&labels, "\\Inbox") && !has(&labels, DAY), "{labels:?}");
    assert!(!has(&flags, "\\Seen"));

    // Caught up, both look again: nothing comes back, nothing is sent.
    lot.catch_up().await;
    let from = lot.bench.proxy.commands().len();
    for storage in [&*lot.storage, &other] {
        assert!(tick(storage, UNTIL + 3600).await.returned.is_empty());
        send_from(storage, lot.bench.proxy.addr(), None).await;
    }
    assert!(sent_since(&lot, from).is_empty());
}

fn other_store(dir: &std::path::Path) -> Store {
    let mut store = Store::open(dir, &account(), Options { reserve: 1_000_000 }).unwrap();
    let mut state = store.sync_state().unwrap();
    state.phase = owl_store::CopyPhase::Headers;
    store.set_sync_state(&state).unwrap();
    store
}

// --- Labels set elsewhere, a snooze replaced, the label taken off ---

/// The phone sets an archived conversation aside for today: it comes back
/// today at 9:00, unread.
#[tokio::test]
async fn a_label_set_by_the_phone_comes_back_that_day_at_nine() {
    let sandbox = Sandbox::new();
    let lot = Lot::new(&sandbox, Kind::Gmail);
    let (conversation, _) = read_mails(&lot, 76, 2).await;
    lot.record(Gesture::on(GestureKind::Archive, vec![conversation]))
        .await;
    send(&lot).await;
    let archived = lot.bench.dovecot.uids("Archive");
    assert_eq!(archived.len(), 2);
    for uid in &archived {
        lot.bench.dovecot.phone().label("Archive", *uid, DAY);
    }
    lot.catch_up().await;
    assert!(tick(&lot.storage, UNTIL - 3600).await.returned.is_empty());
    let kept = lot.storage.run(|s| s.later()).await.unwrap().unwrap();
    assert_eq!(kept.len(), 1);
    assert_eq!(
        (kept[0].conversation, kept[0].due, kept[0].record),
        (conversation, UNTIL, None)
    );
    let due = tick(&lot.storage, UNTIL + 60).await;
    assert_eq!((due.returned.len(), due.late), (1, 0));
    send(&lot).await;
    for (_, (flags, labels)) in lot.gmail_state().await {
        assert!(has(&labels, "\\Inbox") && !has(&labels, DAY), "{labels:?}");
        let _ = flags;
    }
    let unread = lot
        .gmail_state()
        .await
        .values()
        .filter(|(flags, _)| !has(flags, "\\Seen"))
        .count();
    assert_eq!(unread, 1, "its newest mail unread");
}

/// Set aside again from Plus tard, on a plain server: the mail moves from
/// one day's folder to the other's; the first time brings nothing back,
/// the second does.
#[tokio::test]
async fn a_snooze_replaced_comes_back_at_its_new_time() {
    let sandbox = Sandbox::new();
    let lot = Lot::new(&sandbox, Kind::Plain);
    let (conversation, _) = read_mails(&lot, 77, 1).await;
    lot.record(later(conversation, UNTIL, DAY)).await;
    send(&lot).await;
    let from = lot.bench.proxy.commands().len();
    lot.record(later(conversation, UNTIL2, DAY2)).await;
    send(&lot).await;
    let sent = sent_since(&lot, from);
    assert_eq!(sent.len(), 2, "{sent:?}");
    assert_eq!(sent[0], format!("CREATE \"{DAY2}\""));
    assert!(sent[1].ends_with(&format!(" \"{DAY2}\"")), "{sent:?}");
    assert!(lot.bench.dovecot.uids(DAY).is_empty());
    assert_eq!(lot.bench.dovecot.uids(DAY2).len(), 1);

    assert!(tick(&lot.storage, UNTIL + 60).await.returned.is_empty());
    let due = tick(&lot.storage, UNTIL2 + 60).await;
    assert_eq!(due.returned.len(), 1);
    send(&lot).await;
    assert_eq!(lot.bench.dovecot.uids("INBOX").len(), 1);
    assert!(lot.bench.dovecot.uids(DAY2).is_empty());
}

/// The phone took the label off before the time: a return the store
/// still believed in reads the server first and sends nothing; once
/// caught up, nothing comes back at all.
#[tokio::test]
async fn a_return_after_the_phone_took_the_label_off_does_nothing() {
    let sandbox = Sandbox::new();
    let lot = Lot::new(&sandbox, Kind::Gmail);
    let (conversation, uids) = read_mails(&lot, 78, 2).await;
    let msgids: Vec<u64> = uids
        .iter()
        .map(|u| lot.bench.dovecot.msgid("INBOX", *u))
        .collect();
    lot.record(later(conversation, UNTIL, DAY)).await;
    send(&lot).await;
    for uid in lot.bench.dovecot.uids("Archive") {
        lot.bench.dovecot.phone().unlabel("Archive", uid, DAY);
    }
    let due = tick(&lot.storage, UNTIL + 60).await;
    assert_eq!(due.returned.len(), 1);
    let from = lot.bench.proxy.commands().len();
    send(&lot).await;
    assert!(sent_since(&lot, from).is_empty(), "nothing sent");
    let back = lot.record_of(due.returned[0]).await;
    assert_eq!(back.state, RecordState::Done);
    assert!(back.targets.iter().all(|t| t.state == TargetState::Moot));
    for msgid in &msgids {
        let (flags, labels) = gmail_of(&lot, *msgid).await;
        assert!(
            !has(&labels, "\\Inbox") && has(&flags, "\\Seen"),
            "{labels:?}"
        );
    }

    // Seen by a catch-up first: nothing comes back at all.
    let sandbox = Sandbox::new();
    let lot = Lot::new(&sandbox, Kind::Gmail);
    let (conversation, _) = read_mails(&lot, 79, 2).await;
    lot.record(later(conversation, UNTIL, DAY)).await;
    send(&lot).await;
    for uid in lot.bench.dovecot.uids("Archive") {
        lot.bench.dovecot.phone().unlabel("Archive", uid, DAY);
    }
    lot.catch_up().await;
    assert!(tick(&lot.storage, UNTIL + 60).await.returned.is_empty());
    assert!(
        lot.storage
            .run(|s| s.later())
            .await
            .unwrap()
            .unwrap()
            .is_empty()
    );
    assert_eq!(returns(&lot), 0);
}

// --- S15 ---

/// An old conversation gets `\Inbox` back from the phone (as Gmail's own
/// snooze returns it): "de retour dans la boîte", sorted at that time,
/// and no record made.
#[tokio::test]
async fn s15_an_old_conversation_back_from_elsewhere_is_marked() {
    let sandbox = Sandbox::new();
    let lot = Lot::new(&sandbox, Kind::Gmail);
    let (conversation, _) = read_mails(&lot, 80, 2).await;
    lot.record(Gesture::on(GestureKind::Archive, vec![conversation]))
        .await;
    send(&lot).await;
    let newer = lot.seed(81, 1);
    lot.catch_up().await;
    let records = || {
        db(&lot.bench.store)
            .query_row("SELECT count(*) FROM journal", [], |r| r.get::<_, i64>(0))
            .unwrap()
    };
    let before = records();
    for uid in lot.bench.dovecot.uids("Archive") {
        lot.bench.dovecot.phone().move_to("Archive", uid, "INBOX");
    }
    let at = owl_sync::SystemClock;
    let since = owl_sync::Clock::now(&at);
    lot.catch_up().await;
    assert_eq!(records(), before, "no record");
    let reader = owl_store::Reader::open(&lot.bench.store, &account()).unwrap();
    let marks = reader.marks(conversation).unwrap().unwrap();
    assert!(marks.back_elsewhere, "{marks:?}");
    assert!(marks.back_at.is_some_and(|t| t >= since), "{marks:?}");
    let inbox = reader.list(owl_store::List::Inbox, None).unwrap();
    let ids: Vec<ConversationId> = inbox
        .entries
        .iter()
        .filter_map(|e| match e.kind {
            owl_store::EntryKind::Conversation { id, .. } => Some(id),
            owl_store::EntryKind::Fold(_) => None,
        })
        .collect();
    assert_eq!(ids[0], conversation, "sorted when it came back");
    assert_eq!(ids.len(), 1 + newer.len());
}

// --- Safety, case 1 ---

/// The store's database, writable, past the store's API: the labels
/// hocus-owl created on past days, as earlier sendings left them.
fn own(lot: &Lot<'_>, names: &[&str]) {
    let db = rusqlite::Connection::open(lot.bench.store.join(owl_store::DATABASE)).unwrap();
    for name in names {
        db.execute(
            "INSERT INTO own_labels (name, kind, created_at) VALUES (?1, 'later', 1)",
            [name],
        )
        .unwrap();
    }
}

/// On Gmail, once nothing waits: one `DELETE`, right after `STATUS` said
/// 0, of the past, empty day's label hocus-owl created; none of one
/// holding mail, of today's, of one it did not create. On a plain server,
/// no folder ever.
#[tokio::test]
async fn safety_case_1_only_a_past_empty_label_hocus_owl_created_is_deleted() {
    const TODAY: &str = "2026-11-21";
    let past = "Plus tard/2026-11-19";
    let holding = "Plus tard/2026-11-18";
    let today = "Plus tard/2026-11-21";
    let not_ours = "Plus tard/2026-11-17";

    let sandbox = Sandbox::new();
    let lot = Lot::new(&sandbox, Kind::Gmail);
    lot.seed(82, 1);
    lot.copy().await;
    let phone = lot.bench.dovecot.phone();
    for name in [past, holding, today, not_ours] {
        phone.create(name);
    }
    lot.bench
        .seed(holding, &[(mail(83, 1, 600, None), crate::bench::T0)]);
    own(&lot, &[past, holding, today]);
    let from = lot.bench.proxy.commands().len();
    send_from(&lot.storage, lot.bench.proxy.addr(), Some(TODAY)).await;
    let commands = lot.commands_since(from);
    let deletes: Vec<usize> = commands
        .iter()
        .enumerate()
        .filter(|(_, c)| c.verb == "DELETE")
        .map(|(i, _)| i)
        .collect();
    assert_eq!(deletes.len(), 1, "{commands:?}");
    let delete = &commands[deletes[0]];
    assert!(
        delete.line.ends_with(&format!("DELETE \"{past}\"")),
        "{delete:?}"
    );
    let status = &commands[deletes[0] - 1];
    assert!(
        status.verb == "STATUS" && status.line.contains(&format!("\"{past}\"")),
        "{status:?}"
    );
    let named = |name: &str| commands.iter().any(|c| c.line.contains(name));
    assert!(!named(today) && !named(not_ours), "{commands:?}");
    assert_eq!(lot.bench.dovecot.uids(holding).len(), 1);
    let kept: Vec<String> = {
        let db = db(&lot.bench.store);
        let mut statement = db
            .prepare("SELECT name FROM own_labels ORDER BY name")
            .unwrap();
        statement
            .query_map([], |r| r.get(0))
            .unwrap()
            .map(Result::unwrap)
            .collect()
    };
    assert_eq!(kept, [holding, today], "the deleted one forgotten");
    // A second sending the same day: the label holding mail is asked
    // again, and still left.
    let from = lot.bench.proxy.commands().len();
    send_from(&lot.storage, lot.bench.proxy.addr(), Some(TODAY)).await;
    assert!(
        lot.commands_since(from).iter().all(|c| c.verb != "DELETE"),
        "nothing more deleted"
    );

    // A plain server: its folder's DELETE would delete its mail. Never.
    let sandbox = Sandbox::new();
    let lot = Lot::new(&sandbox, Kind::Plain);
    lot.seed(84, 1);
    lot.copy().await;
    lot.bench.dovecot.phone().create(past);
    own(&lot, &[past]);
    let from = lot.bench.proxy.commands().len();
    send_from(&lot.storage, lot.bench.proxy.addr(), Some(TODAY)).await;
    assert!(
        lot.commands_since(from)
            .iter()
            .all(|c| c.verb != "DELETE" && !c.line.contains(past)),
    );
}
