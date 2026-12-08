//! Gestures in the store (triage.md, sections 2, 3, 10 and 13; ticket
//! 6.1): each kind's targets and how they were, from a seeded Gmail store;
//! the view of each state; per-target outcomes; undo decided from the
//! server's state; a record and its undo both waiting; openings skipped by
//! undo; agents refused the Trash and set-apart conversations; the kill
//! switch.

use std::cell::Cell;
use std::collections::BTreeMap;
use std::time::Instant;

use owl_store::{
    Attribute, Audience, CurrentRights, GestureError, Outcome, Pace, Pending, RecordId,
    RecordState, Refusal, Requeued, Rights, Store, TargetResult, TargetState, UndoneHow, Who,
};
use owl_types::{
    Actor, AgentName, AgentsRead, ConversationId, Gesture, GestureKind, LocalId, Origin, ThreadId,
};

use crate::common::Bench;
use crate::journal::{TIDY, send};

const SEEN: Attribute = Attribute::Seen;
const INBOX: Attribute = Attribute::Inbox;
const TRASH: Attribute = Attribute::Trash;
const DAY: &str = "Plus tard/2026-12-03";

/// The time `DAY` names, at 9:00 UTC: a day a year after the run, so it
/// is always to come whatever the date (the store refuses a `later` in
/// the past). The day's name is the test's own.
fn until() -> i64 {
    let now = std::time::SystemTime::now()
        .duration_since(std::time::UNIX_EPOCH)
        .unwrap()
        .as_secs() as i64;
    let day = 24 * 3600;
    (now / day + 365) * day + 9 * 3600
}

fn label(name: &str) -> Attribute {
    Attribute::Label(name.to_owned())
}

fn agent() -> Who {
    Who {
        actor: Actor::Agent(AgentName::new("secretaire").unwrap()),
        origin: Origin::Mcp,
    }
}

/// The conversation of three: Ada's first mail, read; her second, unread;
/// the user's reply, sent, newest. Both of hers are in the inbox, with
/// the user's label "Projets".
const THREE: ConversationId = ConversationId::Thread(ThreadId(1));
/// Another conversation: one mail, unread, archived.
const ARCHIVED: ConversationId = ConversationId::Thread(ThreadId(2));

/// A Gmail store as the copy leaves it, rows only (the journal reads no
/// blob): All Mail, INBOX, Sent and Trash; the conversations above.
fn seed(bench: &Bench) -> Store {
    let store = bench.open();
    bench
        .sql()
        .execute_batch(
            r"UPDATE meta SET apart_version = 1;
              INSERT INTO mailboxes (id, name, special_use, uidvalidity) VALUES
                  (1, '[Gmail]/All Mail', '\All', 7), (2, 'INBOX', NULL, 8),
                  (3, '[Gmail]/Sent Mail', '\Sent', 9), (4, '[Gmail]/Trash', '\Trash', 10);
              INSERT INTO threads (id, gm_thrid) VALUES (1, 500), (2, 600);
              INSERT INTO messages (id, gm_msgid, gm_thrid, thread, blob, size, internal_date,
                                    date_source, flags, apart_version, message_id) VALUES
                  (1, 5001, 500, 1, 'none', 1, 100, 'internal', '\Seen', 1, '<1@example.com>'),
                  (2, 5002, 500, 1, 'none', 1, 200, 'internal', '', 1, '<2@example.com>'),
                  (3, 5003, 500, 1, 'none', 1, 300, 'internal', '\Seen', 1, '<3@example.com>'),
                  (4, 6001, 600, 2, 'none', 1, 50, 'internal', '', 1, '<4@example.com>');
              INSERT INTO labels (message, label) VALUES
                  (1, '\Inbox'), (1, 'Projets'), (2, '\Inbox'), (2, 'Projets'), (3, '\Sent');
              INSERT INTO locations (message, mailbox, uid) VALUES
                  (1, 1, 11), (2, 1, 12), (3, 1, 13), (4, 1, 14),
                  (1, 2, 21), (2, 2, 22), (3, 3, 33);",
        )
        .unwrap();
    store
}

fn gesture(kind: GestureKind, on: ConversationId) -> Gesture {
    Gesture::on(kind, vec![on])
}

fn record_as(store: &mut Store, who: &Who, gesture: &Gesture) -> Result<RecordId, GestureError> {
    store
        .record(who, gesture, &TIDY, &mut Pace::new(), Instant::now())
        .map(|r| r.id)
}

fn record(store: &mut Store, gesture: &Gesture) -> RecordId {
    record_as(store, &Who::user(), gesture).unwrap()
}

/// A record's targets: each message, by its Gmail id too, and what it was.
fn targets(store: &Store, id: RecordId) -> Targets {
    let record = store.record_of(id).unwrap().unwrap();
    for t in &record.targets {
        assert_eq!(
            t.gm_msgid.map(|g| g.0),
            Some(match t.message.0 {
                4 => 6001,
                n => 5000 + n as u64,
            }),
            "each target by its stable identity"
        );
    }
    record
        .targets
        .into_iter()
        .map(|t| (t.message.0, t.before))
        .collect()
}

/// A record's targets as [`targets`] gives them.
type Targets = Vec<(i64, BTreeMap<Attribute, bool>)>;

fn was<const N: usize>(pairs: [(Attribute, bool); N]) -> BTreeMap<Attribute, bool> {
    BTreeMap::from(pairs)
}

/// The phone changes the server, as the copy will write it.
fn phone(bench: &Bench, sql: &str) {
    bench.sql().execute_batch(sql).unwrap();
}

