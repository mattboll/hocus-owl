//! Spam in the window (spam.md, sections 2, 3 and 5): its entry last in
//! the sidebar with its unread count, absent where the server announces no
//! `\Junk`; its list; `!` reports in the inbox and is "Pas un spam" in
//! Spam, each with its toast; in Spam, no Plus tard and no Corbeille. And
//! the maintainer's screenshots of them.

use owl_link::Request;
use owl_store::EntryKind;
use owl_types::{ConversationId, GestureKind};
use owl_window::clock::Clock;
use owl_window::list::{self, Place, Spot};
use owl_window::theme::Scheme;
use owl_window::triage::{Key, Msg};
use owl_window::{Message, Window};
use owl_words::Lang;

use crate::common::{Bench, FakeDaemon, Linked, id, linked_in, run, up_to_date};

const TRAVAIL: &str = "alex.martin@ondine.example";

async fn update(window: &mut Window, message: Message) {
    let task = window.update(message);
    run(window, task).await;
}

fn conversations(window: &Window) -> Vec<ConversationId> {
    window
        .list()
        .listing()
        .entries
        .iter()
        .filter_map(|e| match e.kind {
            EntryKind::Conversation { id, .. } => Some(id),
            EntryKind::Fold(_) => None,
        })
        .collect()
}

fn gestures(fake: &FakeDaemon) -> Vec<(GestureKind, Vec<ConversationId>)> {
    fake.gestures()
        .into_iter()
        .filter_map(|r| match r {
            Request::Gesture { gesture, .. } => Some((gesture.kind, gesture.conversations)),
            _ => None,
        })
        .collect()
}

async fn window_in(bench: &Bench, lang: Lang, scheme: Scheme) -> (Window, FakeDaemon, Linked) {
    linked_in(
        bench,
        lang,
        scheme,
        owl_window::desktop::Desktop::none(),
        vec![(id("travail"), up_to_date())],
        Clock::mockup(),
    )
    .await
}

/// Travail's world; with `spam`, its third and fourth conversations of
/// the inbox in Spam, as Gmail files them: out of every label, located in
/// `[Gmail]/Spam` only. The inbox's conversations, before.
async fn world(bench: &Bench, spam: bool) -> Vec<ConversationId> {
    bench.configure_world();
    bench.seed_world("travail", TRAVAIL);
    let rows = {
        let (window, _fake, _link) = window_in(bench, Lang::French, Scheme::Light).await;
        conversations(&window)
    };
    if spam {
        let db = bench.sql("travail");
        db.execute(
            "INSERT INTO mailboxes (name, special_use, uidvalidity)
             VALUES ('[Gmail]/Spam', '\\Junk', 9)",
            [],
        )
        .unwrap();
        for c in &rows[2..4] {
            let of = "SELECT id FROM messages WHERE coalesce(thread, -id) = ?1";
            db.execute(
                &format!("DELETE FROM labels WHERE message IN ({of})"),
                [c.key()],
            )
            .unwrap();
            db.execute(
                &format!(
                    "UPDATE locations
                     SET mailbox = (SELECT id FROM mailboxes WHERE name = '[Gmail]/Spam')
                     WHERE message IN ({of})"
                ),
                [c.key()],
            )
            .unwrap();
        }
    }
    rows
}

/// The places' keys, in the sidebar's order.
fn places(window: &Window) -> Vec<String> {
    let (tree, _) = window.accessible();
    tree.all()
        .into_iter()
        .filter(|n| n.key.starts_with("place:"))
        .map(|n| n.key.clone())
        .collect()
}

fn has(window: &Window, suffix: &str) -> bool {
    let (tree, _) = window.accessible();
    tree.all().into_iter().any(|n| n.key.ends_with(suffix))
}

#[tokio::test]
async fn spam_is_the_last_place_where_the_server_announces_junk() {
    let bench = Bench::new();
    world(&bench, false).await;
    let (window, _fake, _link) = window_in(&bench, Lang::French, Scheme::Light).await;
    assert!(
        !places(&window).iter().any(|k| k == "place:Spam"),
        "{:?}",
        places(&window)
    );

    let bench = Bench::new();
    let rows = world(&bench, true).await;
    let (mut window, _fake, _link) = window_in(&bench, Lang::French, Scheme::Light).await;
    assert_eq!(
        places(&window).last().map(String::as_str),
        Some("place:Spam")
    );
    let counts = window.sidebar().counts(&id("travail")).unwrap();
    assert!(counts.junk);
    let inbox = conversations(&window);
    assert!(!inbox.contains(&rows[2]) && !inbox.contains(&rows[3]));
    // Its list: the two in Spam, "Pas un spam" on hover, no Plus tard.
    update(&mut window, Message::Show(Place::Spam)).await;
    let mut spam = conversations(&window);
    spam.sort();
    let mut want = rows[2..4].to_vec();
    want.sort();
    assert_eq!(spam, want);
    assert!(has(&window, ":not-spam"));
    assert!(!has(&window, ":later"));
}

