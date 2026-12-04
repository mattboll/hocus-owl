//! Which mail notifies, as the store hands it out (daily-use.md, section
//! 1.1; #139): an important conversation unread in the inbox with new mail
//! from keeping up, under a day old, told once; never the copy's mail,
//! read mail, mail not important (until it is marked: S7), a suspect one
//! marked, or mail over a day old; a mail without its body waits for its
//! verdict; a conversation set apart is told without its subject; a
//! conversation read or archived is done; a Plus tard return is told once
//! when important.

use std::collections::HashSet;
use std::time::Instant;

use owl_facts::{Auth, Deception, Facts};
use owl_store::{Apart, Content, ConversationId, NOTIFY_WITHIN, Pace, Store, Telling, ToTell, Who};
use owl_types::{Actor, AgentName, Gesture, GestureKind, LocalId, Origin};

use crate::common::{Bench, Mail};
use crate::journal::TIDY;

const MARK: &str = "Marqué important";

pub(crate) fn now() -> i64 {
    std::time::SystemTime::now()
        .duration_since(std::time::UNIX_EPOCH)
        .unwrap()
        .as_secs() as i64
}

/// What a mail is.
#[derive(Clone, Copy, Default)]
pub(crate) struct Kind {
    pub(crate) direct: bool,
    pub(crate) read: bool,
    pub(crate) suspect: bool,
    pub(crate) secret: bool,
    /// Its whole body here, its verdict known; else its headers only.
    pub(crate) whole: bool,
    /// How long before now it reached the server.
    pub(crate) ago: i64,
}

pub(crate) const DIRECT: Kind = Kind {
    direct: true,
    read: false,
    suspect: false,
    secret: false,
    whole: true,
    ago: 60,
};

/// Mail number `n` in its own conversation, in the inbox, as keeping up
/// stores it (`new`) or as the copy does.
pub(crate) fn put(store: &mut Store, n: u64, kind: Kind, new: bool) -> LocalId {
    let mail = Mail::new(n);
    let mut message = mail.message();
    message.internal_date = now() - kind.ago;
    message.flags = if kind.read {
        vec!["\\Seen".to_owned()]
    } else {
        Vec::new()
    };
    message.apart = Apart {
        reasons: if kind.secret {
            owl_types::apart::SECRET
        } else {
            0
        },
        version: 1,
    };
    message.facts = Some(Facts {
        direct: kind.direct,
        auth: kind.suspect.then(|| Auth {
            spf: Some("fail".to_owned()),
            dkim: Some("fail".to_owned()),
            dmarc: Some("fail".to_owned()),
        }),
        deceptive_links: if kind.suspect {
            vec![Deception {
                text_domain: "banque.example".to_owned(),
                target_domain: "voleur.example".to_owned(),
            }]
        } else {
            Vec::new()
        },
        ..Facts::default()
    });
    if !new {
        return store.put(&message).unwrap().id();
    }
    let mut headers = message.clone();
    headers.content = Content::Headers {
        size: mail.raw.len() as u64,
    };
    headers.fetch = None;
    headers.visible_text.clear();
    headers.attachments.clear();
    headers.apart = Apart::default();
    let id = store.put_arrived(&[headers]).unwrap()[0].id();
    if kind.whole {
        store.complete(id, &message).unwrap();
    }
    id
}

/// The store, its rules at version 1: mail checked under them is known.
pub(crate) fn open(bench: &Bench) -> Store {
    let mut store = bench.open();
    store.set_apart_version(1).unwrap();
    store
}

fn take(store: &mut Store) -> Telling {
    store.take_to_tell(now(), &HashSet::new(), &[]).unwrap()
}

fn told(telling: &Telling) -> Vec<LocalId> {
    telling
        .tell
        .iter()
        .map(|t| *t.messages.last().unwrap())
        .collect()
}

pub(crate) fn conversation(bench: &Bench, id: LocalId) -> ConversationId {
    let key: i64 = bench
        .sql()
        .query_row(
            "SELECT coalesce(thread, -id) FROM messages WHERE id = ?1",
            [id.0],
            |r| r.get(0),
        )
        .unwrap();
    ConversationId::from_key(key)
}

fn agent() -> Who {
    Who {
        actor: Actor::Agent(AgentName::new("secretaire").unwrap()),
        origin: Origin::Mcp,
    }
}