/// The labels hocus-owl owns, and why.
fn own_labels(bench: &Bench) -> Vec<(String, String)> {
    bench
        .sql()
        .prepare("SELECT name, kind FROM own_labels ORDER BY name")
        .unwrap()
        .query_map([], |r| Ok((r.get(0)?, r.get(1)?)))
        .unwrap()
        .map(Result::unwrap)
        .collect()
}

#[test]
fn each_kind_records_the_messages_it_touches_as_they_were() {
    let cases: Vec<(Gesture, Targets)> = vec![
        // The unread one.
        (
            gesture(GestureKind::MarkRead, THREE),
            vec![(2, was([(SEEN, false)]))],
        ),
        // The newest message received is unread already; the reply,
        // newer, is the user's: nothing.
        (gesture(GestureKind::MarkUnread, THREE), vec![]),
        // Read, and out of the inbox: the reply, read and out of it, is
        // not touched.
        (
            gesture(GestureKind::Archive, THREE),
            vec![
                (1, was([(INBOX, true)])),
                (2, was([(INBOX, true), (SEEN, false)])),
            ],
        ),
        (
            gesture(GestureKind::MoveToInbox, ARCHIVED),
            vec![(4, was([(INBOX, false)]))],
        ),
        // Already in the inbox; the reply is not put there.
        (gesture(GestureKind::MoveToInbox, THREE), vec![]),
        (
            gesture(GestureKind::Later, THREE)
                .with_label(DAY)
                .until(until()),
            vec![
                (1, was([(INBOX, true), (label(DAY), false)])),
                (2, was([(INBOX, true), (label(DAY), false)])),
            ],
        ),
        // From outside the inbox: the label only.
        (
            gesture(GestureKind::Later, ARCHIVED)
                .with_label(DAY)
                .until(until()),
            vec![(4, was([(label(DAY), false)]))],
        ),
        (
            gesture(GestureKind::AddLabel, THREE).with_label("Suivi"),
            vec![
                (1, was([(label("Suivi"), false)])),
                (2, was([(label("Suivi"), false)])),
                (3, was([(label("Suivi"), false)])),
            ],
        ),
        (
            gesture(GestureKind::RemoveLabel, THREE).with_label("Projets"),
            vec![
                (1, was([(label("Projets"), true)])),
                (2, was([(label("Projets"), true)])),
            ],
        ),
        (
            gesture(GestureKind::MarkImportant, THREE).with_label("Marqué important"),
            vec![
                (1, was([(label("Marqué important"), false)])),
                (2, was([(label("Marqué important"), false)])),
                (3, was([(label("Marqué important"), false)])),
            ],
        ),
        (
            gesture(GestureKind::UnmarkImportant, THREE).with_label("Marqué important"),
            vec![],
        ),
        // Every message, with what Gmail strips from it.
        (
            gesture(GestureKind::Trash, THREE),
            vec![
                (
                    1,
                    was([(TRASH, false), (INBOX, true), (label("Projets"), true)]),
                ),
                (
                    2,
                    was([(TRASH, false), (INBOX, true), (label("Projets"), true)]),
                ),
                (3, was([(TRASH, false)])),
            ],
        ),
        // Nothing in the Trash.
        (gesture(GestureKind::Untrash, THREE), vec![]),
    ];
    for (gesture, expected) in cases {
        let bench = Bench::new();
        let mut store = seed(&bench);
        let recorded = store
            .record(
                &Who::user(),
                &gesture,
                &TIDY,
                &mut Pace::new(),
                Instant::now(),
            )
            .unwrap();
        assert_eq!(
            targets(&store, recorded.id),
            expected,
            "{}",
            gesture.kind.name()
        );
        assert_eq!(recorded.messages, expected.len());
        assert_eq!(recorded.conversations, 1);
        let state = store.record_of(recorded.id).unwrap().unwrap().state;
        let wanted = if expected.is_empty() {
            // Nothing to change: nothing to send.
            RecordState::Done
        } else {
            RecordState::Waiting
        };
        assert_eq!(state, wanted, "{}", gesture.kind.name());
    }
}

#[test]
fn mark_unread_marks_the_newest_message_received() {
    let bench = Bench::new();
    let mut store = seed(&bench);
    // Read on the phone: the reply stays the newest, but is the user's.
    phone(&bench, "UPDATE messages SET flags = '\\Seen' WHERE id = 2;");
    let unread = record(&mut store, &gesture(GestureKind::MarkUnread, THREE));
    assert_eq!(targets(&store, unread), [(2, was([(SEEN, true)]))]);
    assert!(store.view(LocalId(3)).unwrap().unwrap().seen, "the reply");
}