#[tokio::test]
async fn the_key_reports_in_the_inbox_and_puts_back_in_spam() {
    let bench = Bench::new();
    let rows = world(&bench, true).await;
    let (mut window, fake, _link) = window_in(&bench, Lang::French, Scheme::Light).await;
    let first = conversations(&window)[0];
    update(
        &mut window,
        Message::List(list::Message::Press(Spot::Conversation(first))),
    )
    .await;
    update(&mut window, Message::Triage(Msg::Key(Key::Spam))).await;
    assert_eq!(gestures(&fake), [(GestureKind::Spam, vec![first])]);
    let words = window.toast().unwrap().words.clone();
    assert!(
        words.starts_with('«') && words.ends_with("» signalée comme spam"),
        "{words}"
    );

    // In Spam: both checked, `!` is "Pas un spam"; the batch bar has no
    // Plus tard, no Corbeille, no Spam.
    update(&mut window, Message::Show(Place::Spam)).await;
    for c in &rows[2..4] {
        update(
            &mut window,
            Message::List(list::Message::Check {
                conversation: *c,
                range: false,
            }),
        )
        .await;
    }
    assert!(has(&window, ":not-spam"));
    for absent in [":later", ":trash", ":spam"] {
        assert!(!has(&window, absent), "{absent}");
    }
    update(&mut window, Message::Triage(Msg::Key(Key::Spam))).await;
    let asked = gestures(&fake);
    assert_eq!(asked.len(), 2);
    assert_eq!(asked[1].0, GestureKind::NotSpam);
    assert_eq!(asked[1].1.len(), 2);
    assert_eq!(
        window.toast().unwrap().words,
        "2 conversations remises dans la boîte"
    );
}

#[tokio::test]
async fn the_toasts_in_english() {
    let bench = Bench::new();
    world(&bench, true).await;
    let (mut window, _fake, _link) = window_in(&bench, Lang::English, Scheme::Light).await;
    let rows = conversations(&window);
    for c in &rows[..2] {
        update(
            &mut window,
            Message::List(list::Message::Check {
                conversation: *c,
                range: false,
            }),
        )
        .await;
    }
    update(&mut window, Message::Triage(Msg::Key(Key::Spam))).await;
    assert_eq!(
        window.toast().unwrap().words,
        "2 conversations reported as spam"
    );
    update(&mut window, Message::Show(Place::Spam)).await;
    let first = conversations(&window)[0];
    update(
        &mut window,
        Message::List(list::Message::Press(Spot::Conversation(first))),
    )
    .await;
    update(&mut window, Message::Triage(Msg::Key(Key::Spam))).await;
    let words = window.toast().unwrap().words.clone();
    assert!(
        words.starts_with('“') && words.ends_with("” is not spam: back in the inbox"),
        "{words}"
    );
}

fn rights() -> owl_store::Rights<'static> {
    static USER: owl_store::Audience = owl_store::Audience::User;
    owl_store::Rights {
        account: "Travail",
        agents_on: false,
        agents_do: owl_types::AgentsDo::Read,
        agents_read: &USER,
    }
}

/// The background process recorded the user's `kind` on `on`: the store
/// says so, and the window reads it again.
async fn recorded(bench: &Bench, window: &mut Window, kind: GestureKind, on: ConversationId) {
    bench
        .writer("travail")
        .record(
            &owl_store::Who::user(),
            &owl_types::Gesture::on(kind, vec![on]),
            &rights(),
            &mut owl_store::Pace::new(),
            std::time::Instant::now(),
        )
        .unwrap();
    update(
        window,
        Message::Link(owl_window::link::LinkEvent::Event(Box::new(
            owl_link::Event::Changed {
                account: id("travail"),
                seq: 1,
                kinds: owl_link::Kinds::all(),
            },
        ))),
    )
    .await;
}

/// After "Signaler comme spam" on the conversation open, the mail leaves
/// the inbox's list and the reader opens the next one down, as after
/// Ranger or Corbeille (spam.md, section 4).
#[tokio::test]
async fn a_report_leaves_the_inbox_and_the_next_one_opens() {
    let bench = Bench::new();
    world(&bench, true).await;
    let (mut window, _fake, _link) = window_in(&bench, Lang::French, Scheme::Light).await;
    let rows = conversations(&window);
    update(
        &mut window,
        Message::List(list::Message::Press(Spot::Conversation(rows[0]))),
    )
    .await;
    update(&mut window, Message::Triage(Msg::Key(Key::Spam))).await;
    recorded(&bench, &mut window, GestureKind::Spam, rows[0]).await;
    assert!(!conversations(&window).contains(&rows[0]));
    assert_eq!(
        window.list().opened().map(|o| o.conversation),
        Some(rows[1])
    );
}

