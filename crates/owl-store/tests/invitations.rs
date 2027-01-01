//! Calendar invitations in the store (gmail-misses.md sections 6.3 and
//! 6.5): the events a part gave, and the marks a card gets from the
//! event's other versions in the copy, across two messages of one UID.

use owl_store::{Apart, Content, NewAttachment, NewMessage, Reader, Store, TextStatus};
use owl_types::LocalId;
use owl_types::invitation::{Answer, Invitation, Method, Person, When};

use crate::common::Bench;

const ME: &str = "alex.martin@ondine.example";

fn event(method: Method, sequence: u32, start: i64, answer: Answer) -> Invitation {
    Invitation {
        method,
        uid: "point-jeudi@ondine.example".to_owned(),
        sequence,
        recurrence_id: None,
        summary: "Point jeudi".to_owned(),
        when: Some(When {
            start,
            end: Some(start + 2700),
            all_day: false,
            floating: false,
            zone: None,
        }),
        rule: None,
        location: None,
        organizer: None,
        attendees: vec![Person {
            name: None,
            address: ME.to_owned(),
            answer,
        }],
        more_attendees: 0,
    }
}

/// A mail dated `date` whose calendar part (and Google's copy of it)
/// gave `events`.
fn put(store: &mut Store, date: i64, events: &[Invitation]) -> LocalId {
    let attachment = |part: &str, name: Option<&str>, mime_type: &str| NewAttachment {
        part: part.to_owned(),
        name: name.map(str::to_owned),
        mime_type: mime_type.to_owned(),
        size: 900,
    };
    let id = store
        .put(&NewMessage {
            content: Content::Full(b"an invitation"),
            internal_date: date,
            subject: "Point jeudi".to_owned(),
            attachments: vec![
                attachment("1.3", None, "text/calendar"),
                attachment("2", Some("invite.ics"), "application/ics"),
            ],
            ..NewMessage::default()
        })
        .unwrap()
        .id();
    for (attachment, _) in store.attachments_of(id).unwrap() {
        store
            .set_attachment_read(
                attachment,
                TextStatus::Text,
                Some("Point jeudi"),
                Apart::default(),
                events,
            )
            .unwrap();
    }
    id
}

#[test]
fn an_update_replaces_the_request_and_says_the_time_it_moves() {
    let bench = Bench::new();
    let mut store = bench.open();
    let first = put(
        &mut store,
        100,
        &[event(Method::Request, 0, 9_000, Answer::Yes)],
    );
    let second = put(
        &mut store,
        200,
        &[event(Method::Request, 1, 10_800, Answer::None)],
    );
    let reader = Reader::open(&bench.dir, &bench.account).unwrap();
    let me = [ME.to_owned()];
    let cards = reader.invitations_shown(&[first, second], &me).unwrap();
    // One card a mail, the inline part and invite.ics being one event.
    assert_eq!(cards.len(), 2);
    let (old, new) = (&cards[0], &cards[1]);
    assert_eq!((old.message, old.part.as_str()), (first, "1.3"));
    assert!(!old.update && old.was.is_none());
    let replaced = old.replaced.unwrap();
    assert_eq!(
        (replaced.message, replaced.at, replaced.cancelled),
        (second, 200, false)
    );
    assert_eq!(
        (old.answer, old.answered_before),
        (Some(Answer::Yes), false)
    );

    assert!(new.update && new.replaced.is_none());
    assert_eq!(new.was.as_ref().map(|w| w.start), Some(9_000));
    // The new version asks again: the answer was the version before's.
    assert_eq!((new.answer, new.answered_before), (Some(Answer::Yes), true));

    // Cancelled since: the update says so; a cancel's own card is no update.
    let cancel = put(
        &mut store,
        300,
        &[event(Method::Cancel, 2, 10_800, Answer::None)],
    );
    let cards = reader.invitations_shown(&[second, cancel], &me).unwrap();
    assert!(
        cards[0]
            .replaced
            .is_some_and(|r| r.cancelled && r.message == cancel)
    );
    assert!(!cards[1].update && cards[1].replaced.is_none());

    // Read again as no calendar: its events go.
    let (attachment, _) = store.attachments_of(cancel).unwrap().remove(0);
    store
        .set_attachment_text(attachment, TextStatus::NoText, None, Apart::default())
        .unwrap();
    let cards = reader.invitations_shown(&[cancel], &me).unwrap();
    assert_eq!(cards.len(), 1, "invite.ics still says it");
}