#[test]
fn a_later_record_keeps_its_time_and_its_label() {
    let bench = Bench::new();
    let mut store = seed(&bench);
    let later = record(
        &mut store,
        &gesture(GestureKind::Later, THREE)
            .with_label(DAY)
            .until(until()),
    );
    let r = store.record_of(later).unwrap().unwrap();
    assert_eq!((r.until, r.label.as_deref()), (Some(until()), Some(DAY)));
    // A day the server did not know: hocus-owl's own from now on.
    assert_eq!(own_labels(&bench), [(DAY.to_owned(), "later".to_owned())]);
    // Done: the day's label is the server's, the inbox's gone.
    send(&mut store, later);
    let labels: Vec<String> = bench
        .sql()
        .prepare("SELECT label FROM labels WHERE message = 1 ORDER BY label")
        .unwrap()
        .query_map([], |r| r.get(0))
        .unwrap()
        .map(Result::unwrap)
        .collect();
    assert_eq!(labels, [DAY, "Projets"]);
    // Again, to another day: the first day's label goes.
    let next = "Plus tard/2026-12-10";
    let again = record(
        &mut store,
        &gesture(GestureKind::Later, THREE)
            .with_label(next)
            .until(until() + 7 * 86_400),
    );
    assert_eq!(
        targets(&store, again),
        [
            (1, was([(label(DAY), true), (label(next), false)])),
            (2, was([(label(DAY), true), (label(next), false)])),
        ]
    );
    // A day the phone made first is not hocus-owl's: never removed.
    let phones = "Plus tard/2026-12-17";
    phone(
        &bench,
        &format!("INSERT INTO labels (message, label) VALUES (4, '{phones}');"),
    );
    record(
        &mut store,
        &gesture(GestureKind::Later, THREE)
            .with_label(phones)
            .until(until() + 14 * 86_400),
    );
    // The mark's label is its own whatever the server knows.
    record(
        &mut store,
        &gesture(GestureKind::MarkImportant, THREE).with_label("Marqué important"),
    );
    assert_eq!(
        own_labels(&bench),
        [
            ("Marqué important".to_owned(), "mark".to_owned()),
            (DAY.to_owned(), "later".to_owned()),
            (next.to_owned(), "later".to_owned()),
        ]
    );
    let refused = |store: &mut Store, g: Gesture| match record_as(store, &Who::user(), &g) {
        Err(GestureError::Refused(r)) => r,
        other => panic!("{other:?}"),
    };
    let r = refused(
        &mut store,
        gesture(GestureKind::Later, THREE).with_label(DAY),
    );
    assert_eq!(r.code(), "needs_until");
    let r = refused(
        &mut store,
        gesture(GestureKind::Later, THREE).with_label(DAY).until(1),
    );
    assert_eq!(r.to_string(), "until is in the past.");
    let r = refused(
        &mut store,
        gesture(GestureKind::Later, THREE)
            .with_label("Projets")
            .until(until()),
    );
    assert_eq!(r.code(), "not_a_label");
}

#[test]
fn the_view_shows_each_state() {
    let bench = Bench::new();
    let mut store = seed(&bench);
    let view = |store: &Store| store.view(LocalId(2)).unwrap().unwrap();
    assert_eq!((view(&store).seen, view(&store).pending), (false, None));

    let read = record(&mut store, &gesture(GestureKind::MarkRead, THREE));
    assert_eq!(
        (view(&store).seen, view(&store).pending),
        (true, Some(Pending::Waiting))
    );
    store.begin(read).unwrap().unwrap();
    assert_eq!(
        (view(&store).seen, view(&store).pending),
        (true, Some(Pending::Sending))
    );
    assert_eq!(store.requeue(read).unwrap(), Requeued::Waiting);
    assert_eq!(view(&store).pending, Some(Pending::Waiting));
    store.begin(read).unwrap().unwrap();
    assert!(store.uncertain(read).unwrap());
    assert_eq!(
        (view(&store).seen, view(&store).pending),
        (true, Some(Pending::Checking))
    );
    // Offline while checking: it stays so, till the server is read.
    assert_eq!(store.requeue(read).unwrap(), Requeued::NotSending);
    assert_eq!(view(&store).pending, Some(Pending::Checking));
    // Refused: what the gesture asked, and the row says it was not done
    // there (section 4).
    store
        .settle(
            read,
            &[Outcome {
                message: LocalId(2),
                result: TargetResult::Refused("[CANNOT] Not now".to_owned()),
                sent_to: None,
                modseq: None,
            }],
        )
        .unwrap()
        .unwrap();
    assert_eq!(
        (view(&store).seen, view(&store).pending),
        (true, Some(Pending::Refused))
    );
    let r = store.record_of(read).unwrap().unwrap();
    assert_eq!(r.state, RecordState::Refused);
    assert_eq!(r.words.as_deref(), Some("[CANNOT] Not now"));
    assert_eq!(r.targets[0].state, TargetState::Refused);
    // Left ("Laisser"): the server's state again, no chip.
    store.drop_refused(read, &TIDY).unwrap();
    assert_eq!((view(&store).seen, view(&store).pending), (false, None));

    // Done: the server's state, nothing pending.
    let again = record(&mut store, &gesture(GestureKind::MarkRead, THREE));
    send(&mut store, again);
    assert_eq!((view(&store).seen, view(&store).pending), (true, None));
    // Trashed, waiting: out of every list but the Trash's.
    record(&mut store, &gesture(GestureKind::Trash, THREE));
    let v = view(&store);
    assert_eq!((v.trashed, v.inbox), (true, false));
}