/// The reader opened from Spam shows the conversation's mail in Spam only,
/// its other mail opened from the inbox (spam.md, section 3); a spam shows
/// no importance, though its sender wrote to the user directly; opening it
/// from Spam asks for its mail in Spam to be marked read.
#[tokio::test]
async fn the_reader_from_spam_shows_its_mail_in_spam_and_no_importance() {
    let bench = Bench::new();
    let rows = world(&bench, true).await;
    // The newest mail of the inbox's first conversation filed in Spam too.
    {
        let db = bench.sql("travail");
        let newest: i64 = db
            .query_row(
                "SELECT id FROM messages WHERE coalesce(thread, -id) = ?1
                 ORDER BY internal_date DESC, id DESC LIMIT 1",
                [rows[0].key()],
                |r| r.get(0),
            )
            .unwrap();
        db.execute("DELETE FROM labels WHERE message = ?1", [newest])
            .unwrap();
        db.execute(
            "UPDATE locations
             SET mailbox = (SELECT id FROM mailboxes WHERE name = '[Gmail]/Spam')
             WHERE message = ?1",
            [newest],
        )
        .unwrap();
    }
    let (mut window, fake, _link) = window_in(&bench, Lang::French, Scheme::Light).await;
    let shown = |window: &Window| {
        let read = window.reader().shown().unwrap().read.as_ref().unwrap();
        (
            read.spam,
            read.messages
                .iter()
                .map(|m| m.view.spam)
                .collect::<Vec<_>>(),
        )
    };
    update(&mut window, Message::Show(Place::Spam)).await;
    assert!(conversations(&window).contains(&rows[0]));
    update(
        &mut window,
        Message::List(list::Message::Press(Spot::Conversation(rows[0]))),
    )
    .await;
    assert_eq!(shown(&window), (true, vec![true]));
    update(&mut window, Message::Show(Place::Inbox)).await;
    update(
        &mut window,
        Message::List(list::Message::Press(Spot::Conversation(rows[0]))),
    )
    .await;
    let (spam, messages) = shown(&window);
    assert!(
        !spam && messages.len() > 1 && messages.iter().all(|s| !s),
        "{messages:?}"
    );

    // Hélène wrote directly: in Spam, no dot, no reason line.
    update(&mut window, Message::Show(Place::Spam)).await;
    update(
        &mut window,
        Message::List(list::Message::Press(Spot::Conversation(rows[2]))),
    )
    .await;
    let read = window.reader().shown().unwrap().read.as_ref().unwrap();
    assert!(read.important.is_none(), "{:?}", read.important);
    assert!(read.row.as_ref().is_some_and(|r| !r.important));

    // An unread one opened from Spam: its mail in Spam marked read.
    let unread = *rows[2..4]
        .iter()
        .find(|c| window.list().row_of(**c).is_some_and(|r| r.unread))
        .expect("an unread spam");
    update(
        &mut window,
        Message::List(list::Message::Press(Spot::Conversation(unread))),
    )
    .await;
    assert!(
        fake.gestures().iter().any(|r| matches!(
            r,
            Request::Opened { conversation, spam: true, .. } if *conversation == unread
        )),
        "{:?}",
        fake.gestures()
    );
}

/// The screenshots: the sidebar with Spam and its list, a row open; the
/// inbox after a report, its toast; Spam after "Pas un spam", its toast.
#[tokio::test]
#[ignore = "the maintainer's screenshots: OWL_SHOTS=<folder> … --run-ignored only"]
async fn spam_shots() {
    use crate::shots::{scheme_name, shoot, shots};

    let dir = shots();
    let size = (1280.0, 800.0);
    for scheme in [Scheme::Light, Scheme::Dark] {
        let bench = Bench::new();
        let rows = world(&bench, true).await;
        let (mut window, _fake, _link) = window_in(&bench, Lang::French, scheme).await;
        let look = window.look();
        let name = scheme_name(scheme);

        update(&mut window, Message::Show(Place::Spam)).await;
        update(
            &mut window,
            Message::List(list::Message::Press(Spot::Conversation(rows[2]))),
        )
        .await;
        shoot(
            &dir,
            &format!("spam-list-{name}"),
            size,
            look,
            window.view(),
        );

        update(&mut window, Message::Triage(Msg::Key(Key::Spam))).await;
        shoot(
            &dir,
            &format!("notspam-toast-{name}"),
            size,
            look,
            window.view(),
        );

        update(&mut window, Message::Show(Place::Inbox)).await;
        let first = conversations(&window)[0];
        update(
            &mut window,
            Message::List(list::Message::Press(Spot::Conversation(first))),
        )
        .await;
        shoot(
            &dir,
            &format!("inbox-report-{name}"),
            size,
            look,
            window.view(),
        );
        update(&mut window, Message::Triage(Msg::Key(Key::Spam))).await;
        // The background process recorded it: the list reads it again.
        recorded(&bench, &mut window, GestureKind::Spam, first).await;
        shoot(
            &dir,
            &format!("inbox-report-toast-{name}"),
            size,
            look,
            window.view(),
        );
    }
}
