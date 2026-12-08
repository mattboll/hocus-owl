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
        shoot(
            &dir,
            &format!("inbox-report-toast-{name}"),
            size,
            look,
            window.view(),
        );
    }
}