pub(crate) fn gesture(store: &mut Store, who: &Who, gesture: Gesture) {
    store
        .record(who, &gesture, &TIDY, &mut Pace::new(), Instant::now())
        .unwrap();
}

fn notified_at(bench: &Bench, id: LocalId) -> Option<i64> {
    bench
        .sql()
        .query_row(
            "SELECT notified_at FROM messages WHERE id = ?1",
            [id.0],
            |r| r.get(0),
        )
        .unwrap()
}

/// The feed tells what a person waits to see (a new mail, a gesture) from
/// what the copy stores, which a window may be told of once a second
/// (smoothness.md, section 1.3).
#[test]
fn the_feed_tells_new_mail_and_gestures_from_the_copy() {
    let bench = Bench::new();
    let mut store = open(&bench);
    let before = store.last_seq().unwrap();
    let copied = put(&mut store, 1, DIRECT, false);
    let moved = store.moved_since(before).unwrap();
    assert!(moved.rows && !moved.prompt, "{moved:?}");

    let before = store.last_seq().unwrap();
    put(&mut store, 2, DIRECT, true);
    let moved = store.moved_since(before).unwrap();
    assert!(moved.rows && moved.prompt, "{moved:?}");

    let before = store.last_seq().unwrap();
    gesture(
        &mut store,
        &Who::user(),
        Gesture::on_messages(GestureKind::MarkUnread, vec![copied]),
    );
    assert!(store.moved_since(before).unwrap().prompt);
}

#[test]
fn a_person_s_new_mail_is_told_once_the_copy_s_never() {
    let bench = Bench::new();
    let mut store = open(&bench);
    let copied = put(&mut store, 1, DIRECT, false);
    assert!(
        notified_at(&bench, copied).is_some(),
        "the copy's: done with"
    );
    assert_eq!(take(&mut store), Telling::default());

    let new = put(&mut store, 2, DIRECT, true);
    assert_eq!(notified_at(&bench, new), None);
    let telling = take(&mut store);
    assert_eq!(
        telling.tell,
        [ToTell {
            conversation: conversation(&bench, new),
            messages: vec![new],
            sender: "Ada Lovelace".to_owned(),
            subject: "Message 2".to_owned(),
            apart: false,
            date: telling.tell[0].date,
            returned: false,
        }]
    );
    assert!(notified_at(&bench, new).is_some());
    // Once, ever.
    assert_eq!(take(&mut store), Telling::default());
}

#[test]
fn only_important_unread_inbox_mail_of_the_last_day_is_told() {
    let bench = Bench::new();
    let mut store = open(&bench);
    let read = put(
        &mut store,
        1,
        Kind {
            read: true,
            ..DIRECT
        },
        true,
    );
    let old = put(
        &mut store,
        2,
        Kind {
            ago: NOTIFY_WITHIN + 60,
            ..DIRECT
        },
        true,
    );
    let plain = Kind {
        direct: false,
        ..DIRECT
    };
    let ordinary = put(&mut store, 3, plain, true);
    let suspect = put(
        &mut store,
        4,
        Kind {
            suspect: true,
            ..plain
        },
        true,
    );
    assert_eq!(take(&mut store), Telling::default());
    // Past the day, done with; the others may still be told.
    assert!(notified_at(&bench, old).is_some());
    assert_eq!(notified_at(&bench, ordinary), None);

    // S7: the agent's mark makes the ordinary mail important; never the
    // suspect one.
    for id in [ordinary, suspect] {
        let marked = Gesture::on(GestureKind::MarkImportant, vec![conversation(&bench, id)])
            .with_label(MARK);
        gesture(&mut store, &agent(), marked);
    }
    assert_eq!(told(&take(&mut store)), [ordinary]);
    // Read, then unread again: told already.
    gesture(
        &mut store,
        &Who::user(),
        Gesture::on_messages(GestureKind::MarkUnread, vec![read]),
    );
    assert_eq!(told(&take(&mut store)), [read]);
    assert_eq!(take(&mut store), Telling::default());
}