/// Section 4: a refused record's row shows the intent with its chip until
/// "Laisser"; "Réessayer" puts it back to waiting, its refused targets
/// only.
#[test]
fn a_refused_record_shows_its_intent_until_it_is_left() {
    let bench = Bench::new();
    let mut store = seed(&bench);
    let view = |store: &Store, id: i64| store.view(LocalId(id)).unwrap().unwrap();
    let archive = record(&mut store, &gesture(GestureKind::Archive, THREE));
    let refuse = |store: &mut Store| {
        store.begin(archive).unwrap().unwrap();
        store
            .settle(
                archive,
                &[
                    Outcome {
                        message: LocalId(1),
                        result: TargetResult::Done,
                        sent_to: None,
                        modseq: None,
                    },
                    Outcome {
                        message: LocalId(2),
                        result: TargetResult::Refused("[CANNOT] Not now".to_owned()),
                        sent_to: None,
                        modseq: None,
                    },
                ],
            )
            .unwrap()
            .unwrap();
    };
    refuse(&mut store);
    let v = view(&store, 2);
    assert_eq!(
        (v.inbox, v.seen, v.pending),
        (false, true, Some(Pending::Refused)),
        "as asked, with the chip"
    );
    assert_eq!(
        (view(&store, 1).inbox, view(&store, 1).pending),
        (false, None)
    );

    // Réessayer: waiting again, the refused target only, its words gone.
    let seq = store.last_seq().unwrap();
    store.retry(archive, &TIDY).unwrap();
    let r = store.record_of(archive).unwrap().unwrap();
    assert_eq!((r.state, r.words), (RecordState::Waiting, None));
    assert_eq!(
        r.targets.iter().map(|t| t.state).collect::<Vec<_>>(),
        [TargetState::Done, TargetState::Waiting]
    );
    assert_eq!(view(&store, 2).pending, Some(Pending::Waiting));
    assert_eq!(store.records_changed_since(seq).unwrap(), [archive]);

    // Refused again, then left: the server's state shows again.
    refuse(&mut store);
    let seq = store.last_seq().unwrap();
    store.drop_refused(archive, &TIDY).unwrap();
    let v = view(&store, 2);
    assert_eq!((v.inbox, v.seen, v.pending), (true, false, None));
    let r = store.record_of(archive).unwrap().unwrap();
    assert_eq!((r.state, r.dropped), (RecordState::Refused, true));
    assert_eq!(store.records_changed_since(seq).unwrap(), [archive]);
    // Left twice is left; left is not sent again.
    store.drop_refused(archive, &TIDY).unwrap();
    let refusal = |result: Result<(), GestureError>| match result {
        Err(GestureError::Refused(r)) => r,
        other => panic!("not refused: {other:?}"),
    };
    let r = refusal(store.retry(archive, &TIDY));
    assert_eq!(r.code(), "not_refused");
    assert_eq!(
        r.to_string(),
        format!("Gesture {} was left as the server refused it.", archive.0)
    );
    let done = record(&mut store, &gesture(GestureKind::MarkRead, THREE));
    send(&mut store, done);
    assert_eq!(
        refusal(store.drop_refused(done, &TIDY)).code(),
        "not_refused"
    );
    let r = refusal(store.retry(RecordId(999), &TIDY));
    assert_eq!(
        (r.code(), r.to_string().as_str()),
        ("no_such_record", "There is no gesture 999 in Travail.")
    );
}

/// An agent's refused record, sent again by the user, is held to the
/// account's settings now: the kill switch wins.
#[test]
fn an_agent_s_record_is_retried_under_the_settings_now() {
    let bench = Bench::new();
    let mut store = seed(&bench);
    let archive = record_as(&mut store, &agent(), &gesture(GestureKind::Archive, THREE)).unwrap();
    store.begin(archive).unwrap().unwrap();
    let refused = |m| Outcome {
        message: LocalId(m),
        result: TargetResult::Refused("[CANNOT] Not now".to_owned()),
        sent_to: None,
        modseq: None,
    };
    store.settle(archive, &[refused(1), refused(2)]).unwrap();
    let off = Rights {
        agents_on: false,
        ..TIDY
    };
    let Err(GestureError::Refused(r)) = store.retry(archive, &off) else {
        panic!("an agent's record sent again with agents off");
    };
    assert_eq!(r.code(), "agents_off");
    assert_eq!(
        store.record_of(archive).unwrap().unwrap().state,
        RecordState::Refused
    );
    store.retry(archive, &TIDY).unwrap();
    assert_eq!(
        store.record_of(archive).unwrap().unwrap().state,
        RecordState::Waiting
    );
}

#[test]
fn each_target_has_its_outcome() {
    let bench = Bench::new();
    let mut store = seed(&bench);
    let archive = record(&mut store, &gesture(GestureKind::Archive, THREE));
    let out = store.begin(archive).unwrap().unwrap();
    assert_eq!(out.state, RecordState::Sending);
    let uid = |mailbox: &str, uid| owl_types::Uid {
        mailbox: mailbox.to_owned(),
        validity: owl_types::UidValidity(std::num::NonZeroU32::new(7).unwrap()),
        uid: std::num::NonZeroU32::new(uid).unwrap(),
    };
    // The first in a first chunk: the record is still out.
    store
        .settle(
            archive,
            &[Outcome {
                message: LocalId(1),
                result: TargetResult::Done,
                sent_to: Some(uid("[Gmail]/All Mail", 11)),
                modseq: Some(9001),
            }],
        )
        .unwrap()
        .unwrap();
    let r = store.record_of(archive).unwrap().unwrap();
    assert_eq!(r.state, RecordState::Sending);
    assert_eq!(r.targets[0].state, TargetState::Done);
    assert_eq!(r.targets[0].sent_to, Some(uid("[Gmail]/All Mail", 11)));
    assert_eq!(r.targets[0].modseq, Some(9001));
    // Done is the server's state now: out of `\Inbox`, and of INBOX.
    let v = store.view(LocalId(1)).unwrap().unwrap();
    assert_eq!((v.inbox, v.pending), (false, None));
    // The second gone from the server meanwhile: moot, and the record done.
    store
        .settle(
            archive,
            &[Outcome {
                message: LocalId(2),
                result: TargetResult::Moot,
                sent_to: None,
                modseq: None,
            }],
        )
        .unwrap()
        .unwrap();
    let r = store.record_of(archive).unwrap().unwrap();
    assert_eq!(r.state, RecordState::Done);
    assert_eq!(r.targets[1].state, TargetState::Moot);
    // A record not out is never settled: one cancelled never left.
    let read = record(&mut store, &gesture(GestureKind::MarkRead, THREE));
    store.undo(&Who::user(), &TIDY).unwrap();
    assert_eq!(
        store.record_of(read).unwrap().unwrap().state,
        RecordState::Cancelled
    );
    let done = Outcome {
        message: LocalId(2),
        result: TargetResult::Done,
        sent_to: None,
        modseq: None,
    };
    assert_eq!(store.settle(read, &[done]).unwrap(), None);
    assert!(store.begin(read).unwrap().is_none());
    assert!(
        !store.view(LocalId(2)).unwrap().unwrap().seen,
        "nothing written"
    );
}

#[test]
fn undo_after_a_change_elsewhere_touches_only_what_is_still_ours() {
    let bench = Bench::new();
    let mut store = seed(&bench);
    let archive = record(&mut store, &gesture(GestureKind::Archive, THREE));
    send(&mut store, archive);
    // The phone puts the first back in the inbox, and marks the second
    // unread again.
    phone(
        &bench,
        "INSERT INTO labels (message, label) VALUES (1, '\\Inbox');
         UPDATE messages SET flags = '' WHERE id = 2;",
    );
    let undone = store.undo(&Who::user(), &TIDY).unwrap();
    let UndoneHow::Reversed(back) = undone.how else {
        panic!("{:?}", undone.how);
    };
    assert_eq!(
        targets(&store, back),
        [(2, was([(INBOX, false)]))],
        "only the second's inbox is still as the archive left it"
    );
    assert_eq!(
        store.record_of(archive).unwrap().unwrap().state,
        RecordState::Undone
    );
}

#[test]
fn an_undo_targets_each_message_with_what_the_record_changed() {
    let bench = Bench::new();
    let mut store = seed(&bench);
    let archive = record(&mut store, &gesture(GestureKind::Archive, THREE));
    send(&mut store, archive);
    let undone = store.undo(&Who::user(), &TIDY).unwrap();
    let UndoneHow::Reversed(back) = undone.how else {
        panic!("{:?}", undone.how);
    };
    assert_eq!(
        targets(&store, back),
        [
            (1, was([(INBOX, false)])),
            (2, was([(INBOX, false), (SEEN, true)])),
        ]
    );
}

#[test]
fn a_record_and_its_undo_both_waiting_cancel_each_other() {
    let bench = Bench::new();
    let mut store = seed(&bench);
    let before = store.view(LocalId(2)).unwrap().unwrap();
    let archive = record(&mut store, &gesture(GestureKind::Archive, THREE));
    store.begin(archive).unwrap().unwrap();
    // Undone while it is out: an undo is recorded, the archive stays out.
    let undone = store.undo(&Who::user(), &TIDY).unwrap();
    let UndoneHow::Reversed(back) = undone.how else {
        panic!("{:?}", undone.how);
    };
    assert_eq!(
        store.record_of(archive).unwrap().unwrap().state,
        RecordState::Sending
    );
    // No network: back to waiting, beside its undo. Nothing of it reached
    // the server: both cancelled.
    assert_eq!(
        store.requeue(archive).unwrap(),
        Requeued::CancelledWithItsUndo(back)
    );
    for id in [archive, back] {
        assert_eq!(
            store.record_of(id).unwrap().unwrap().state,
            RecordState::Cancelled
        );
    }
    assert!(store.waiting().unwrap().is_empty());
    assert_eq!(store.view(LocalId(2)).unwrap().unwrap(), before);

    // Once a target is done, the server has it: the undo stays.
    let archive = record(&mut store, &gesture(GestureKind::Archive, THREE));
    store.begin(archive).unwrap().unwrap();
    store
        .settle(
            archive,
            &[Outcome {
                message: LocalId(1),
                result: TargetResult::Done,
                sent_to: None,
                modseq: None,
            }],
        )
        .unwrap();
    let UndoneHow::Reversed(back) = store.undo(&Who::user(), &TIDY).unwrap().how else {
        panic!("reversed");
    };
    assert_eq!(store.requeue(archive).unwrap(), Requeued::Waiting);
    assert_eq!(store.waiting().unwrap(), [archive, back]);
    // Settled after its undo was recorded: it ends undone.
    store.begin(archive).unwrap().unwrap();
    store
        .settle(
            archive,
            &[Outcome {
                message: LocalId(2),
                result: TargetResult::Done,
                sent_to: None,
                modseq: None,
            }],
        )
        .unwrap();
    assert_eq!(
        store.record_of(archive).unwrap().unwrap().state,
        RecordState::Undone
    );
}