#[test]
fn a_mail_waits_for_its_verdict_and_a_secret_shows_its_sender_only() {
    let bench = Bench::new();
    let mut store = open(&bench);
    let headers = put(
        &mut store,
        1,
        Kind {
            whole: false,
            ..DIRECT
        },
        true,
    );
    // Whole, but come with it: told with it.
    let with = put(&mut store, 3, DIRECT, true);
    let telling = take(&mut store);
    assert_eq!(
        (telling.tell.len(), telling.waiting.clone()),
        (0, vec![headers])
    );
    assert_eq!(notified_at(&bench, headers), None, "not done with");
    assert_eq!(notified_at(&bench, with), None, "not done with");
    // Waited long enough: told, without its subject; the other with it.
    let waited = HashSet::from([headers]);
    let telling = store.take_to_tell(now(), &waited, &[]).unwrap();
    assert_eq!(told(&telling), [with, headers]);
    assert!(telling.tell[1].apart);
    assert!(!telling.tell[0].apart);

    let secret = put(
        &mut store,
        2,
        Kind {
            secret: true,
            ..DIRECT
        },
        true,
    );
    let telling = take(&mut store);
    assert_eq!(told(&telling), [secret]);
    assert!(telling.tell[0].apart);
    assert_eq!(telling.tell[0].sender, "Ada Lovelace");
}

#[test]
fn a_conversation_read_or_archived_is_done() {
    let bench = Bench::new();
    let mut store = open(&bench);
    let one = put(&mut store, 1, DIRECT, true);
    let two = put(&mut store, 2, DIRECT, true);
    assert_eq!(told(&take(&mut store)), [two, one], "newest first");
    let open = [conversation(&bench, one), conversation(&bench, two)];
    let looked = store.take_to_tell(now(), &HashSet::new(), &open).unwrap();
    assert_eq!(looked.done, Vec::<ConversationId>::new());

    gesture(
        &mut store,
        &Who::user(),
        Gesture::on(GestureKind::MarkRead, vec![open[0]]),
    );
    gesture(
        &mut store,
        &Who::user(),
        Gesture::on(GestureKind::Archive, vec![open[1]]),
    );
    let looked = store.take_to_tell(now(), &HashSet::new(), &open).unwrap();
    assert_eq!(looked.done, open);
}

#[test]
fn a_plus_tard_return_is_told_once_when_important() {
    let bench = Bench::new();
    let mut store = open(&bench);
    let important = put(&mut store, 1, DIRECT, true);
    let ordinary = put(
        &mut store,
        2,
        Kind {
            direct: false,
            ..DIRECT
        },
        true,
    );
    assert_eq!(told(&take(&mut store)), [important]);
    let until = now() + 120;
    let day = format!("Plus tard/{}", owl_sync_day(until));
    for id in [important, ordinary] {
        let on = conversation(&bench, id);
        gesture(
            &mut store,
            &Who::user(),
            Gesture::on(GestureKind::Later, vec![on])
                .until(until)
                .with_label(&day),
        );
    }
    assert_eq!(take(&mut store), Telling::default(), "out of the inbox");
    let back = until + 5;
    let tick = store
        .later_tick(back, None, Some(back - 1), &|_| None)
        .unwrap();
    assert_eq!(tick.returned.len(), 2);
    let telling = store.take_to_tell(back + 1, &HashSet::new(), &[]).unwrap();
    assert_eq!(told(&telling), [important]);
    assert!(telling.tell[0].returned);
    assert_eq!(
        store.take_to_tell(back + 2, &HashSet::new(), &[]).unwrap(),
        Telling::default()
    );
}

/// The day `at` falls on, UTC (the tests' time zone).
pub(crate) fn owl_sync_day(at: i64) -> String {
    let days = at.div_euclid(86_400);
    // Howard Hinnant's civil-from-days.
    let z = days + 719_468;
    let era = z.div_euclid(146_097);
    let doe = z - era * 146_097;
    let yoe = (doe - doe / 1_460 + doe / 36_524 - doe / 146_096) / 365;
    let doy = doe - (365 * yoe + yoe / 4 - yoe / 100);
    let mp = (5 * doy + 2) / 153;
    let d = doy - (153 * mp + 2) / 5 + 1;
    let m = if mp < 10 { mp + 3 } else { mp - 9 };
    let y = yoe + era * 400 + i64::from(m <= 2);
    format!("{y:04}-{m:02}-{d:02}")
}