#[test]
fn an_opening_marks_read_and_undo_skips_it() {
    let bench = Bench::new();
    let mut store = seed(&bench);
    let archive = record(&mut store, &gesture(GestureKind::Archive, ARCHIVED));
    // Kept at the top (Non lu) and back from Plus tard; another one put
    // back in the inbox elsewhere.
    phone(
        &bench,
        "INSERT INTO conversation_marks (gm_thrid, on_top_since, back_at, back_planned)
             VALUES (500, 10, 20, 15);
         INSERT INTO conversation_marks (gm_thrid, back_at, back_elsewhere) VALUES (600, 30, 1);",
    );
    let opening = store.record_opening(THREE, false).unwrap();
    store.record_opening(ARCHIVED, false).unwrap();
    let marks: Vec<(i64, Option<i64>, Option<i64>, bool)> = bench
        .sql()
        .prepare("SELECT gm_thrid, on_top_since, back_at, back_elsewhere FROM conversation_marks")
        .unwrap()
        .query_map([], |r| Ok((r.get(0)?, r.get(1)?, r.get(2)?, r.get(3)?)))
        .unwrap()
        .map(Result::unwrap)
        .collect();
    assert_eq!(
        marks,
        [(600, None, None, true)],
        "opening ends the top and the return; back from elsewhere stays"
    );
    let r = store.record_of(opening.id).unwrap().unwrap();
    assert_eq!(
        (r.kind, r.undoable, r.who.clone()),
        (GestureKind::MarkRead, false, Who::user())
    );
    assert!(store.view(LocalId(2)).unwrap().unwrap().seen);
    let undone = store.undo(&Who::user(), &TIDY).unwrap();
    assert_eq!(undone.record, archive, "the opening is skipped");
    assert!(store.view(LocalId(2)).unwrap().unwrap().seen, "still read");
}

#[test]
fn untrash_puts_back_what_the_users_trash_found() {
    let bench = Bench::new();
    let mut store = seed(&bench);
    let trash = record(&mut store, &gesture(GestureKind::Trash, THREE));
    send(&mut store, trash);
    // As Gmail did it, and the copy saw it: in the Trash, labels gone.
    phone(
        &bench,
        "DELETE FROM labels;
         DELETE FROM locations;
         INSERT INTO locations (message, mailbox, uid) VALUES (1, 4, 41), (2, 4, 42), (3, 4, 43);",
    );
    let untrash = record(&mut store, &gesture(GestureKind::Untrash, THREE));
    assert_eq!(
        targets(&store, untrash),
        [
            (
                1,
                was([(TRASH, true), (INBOX, false), (label("Projets"), false)])
            ),
            (
                2,
                was([(TRASH, true), (INBOX, false), (label("Projets"), false)])
            ),
            (3, was([(TRASH, true)])),
        ]
    );
    let v = store.view(LocalId(1)).unwrap().unwrap();
    assert_eq!((v.trashed, v.inbox), (false, true));
}

fn refusal(result: Result<RecordId, GestureError>) -> Refusal {
    match result {
        Err(GestureError::Refused(r)) => r,
        other => panic!("not refused: {other:?}"),
    }
}

#[test]
fn an_agents_trash_cannot_be_recorded() {
    let bench = Bench::new();
    let mut store = seed(&bench);
    for kind in [GestureKind::Trash, GestureKind::Untrash] {
        let r = refusal(record_as(&mut store, &agent(), &gesture(kind, THREE)));
        assert_eq!(r.code(), "never_for_agents");
        assert!(r.to_string().contains("No tool deletes or trashes."), "{r}");
    }
    let r = refusal(record_as(
        &mut store,
        &agent(),
        &gesture(GestureKind::AddLabel, THREE).with_label("\\Trash"),
    ));
    assert_eq!(
        r.to_string(),
        "\\Trash is not a label agents may set: no tool deletes or trashes."
    );
    for name in ["\\Inbox", "[Gmail]/Spam", DAY] {
        let r = refusal(record_as(
            &mut store,
            &agent(),
            &gesture(GestureKind::AddLabel, THREE).with_label(name),
        ));
        assert_eq!(r.code(), "not_a_label", "{name}");
    }
    let journal: i64 = bench
        .sql()
        .query_row("SELECT count(*) FROM journal", [], |r| r.get(0))
        .unwrap();
    assert_eq!(journal, 0, "nothing refused is recorded");
    // Nor can an agent's Annuler take the user's trash back.
    record(&mut store, &gesture(GestureKind::Trash, THREE));
    let Err(GestureError::Refused(r)) = store.undo(&agent(), &TIDY) else {
        panic!("an agent undid the user's trash");
    };
    assert_eq!(r.code(), "never_for_agents");
}

/// Section 10: a label agents may not set or remove, however it is
/// written: the Trash by any of its names, Gmail's own folders in the
/// account's language, hocus-owl's own labels in either.
#[test]
fn the_labels_agents_may_not_touch_in_any_spelling() {
    let bench = Bench::new();
    let mut store = seed(&bench);
    bench
        .sql()
        .execute_batch(
            r"UPDATE mailboxes SET name = '[Gmail]/Corbeille' WHERE id = 4;
              UPDATE mailboxes SET name = '[Gmail]/Tous les messages' WHERE id = 1;",
        )
        .unwrap();
    let mut label = |name: &str| {
        record_as(
            &mut store,
            &agent(),
            &gesture(GestureKind::AddLabel, THREE).with_label(name),
        )
    };
    for trash in [
        "Corbeille",
        "corbeille",
        "[Gmail]/Corbeille",
        "Trash",
        "bin",
    ] {
        let r = refusal(label(trash));
        assert_eq!(
            r.to_string(),
            "\\Trash is not a label agents may set: no tool deletes or trashes.",
            "{trash}"
        );
    }
    for name in [
        "INBOX",
        "Inbox",
        "Important",
        "starred",
        "Tous les messages",
        "Plus tard",
        "Later/2026-12-03",
        "Plus tard/Projets",
        "Marked important",
        "Marqué important",
    ] {
        let r = refusal(label(name));
        assert_eq!(r.code(), "not_a_label", "{name}");
        assert!(r.to_string().starts_with(&format!("\"{name}\"")), "{r}");
    }
    for name in ["Clients", "Plus tardif", "Corbeilles à papier"] {
        label(name).unwrap_or_else(|e| panic!("{name}: {e}"));
    }
}

#[test]
fn a_set_apart_conversation_is_refused_to_an_agent_and_allowed_to_the_user() {
    let bench = Bench::new();
    let mut store = seed(&bench);
    store.set_apart_by_hand(THREE, true).unwrap();
    let apart = Audience::Agent {
        read: AgentsRead::AllButSetApart,
        mask: 0,
        senders: Vec::new(),
    };
    let rights = Rights {
        agents_read: &apart,
        ..TIDY
    };
    let mut try_as = |who: &Who, on| {
        store
            .record(
                who,
                &gesture(GestureKind::Archive, on),
                &rights,
                &mut Pace::new(),
                Instant::now(),
            )
            .map(|r| r.id)
    };
    let r = refusal(try_as(&agent(), THREE));
    assert_eq!(r.code(), "set_apart");
    assert_eq!(
        r.to_string(),
        "This conversation is set apart for agents in Travail: it can be neither read nor \
         tidied."
    );
    try_as(&agent(), ARCHIVED).unwrap();
    try_as(&Who::user(), THREE).unwrap();
    // The agent cannot undo the user's archive of it either.
    let Err(GestureError::Refused(r)) = store.undo(&agent(), &rights) else {
        panic!("an agent undid a gesture on a set-apart conversation");
    };
    assert_eq!(r.code(), "set_apart");

    let closed = Audience::Agent {
        read: AgentsRead::Nothing,
        mask: 0,
        senders: Vec::new(),
    };
    let r = refusal(
        store
            .record(
                &agent(),
                &gesture(GestureKind::MarkRead, ARCHIVED),
                &Rights {
                    agents_read: &closed,
                    ..TIDY
                },
                &mut Pace::new(),
                Instant::now(),
            )
            .map(|r| r.id),
    );
    assert_eq!(r.code(), "closed_to_agents");
}

#[test]
fn the_kill_switch_cancels_agents_waiting_records() {
    let bench = Bench::new();
    let mut store = seed(&bench);
    let waiting = record_as(&mut store, &agent(), &gesture(GestureKind::Archive, THREE)).unwrap();
    let out = record_as(
        &mut store,
        &agent(),
        &gesture(GestureKind::MarkRead, ARCHIVED),
    )
    .unwrap();
    store.begin(out).unwrap().unwrap();
    let users = record(&mut store, &gesture(GestureKind::MoveToInbox, ARCHIVED));

    assert_eq!(store.cancel_agents().unwrap(), [waiting]);
    let state = |id| store.record_of(id).unwrap().unwrap().state;
    assert_eq!(state(waiting), RecordState::Cancelled);
    assert_eq!(state(out), RecordState::Sending, "what is out finishes");
    assert_eq!(state(users), RecordState::Waiting);
    assert!(store.view(LocalId(1)).unwrap().unwrap().inbox);
}

/// The account's settings as the background process holds them: read when
/// the record is written.
struct Settings {
    agents_on: Cell<bool>,
}

impl CurrentRights for Settings {
    fn with<T>(&self, f: impl FnOnce(&Rights<'_>) -> T) -> T {
        f(&Rights {
            agents_on: self.agents_on.get(),
            ..TIDY
        })
    }
}

#[test]
fn the_kill_switch_wins_over_an_agents_gesture_asked_before_it() {
    let bench = Bench::new();
    let mut store = seed(&bench);
    let settings = Settings {
        agents_on: Cell::new(true),
    };
    let first = store
        .record(
            &agent(),
            &gesture(GestureKind::MarkRead, THREE),
            &settings,
            &mut Pace::new(),
            Instant::now(),
        )
        .unwrap()
        .id;
    // Asked while agents were on, written after "Tout couper".
    let asked = gesture(GestureKind::Archive, THREE);
    settings.agents_on.set(false);
    assert_eq!(store.cancel_agents().unwrap(), [first]);
    let r = refusal(
        store
            .record(
                &agent(),
                &asked,
                &settings,
                &mut Pace::new(),
                Instant::now(),
            )
            .map(|r| r.id),
    );
    assert_eq!(r.code(), "agents_off");
    let Err(GestureError::Refused(r)) = store.undo(&agent(), &settings) else {
        panic!("an agent undid after the kill switch");
    };
    assert_eq!(r.code(), "agents_off");
    assert!(store.waiting().unwrap().is_empty());
}

/// Section 4 for the window: a row says where its gestures are (its
/// clock while one waits, its chip and the record while refused), whether
/// it is in the inbox as the user sees it; the places count what waits;
/// a refused conversation's entry takes its third line.
#[test]
fn a_row_says_where_its_gestures_are() {
    let bench = Bench::new();
    let mut store = seed(&bench);
    let reader = owl_store::Reader::open(&bench.dir, &bench.account).unwrap();
    let row = |reader: &owl_store::Reader| {
        reader
            .rows(&[(THREE, LocalId(3))], None)
            .unwrap()
            .pop()
            .unwrap()
    };
    let r = row(&reader);
    assert_eq!((r.inbox, r.pending, r.refused), (true, None, None));
    assert_eq!(reader.places(None).unwrap().waiting, 0);

    let archive = record(&mut store, &gesture(GestureKind::Archive, THREE));
    let r = row(&reader);
    assert_eq!(
        (r.inbox, r.unread, r.pending, r.refused),
        (false, false, Some(Pending::Waiting), None)
    );
    assert_eq!(reader.places(None).unwrap().waiting, 1);

    store.begin(archive).unwrap().unwrap();
    store
        .settle(
            archive,
            &[
                Outcome {
                    message: LocalId(1),
                    result: TargetResult::Done,
                    sent_to: None,
                    modseq: None,
                },
                Outcome {
                    message: LocalId(2),
                    result: TargetResult::Refused("[CANNOT] Not now".to_owned()),
                    sent_to: None,
                    modseq: None,
                },
            ],
        )
        .unwrap()
        .unwrap();
    let r = row(&reader);
    assert_eq!(r.pending, Some(Pending::Refused));
    let refused = r.refused.unwrap();
    assert_eq!(
        (refused.record, refused.words.as_deref()),
        (archive, Some("[CANNOT] Not now"))
    );
    assert_eq!(reader.places(None).unwrap().waiting, 0);
    let all = reader.list(owl_store::List::AllMail, None).unwrap();
    let chips = all.entries.iter().find_map(|e| match e.kind {
        owl_store::EntryKind::Conversation { id, chips, .. } if id == THREE => Some(chips),
        _ => None,
    });
    assert_eq!(chips, Some(true), "the chip's line");

    // Left: the server's state again, no chip.
    store.drop_refused(archive, &TIDY).unwrap();
    let r = row(&reader);
    assert_eq!((r.inbox, r.pending, r.refused), (true, None, None));
}

/// Where Ranger puts a plain server's mail, as the settings say it
/// (triage.md, section 2): its `\Archive`, else an "Archive" or
/// "Archives" of no special use, by its name for people; else none, and
/// the first Ranger creates "Archives".
#[test]
fn a_plain_server_s_archive_folder_as_the_copy_listed_it() {
    use owl_store::{Listed, Reader};

    let bench = Bench::new();
    let mut store = bench.open();
    let reader = Reader::open(&bench.dir, &bench.account).unwrap();
    let list = |store: &mut Store, mailboxes: &[(&str, Option<&str>)]| {
        let listed: Vec<Listed<'_>> = mailboxes
            .iter()
            .map(|(name, special_use)| Listed {
                name,
                special_use: *special_use,
                synced: true,
            })
            .collect();
        store.mailboxes_listed(&listed).unwrap();
    };
    assert_eq!(reader.archive_folder().unwrap(), None);
    list(&mut store, &[("INBOX", None), ("Sent", Some("\\Sent"))]);
    assert_eq!(reader.archive_folder().unwrap(), None);
    list(&mut store, &[("INBOX", None), ("Archives", None)]);
    assert_eq!(
        reader.archive_folder().unwrap().as_deref(),
        Some("Archives")
    );
    list(&mut store, &[("Archives", None), ("Archive", None)]);
    assert_eq!(reader.archive_folder().unwrap().as_deref(), Some("Archive"));
    // An "Archive" with another use is not one.
    list(
        &mut store,
        &[("Archive", Some("\\Junk")), ("Archives", None)],
    );
    assert_eq!(
        reader.archive_folder().unwrap().as_deref(),
        Some("Archives")
    );
    list(
        &mut store,
        &[
            ("Archive", None),
            ("&AMk-l&AOk-ments class&AOk-s", Some("\\Archive")),
        ],
    );
    assert_eq!(
        reader.archive_folder().unwrap().as_deref(),
        Some("Éléments classés")
    );
}

/// An agent's tools never touch a spam (spam.md, section 6): each of the
/// nine tidying tools on a conversation in Spam, found with `in:spam`,
/// records no message (`move_to_inbox` cannot bring one back), and no
/// agent can report or un-report one.
#[test]
fn an_agent_s_tools_do_nothing_to_a_spam() {
    let bench = Bench::new();
    let mut store = seed(&bench);
    // The archived one filed in Spam: out of All Mail, in `\Junk` only.
    phone(
        &bench,
        r"INSERT INTO mailboxes (id, name, special_use, uidvalidity)
              VALUES (5, '[Gmail]/Spam', '\Junk', 11);
          UPDATE locations SET mailbox = 5, uid = 51 WHERE message = 4;
          INSERT INTO labels (message, label) VALUES (4, 'Projets');",
    );
    let tools = [
        gesture(GestureKind::MarkRead, ARCHIVED),
        gesture(GestureKind::MarkUnread, ARCHIVED),
        gesture(GestureKind::Archive, ARCHIVED),
        gesture(GestureKind::MoveToInbox, ARCHIVED),
        gesture(GestureKind::Later, ARCHIVED)
            .with_label(DAY)
            .until(until()),
        gesture(GestureKind::AddLabel, ARCHIVED).with_label("Suivi"),
        gesture(GestureKind::RemoveLabel, ARCHIVED).with_label("Projets"),
        gesture(GestureKind::MarkImportant, ARCHIVED).with_label("Marqué important"),
        gesture(GestureKind::UnmarkImportant, ARCHIVED).with_label("Marqué important"),
    ];
    for tool in &tools {
        let recorded = store
            .record(&agent(), tool, &TIDY, &mut Pace::new(), Instant::now())
            .unwrap_or_else(|e| panic!("{:?}: {e}", tool.kind));
        assert_eq!(recorded.messages, 0, "{:?}", tool.kind);
    }
    for kind in [GestureKind::Spam, GestureKind::NotSpam] {
        assert!(record_as(&mut store, &agent(), &gesture(kind, ARCHIVED)).is_err());
    }
    let reader = owl_store::Reader::open(&bench.dir, &bench.account).unwrap();
    let view = reader.view(owl_types::LocalId(4)).unwrap().unwrap();
    assert!(view.spam && !view.inbox && !view.seen, "{view:?}");
}
