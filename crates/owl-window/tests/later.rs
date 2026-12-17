//! Plus tard, the Trash and folds in the window (triage.md, sections 7, 8
//! and 11), through iced's simulator over the world's seeded Travail and a
//! fake background process that keeps every request: the picker's dates
//! under fixed clocks, the Plus tard place by due time, the chips of what
//! came back, the Trash's sheet and its request only after its button,
//! "Remettre" out of the trash, a fold's ids as shown and its line with
//! and without the labels agents put.

use chrono::{FixedOffset, TimeZone};
use owl_link::Request;
use owl_store::EntryKind;
use owl_types::{ConversationId, GestureKind, LocalId};
use owl_window::clock::Clock;
use owl_window::later::{self, From};
use owl_window::list::{self, Place, Spot};
use owl_window::triage::{Key, Msg};
use owl_window::{Message, Window, search};

use crate::common::{Bench, FakeDaemon, Linked, id, linked_at, press, run, up_to_date};

const TRAVAIL: &str = "alex.martin@ondine.example";

fn paris(y: i32, m: u32, d: u32, h: u32, min: u32) -> chrono::DateTime<FixedOffset> {
    FixedOffset::east_opt(3600)
        .unwrap()
        .with_ymd_and_hms(y, m, d, h, min, 0)
        .unwrap()
}

/// An instant in Paris, seconds since the epoch.
fn at(y: i32, m: u32, d: u32, h: u32) -> i64 {
    paris(y, m, d, h, 0).timestamp()
}

async fn world_at(bench: &Bench, clock: Clock) -> (Window, FakeDaemon, Linked) {
    bench.configure_world();
    bench.seed_world("travail", TRAVAIL);
    linked_at(
        bench,
        owl_window::desktop::Desktop::none(),
        vec![(id("travail"), up_to_date())],
        clock,
    )
    .await
}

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

/// The gestures asked: their kind, conversations and time to come back.
fn gestures(fake: &FakeDaemon) -> Vec<(GestureKind, Vec<ConversationId>, Option<i64>)> {
    fake.gestures()
        .into_iter()
        .filter_map(|r| match r {
            Request::Gesture { gesture, .. } => {
                Some((gesture.kind, gesture.conversations, gesture.until))
            }
            _ => None,
        })
        .collect()
}

/// Whether the window shows `words`, pickers and sheets included.
fn shows(window: &Window, words: &str) -> bool {
    let mut ui = crate::common::simulator(window, (1280.0, 800.0));
    ui.find(words).is_ok()
}

/// What a screen reader's click on `key` gives, as the pointer's would.
async fn click_node(window: &mut Window, key: &str) {
    let (tree, acts) = window.accessible();
    let message = acts
        .on
        .iter()
        .find(|(k, _)| k == key)
        .map(|(_, m)| m.clone())
        .unwrap_or_else(|| panic!("no {key} in\n{}", tree.dump()));
    update(window, message).await;
}

/// A node's name in the window's tree.
fn named(window: &Window, key: &str) -> String {
    let (tree, _) = window.accessible();
    tree.find(key)
        .unwrap_or_else(|| panic!("no {key} in\n{}", tree.dump()))
        .name
        .clone()
}

/// The first conversation of the list opened, then `b`: the picker over
/// the reader's toolbar.
async fn open_picker(window: &mut Window) -> ConversationId {
    let first = conversations(window)[0];
    update(
        window,
        Message::List(list::Message::Press(Spot::Conversation(first))),
    )
    .await;
    update(window, Message::Triage(Msg::Key(Key::Later))).await;
    assert_eq!(window.picker().map(|p| p.from), Some(From::Reader));
    first
}

#[tokio::test]
async fn the_picker_says_its_dates_and_sends_them_under_a_fixed_clock() {
    // Thursday 26 November, 8:52 (the mockup's): this evening, tomorrow
    // Friday, Monday the 30th.
    let bench = Bench::new();
    let (mut window, fake, _link) =
        world_at(&bench, Clock::Fixed(paris(2026, 11, 26, 8, 52))).await;
    let first = open_picker(&mut window).await;
    for words in [
        "Ce soir",
        "18:00",
        "ven. 9:00",
        "lun. 30 nov., 9:00",
        "Choisir le jour et l’heure…",
    ] {
        assert!(shows(&window, words), "{words} not shown");
    }
    press(&mut window, "Demain matin").await;
    assert!(window.picker().is_none(), "the picker closes");
    assert_eq!(
        gestures(&fake).last().unwrap(),
        &(GestureKind::Later, vec![first], Some(at(2026, 11, 27, 9)))
    );
    assert_eq!(window.toast().unwrap().words, "Revient demain 9:00");

    // An evening: no "Ce soir"; `2` is still tomorrow.
    let bench = Bench::new();
    let (mut window, fake, _link) =
        world_at(&bench, Clock::Fixed(paris(2026, 11, 26, 19, 30))).await;
    let first = open_picker(&mut window).await;
    assert!(!shows(&window, "Ce soir"));
    update(&mut window, Message::Triage(Msg::Later(later::Msg::Key(1)))).await;
    assert_eq!(
        gestures(&fake).last().unwrap(),
        &(GestureKind::Later, vec![first], Some(at(2026, 11, 27, 9)))
    );

    // A Friday: tomorrow a Saturday, next week Monday in three days.
    let bench = Bench::new();
    let (mut window, fake, _link) =
        world_at(&bench, Clock::Fixed(paris(2026, 11, 27, 10, 0))).await;
    open_picker(&mut window).await;
    assert!(shows(&window, "sam. 9:00"));
    press(&mut window, "La semaine prochaine").await;
    assert_eq!(gestures(&fake).last().unwrap().2, Some(at(2026, 11, 30, 9)));
    assert_eq!(window.toast().unwrap().words, "Revient lun. 30 nov., 9:00");

    // The 31st of December: tomorrow is next year's first day.
    let bench = Bench::new();
    let (mut window, fake, _link) = world_at(&bench, Clock::Fixed(paris(2026, 12, 31, 8, 0))).await;
    open_picker(&mut window).await;
    assert!(shows(&window, "lun. 4 janv. 2027, 9:00"));
    update(&mut window, Message::Triage(Msg::Later(later::Msg::Key(1)))).await;
    assert_eq!(gestures(&fake).last().unwrap().2, Some(at(2027, 1, 1, 9)));

    // `1` is "Ce soir" whatever the hour: in the evening it does nothing,
    // and `4` is still the chooser.
    let bench = Bench::new();
    let (mut window, fake, _link) =
        world_at(&bench, Clock::Fixed(paris(2026, 11, 26, 19, 30))).await;
    open_picker(&mut window).await;
    update(&mut window, Message::Triage(Msg::Later(later::Msg::Key(0)))).await;
    assert!(window.picker().is_some(), "1 did nothing");
    assert!(gestures(&fake).is_empty());
    update(&mut window, Message::Triage(Msg::Later(later::Msg::Key(3)))).await;
    assert!(window.picker().unwrap().chooser.is_some());
}

/// `msg` from the chooser.
fn chooser(msg: later::Msg) -> Message {
    Message::Triage(Msg::Later(msg))
}

/// `words` typed in the chooser's field, as the keyboard does.
async fn type_hour(window: &mut Window, words: &str) {
    let messages: Vec<Message> = {
        let mut ui = crate::common::simulator(window, (1280.0, 800.0));
        ui.click(later::hour_field()).expect("the hour's field");
        ui.typewrite(words);
        ui.into_messages().collect()
    };
    for message in messages {
        update(window, message).await;
    }
}

/// `b 4`: the picker, then its chooser.
async fn open_chooser(window: &mut Window) -> ConversationId {
    let first = open_picker(window).await;
    update(window, chooser(later::Msg::Key(3))).await;
    first
}

#[tokio::test]
async fn the_chooser_takes_a_day_and_an_hour_from_the_keys() {
    // The mockup's Thursday 26 November, 8:52.
    let bench = Bench::new();
    let (mut window, fake, _link) =
        world_at(&bench, Clock::Fixed(paris(2026, 11, 26, 8, 52))).await;

    // `b 4`: today chosen, no hour typed yet: 9:00 is still to come.
    let first = open_chooser(&mut window).await;
    let picker = window.picker().unwrap();
    let today = owl_words::when::Day::new(2026, 11, 26).unwrap();
    assert_eq!(picker.chooser.as_ref().map(|c| c.day), Some(today));
    for words in [
        "novembre 2026",
        "9:00",
        "12:00",
        "14:00",
        "18:00",
        "Revient aujourd’hui 9:00",
    ] {
        assert!(shows(&window, words), "{words} not shown");
    }
    // `1 4`, the button says it, `↵`.
    type_hour(&mut window, "14").await;
    assert!(shows(&window, "Revient aujourd’hui 14:00"));
    assert!(gestures(&fake).is_empty(), "nothing before ↵");
    update(&mut window, chooser(later::Msg::Go)).await;
    assert!(window.picker().is_none(), "the picker closes");
    assert_eq!(
        gestures(&fake),
        [(
            GestureKind::Later,
            vec![first],
            Some(paris(2026, 11, 26, 14, 0).timestamp())
        )]
    );
    assert_eq!(window.toast().unwrap().words, "Revient aujourd’hui 14:00");

    // `b 4 → 1 8 ↵`: tomorrow 18:00.
    update(&mut window, Message::Triage(Msg::Key(Key::Later))).await;
    update(&mut window, chooser(later::Msg::Key(3))).await;
    update(&mut window, chooser(later::Msg::Move(later::Move::Days(1)))).await;
    type_hour(&mut window, "18").await;
    assert!(shows(&window, "Revient demain 18:00"));
    update(&mut window, chooser(later::Msg::Go)).await;
    assert_eq!(
        gestures(&fake).last().unwrap().2,
        Some(paris(2026, 11, 27, 18, 0).timestamp())
    );
    assert_eq!(window.toast().unwrap().words, "Revient demain 18:00");

    // Every form of an hour; what is not one greys the button and `↵`
    // does nothing; Escape closes, nothing sent.
    update(&mut window, Message::Triage(Msg::Key(Key::Later))).await;
    update(&mut window, chooser(later::Msg::Key(3))).await;
    for (typed, said) in [
        ("14h30", "Revient aujourd’hui 14:30"),
        ("1430", "Revient aujourd’hui 14:30"),
        ("9", "Revient aujourd’hui 9:00"),
    ] {
        update(&mut window, chooser(later::Msg::Hour(typed.to_owned()))).await;
        assert!(shows(&window, said), "{typed}: {said} not shown");
    }
    for typed in ["25", "14:75"] {
        update(&mut window, chooser(later::Msg::Hour(typed.to_owned()))).await;
        assert!(shows(&window, "Une heure de 0:00 à 23:59"), "{typed}");
        update(&mut window, chooser(later::Msg::Go)).await;
        assert!(window.picker().is_some(), "{typed}: nothing done");
    }
    update(
        &mut window,
        Message::List(list::Message::Key(list::Key::Back)),
    )
    .await;
    assert!(window.picker().is_none());
    assert_eq!(gestures(&fake).len(), 2, "nothing sent");
}

#[tokio::test]
async fn an_hour_already_gone_today_is_that_hour_tomorrow() {
    let bench = Bench::new();
    let (mut window, fake, _link) =
        world_at(&bench, Clock::Fixed(paris(2026, 11, 26, 8, 52))).await;
    let first = open_chooser(&mut window).await;
    // 8:00 is gone: the button says tomorrow before `↵`.
    type_hour(&mut window, "8").await;
    assert!(shows(&window, "Revient demain 8:00"));
    assert!(!shows(&window, "Revient aujourd’hui 8:00"));
    update(&mut window, chooser(later::Msg::Go)).await;
    assert_eq!(
        gestures(&fake),
        [(
            GestureKind::Later,
            vec![first],
            Some(paris(2026, 11, 27, 8, 0).timestamp())
        )]
    );
    assert_eq!(window.toast().unwrap().words, "Revient demain 8:00");

    // The current minute is gone too; the next one is today.
    open_chooser(&mut window).await;
    update(&mut window, chooser(later::Msg::Hour("8:52".to_owned()))).await;
    assert!(shows(&window, "Revient demain 8:52"));
    update(&mut window, chooser(later::Msg::Hour("8:53".to_owned()))).await;
    assert!(shows(&window, "Revient aujourd’hui 8:53"));
    update(&mut window, chooser(later::Msg::Close)).await;

    // In the evening, a click on 12:00 acts at once: tomorrow at noon.
    let bench = Bench::new();
    let (mut window, fake, _link) =
        world_at(&bench, Clock::Fixed(paris(2026, 11, 26, 19, 30))).await;
    open_chooser(&mut window).await;
    click_node(&mut window, "later:at:12").await;
    assert!(window.picker().is_none());
    assert_eq!(
        gestures(&fake).last().unwrap().2,
        Some(paris(2026, 11, 27, 12, 0).timestamp())
    );
    assert_eq!(window.toast().unwrap().words, "Revient demain 12:00");
}

#[tokio::test]
async fn the_chooser_s_calendar_reaches_five_years_from_today() {
    let bench = Bench::new();
    let (mut window, fake, _link) =
        world_at(&bench, Clock::Fixed(paris(2026, 11, 26, 8, 52))).await;
    let day = |y, m, d| owl_words::when::Day::new(y, m, d).unwrap();
    let chosen = |window: &Window| window.picker().unwrap().chooser.as_ref().unwrap().day;

    // A day pressed, then 9:00 pressed: Monday the 30th.
    open_chooser(&mut window).await;
    click_node(&mut window, "later:day:30").await;
    assert_eq!(chosen(&window), day(2026, 11, 30));
    assert!(shows(&window, "Revient lun. 30 nov., 9:00"));
    click_node(&mut window, "later:at:9").await;
    assert_eq!(gestures(&fake).last().unwrap().2, Some(at(2026, 11, 30, 9)));
    assert_eq!(window.toast().unwrap().words, "Revient lun. 30 nov., 9:00");

    // Days before today are not offered; the arrows stop at today.
    open_chooser(&mut window).await;
    let (tree, _) = window.accessible();
    assert!(tree.find("later:day:25").unwrap().disabled);
    update(&mut window, chooser(later::Msg::Day(day(2026, 11, 25)))).await;
    update(
        &mut window,
        chooser(later::Msg::Move(later::Move::Days(-7))),
    )
    .await;
    assert_eq!(chosen(&window), day(2026, 11, 26));
    // `↓` a week, into December, the month following; `Page↓` a month.
    update(&mut window, chooser(later::Msg::Move(later::Move::Days(7)))).await;
    assert!(shows(&window, "décembre 2026"));
    update(
        &mut window,
        chooser(later::Msg::Move(later::Move::Months(1))),
    )
    .await;
    assert_eq!(chosen(&window), day(2027, 1, 3));
    assert!(shows(&window, "janvier 2027"));

    // Two years on by the calendar's arrows, the 26th, empty hour: 9:00.
    update(&mut window, chooser(later::Msg::Close)).await;
    open_chooser(&mut window).await;
    for _ in 0..24 {
        update(&mut window, chooser(later::Msg::Month(1))).await;
    }
    assert!(shows(&window, "novembre 2028"));
    update(&mut window, chooser(later::Msg::Day(day(2028, 11, 26)))).await;
    update(&mut window, chooser(later::Msg::Go)).await;
    assert_eq!(gestures(&fake).last().unwrap().2, Some(at(2028, 11, 26, 9)));
    assert_eq!(
        window.toast().unwrap().words,
        "Revient dim. 26 nov. 2028, 9:00"
    );

    // Five years at most: the calendar and `Page↓` stop there.
    open_chooser(&mut window).await;
    for _ in 0..100 {
        update(&mut window, chooser(later::Msg::Month(1))).await;
    }
    assert!(shows(&window, "novembre 2031"));
    update(
        &mut window,
        chooser(later::Msg::Move(later::Move::Months(100))),
    )
    .await;
    assert_eq!(chosen(&window), day(2031, 11, 26));
    assert_eq!(gestures(&fake).len(), 2, "nothing sent before ↵");
}

#[tokio::test]
async fn checked_conversations_go_later_from_the_batch_bar() {
    let bench = Bench::new();
    let (mut window, fake, _link) = world_at(&bench, Clock::mockup()).await;
    let rows = conversations(&window);
    for conversation in &rows[..3] {
        update(
            &mut window,
            Message::List(list::Message::Check {
                conversation: *conversation,
                range: false,
            }),
        )
        .await;
    }
    click_node(&mut window, "list:batch:later").await;
    let picker = window.picker().unwrap();
    assert_eq!((picker.from, picker.n), (From::Batch, 3));
    assert!(shows(&window, "Plus tard · 3 conversations"));
    // Escape closes it, nothing sent; `b` opens it again.
    update(
        &mut window,
        Message::List(list::Message::Key(list::Key::Back)),
    )
    .await;
    assert!(window.picker().is_none());
    update(&mut window, Message::Triage(Msg::Key(Key::Later))).await;
    press(&mut window, "Ce soir").await;
    assert_eq!(
        gestures(&fake),
        [(
            GestureKind::Later,
            rows[..3].to_vec(),
            Some(at(2026, 11, 26, 18))
        )]
    );
    assert_eq!(
        window.toast().unwrap().words,
        "3 conversations\u{202F}: reviennent aujourd’hui 18:00"
    );
    // A row's clock: that conversation only.
    click_node(&mut window, &format!("row:{}:later", rows[4])).await;
    assert_eq!(window.picker().map(|p| p.from), Some(From::Row(rows[4])));
    update(&mut window, Message::Triage(Msg::Later(later::Msg::Key(1)))).await;
    assert_eq!(gestures(&fake)[1].1, [rows[4]]);
}

#[tokio::test]
async fn the_plus_tard_place_lists_by_due_time() {
    let bench = Bench::new();
    bench.configure_world();
    bench.seed_world("travail", TRAVAIL);
    let rows = {
        let (window, _fake, _link) = world_at(&bench, Clock::mockup()).await;
        conversations(&window)
    };
    // Set aside out of order: the latest first.
    let dues = [
        (rows[5], at(2026, 12, 3, 9), "Plus tard/2026-12-03"),
        (rows[1], at(2026, 11, 27, 9), "Plus tard/2026-11-27"),
        (rows[3], at(2026, 11, 30, 9), "Plus tard/2026-11-30"),
    ];
    for (conversation, due, label) in dues {
        bench.set_aside("travail", conversation, due, label);
    }
    let (mut window, fake, _link) = linked_at(
        &bench,
        owl_window::desktop::Desktop::none(),
        vec![(id("travail"), up_to_date())],
        Clock::mockup(),
    )
    .await;
    assert_eq!(
        window.sidebar().counts(&id("travail")).map(|c| c.later),
        Some(3)
    );
    click_node(&mut window, "place:Later").await;
    assert_eq!(window.list().place(), Place::Later);
    assert_eq!(conversations(&window), [rows[1], rows[3], rows[5]]);
    assert_eq!(
        window.list().listing().later_root.as_deref(),
        Some("Plus tard")
    );
    let first = named(&window, &format!("row:{}", rows[1]));
    assert!(first.contains("revient demain 9:00"), "{first}");
    let second = named(&window, &format!("row:{}", rows[3]));
    assert!(second.contains("revient lun. 30 nov., 9:00"), "{second}");
    // Out of the inbox: its row puts it back, or sets it later again.
    click_node(&mut window, &format!("row:{}:to-inbox", rows[1])).await;
    click_node(&mut window, &format!("row:{}:later", rows[3])).await;
    update(&mut window, Message::Triage(Msg::Later(later::Msg::Key(2)))).await;
    assert_eq!(
        gestures(&fake),
        [
            (GestureKind::MoveToInbox, vec![rows[1]], None),
            (GestureKind::Later, vec![rows[3]], Some(at(2026, 11, 30, 9))),
        ]
    );
}

#[tokio::test]
async fn each_return_says_how_it_came_back() {
    let bench = Bench::new();
    bench.configure_world();
    bench.seed_world("travail", TRAVAIL);
    let rows = {
        let (window, _fake, _link) = world_at(&bench, Clock::mockup()).await;
        conversations(&window)
    };
    // Back at 9:00 today as planned; back at start, late since yesterday;
    // put back in the inbox on the phone.
    bench.mark_back(
        "travail",
        rows[2],
        at(2026, 11, 26, 9),
        Some(at(2026, 11, 26, 9)),
        false,
        false,
    );
    bench.mark_back(
        "travail",
        rows[3],
        at(2026, 11, 26, 8),
        Some(at(2026, 11, 25, 9)),
        true,
        false,
    );
    bench.mark_back("travail", rows[4], at(2026, 11, 26, 7), None, false, true);
    let (window, _fake, _link) = linked_at(
        &bench,
        owl_window::desktop::Desktop::none(),
        vec![(id("travail"), up_to_date())],
        Clock::mockup(),
    )
    .await;
    let said = |c: ConversationId| named(&window, &format!("row:{c}"));
    assert!(
        said(rows[2]).contains("revenu, prévu 9:00"),
        "{}",
        said(rows[2])
    );
    assert!(
        said(rows[3]).contains(
            "revenu en retard, prévu mer. 25 nov., 9:00\u{202F}; l’ordinateur était éteint"
        ),
        "{}",
        said(rows[3])
    );
    assert!(
        said(rows[4]).contains(
            "de retour dans la boîte, remis ailleurs\u{202F}; Hocus Owl n’y a pas touché"
        ),
        "{}",
        said(rows[4])
    );
    // Each row takes its third line.
    for c in &rows[2..5] {
        let entry = window
            .list()
            .listing()
            .entries
            .iter()
            .find(|e| matches!(e.kind, EntryKind::Conversation { id, .. } if id == *c))
            .unwrap();
        assert!(
            matches!(entry.kind, EntryKind::Conversation { chips: true, .. }),
            "{entry:?}"
        );
    }
}

/// "Non lu" kept at the top (S14, issue #121): the oldest conversation,
/// marked, heads the inbox under today's header.
#[tokio::test]
async fn a_conversation_kept_at_the_top_heads_the_inbox_under_today() {
    let bench = Bench::new();
    let oldest = {
        let (window, _fake, _link) = world_at(&bench, Clock::mockup()).await;
        let rows = conversations(&window);
        let oldest = *rows.last().unwrap();
        // Before: under an earlier day's header.
        let entry = window
            .list()
            .listing()
            .entries
            .iter()
            .position(|e| matches!(e.kind, EntryKind::Conversation { id, .. } if id == oldest))
            .unwrap();
        let items = window.list().items();
        let at = items
            .iter()
            .position(|i| *i == list::Item::Row(entry))
            .unwrap();
        let header = items[..at]
            .iter()
            .rev()
            .find_map(|i| match i {
                list::Item::Day(days) => Some(*days),
                _ => None,
            })
            .unwrap();
        assert_ne!(header, list::Days::Today);
        oldest
    };
    bench.mark_on_top("travail", oldest, at(2026, 11, 26, 8));
    let (window, _fake, _link) = linked_at(
        &bench,
        owl_window::desktop::Desktop::none(),
        vec![(id("travail"), up_to_date())],
        Clock::mockup(),
    )
    .await;
    assert_eq!(conversations(&window)[0], oldest);
    assert_eq!(
        window.list().items()[..2],
        [list::Item::Day(list::Days::Today), list::Item::Row(0)]
    );
    assert!(
        matches!(
            window.list().listing().entries[0].kind,
            EntryKind::Conversation { on_top: true, .. }
        ),
        "{:?}",
        window.list().listing().entries[0]
    );
}

#[tokio::test]
async fn the_trash_asks_first_and_sends_only_after_its_button() {
    let bench = Bench::new();
    let (mut window, fake, _link) = world_at(&bench, Clock::mockup()).await;
    let rows = conversations(&window);
    for conversation in &rows[..3] {
        update(
            &mut window,
            Message::List(list::Message::Check {
                conversation: *conversation,
                range: false,
            }),
        )
        .await;
    }
    // By its node: the sidebar's place says "Corbeille" too.
    click_node(&mut window, "list:batch:trash").await;
    assert_eq!(window.trash_ask().map(|a| (a.n, a.gmail)), Some((3, true)));
    assert!(shows(
        &window,
        "Mettre 3 conversations à la corbeille\u{202F}?"
    ));
    assert!(gestures(&fake).is_empty(), "nothing before its button");
    // "Annuler": nothing sent, still checked; `#` asks again.
    press(&mut window, "Annuler").await;
    assert!(window.trash_ask().is_none());
    assert!(gestures(&fake).is_empty());
    assert_eq!(window.list().checked(), rows[..3]);
    update(&mut window, Message::Triage(Msg::Key(Key::Trash))).await;
    // Keys do nothing while it asks.
    update(&mut window, Message::Triage(Msg::Key(Key::Archive))).await;
    assert!(gestures(&fake).is_empty());
    press(&mut window, "Mettre à la corbeille").await;
    assert_eq!(
        gestures(&fake),
        [(GestureKind::Trash, rows[..3].to_vec(), None)]
    );
    assert_eq!(
        window.toast().unwrap().words,
        "3 conversations à la corbeille"
    );
    // Nothing checked: `#` asks nothing.
    update(&mut window, Message::Triage(Msg::Key(Key::Trash))).await;
    assert!(window.trash_ask().is_none());
}

#[tokio::test]
async fn a_trashed_conversation_found_is_put_back() {
    let bench = Bench::new();
    bench.configure_world();
    bench.seed_world("travail", TRAVAIL);
    let rows = {
        let (window, _fake, _link) = world_at(&bench, Clock::mockup()).await;
        conversations(&window)
    };
    // In the trash, as Gmail keeps it: out of the inbox and All Mail, in
    // Trash.
    {
        let db = bench.sql("travail");
        db.execute(
            "INSERT INTO mailboxes (name, special_use, uidvalidity) VALUES ('[Gmail]/Trash', '\\Trash', 9)",
            [],
        )
        .unwrap();
        db.execute(
            "DELETE FROM labels WHERE label = '\\Inbox' AND message IN
                 (SELECT id FROM messages WHERE coalesce(thread, -id) = ?1)",
            [rows[0].key()],
        )
        .unwrap();
        db.execute(
            "UPDATE locations SET mailbox = (SELECT id FROM mailboxes WHERE name = '[Gmail]/Trash')
             WHERE message IN (SELECT id FROM messages WHERE coalesce(thread, -id) = ?1)",
            [rows[0].key()],
        )
        .unwrap();
    }
    let (mut window, fake, _link) = linked_at(
        &bench,
        owl_window::desktop::Desktop::none(),
        vec![(id("travail"), up_to_date())],
        Clock::mockup(),
    )
    .await;
    assert!(!conversations(&window).contains(&rows[0]));
    update(
        &mut window,
        Message::Search(search::Msg::Input("in:trash".to_owned())),
    )
    .await;
    update(&mut window, Message::Search(search::Msg::Run)).await;
    let (tree, _) = window.accessible();
    let hit = tree
        .all()
        .into_iter()
        .find(|n| n.key.starts_with("hit:") && n.key.ends_with(&rows[0].to_string()))
        .unwrap_or_else(|| panic!("not found in\n{}", tree.dump()))
        .key
        .clone();
    assert!(named(&window, &format!("{hit}:untrash")) == "Remettre");
    click_node(&mut window, &format!("{hit}:untrash")).await;
    assert_eq!(
        gestures(&fake),
        [(GestureKind::Untrash, vec![rows[0]], None)]
    );
    assert_eq!(window.toast().unwrap().words, "Sortie de la corbeille");
}

/// The world's first fold: its source and the conversations it shows.
fn first_fold(window: &Window) -> (String, Vec<ConversationId>) {
    let fold = window.list().listing().folds.first().expect("a fold");
    let source = fold.source.clone();
    let shown = window.list().fold_conversations(&source);
    (source, shown)
}

#[tokio::test]
async fn a_fold_sends_the_conversations_it_shows() {
    let bench = Bench::new();
    let (mut window, fake, _link) = world_at(&bench, Clock::mockup()).await;
    let (source, shown) = first_fold(&window);
    assert!(shown.len() >= 2, "{shown:?}");
    // A mail of the same source comes after the frame: not archived
    // unseen.
    let fold = window.list().listing().folds[0].clone();
    let raw = {
        let db = bench.sql("travail");
        let newest: i64 = db
            .query_row(
                "SELECT id FROM messages WHERE fold_source = ?1 ORDER BY internal_date DESC LIMIT 1",
                [&source],
                |r| r.get(0),
            )
            .unwrap();
        assert_eq!(LocalId(newest), fold.mails[0].message);
        let reader = owl_store::Reader::open(&bench.store_dir("travail"), &id("travail")).unwrap();
        reader.read_raw(LocalId(newest)).unwrap()
    };
    let text = String::from_utf8_lossy(&raw).replace("Message-ID: <", "Message-ID: <later-");
    {
        let mut store = bench.writer("travail");
        crate::common::put_mail(
            &mut store,
            TRAVAIL,
            text.as_bytes(),
            900,
            "inbox-99-later.eml",
        );
        owl_sync::threads::thread_new(&mut store).unwrap();
    }
    let reader = owl_store::Reader::open(&bench.store_dir("travail"), &id("travail")).unwrap();
    let now = reader.list(owl_store::List::Inbox, None).unwrap();
    let now = now.folds.iter().find(|f| f.source == source).unwrap();
    assert_eq!(
        now.mails.len(),
        fold.mails.len() + 1,
        "the store has one more"
    );

    click_node(&mut window, &format!("fold:{source}:archive")).await;
    assert_eq!(
        gestures(&fake),
        [(GestureKind::Archive, shown.clone(), None)]
    );
    assert_eq!(
        window.toast().unwrap().words,
        format!("{} conversations lues et rangées", shown.len())
    );
}

#[tokio::test]
async fn a_fold_s_line_counts_only_the_labels_agents_put() {
    let bench = Bench::new();
    bench.configure_world();
    bench.seed_world("travail", TRAVAIL);
    let (source, mails) = {
        let (window, _fake, _link) = world_at(&bench, Clock::mockup()).await;
        let (source, _) = first_fold(&window);
        // Without labels: its source, nothing more.
        assert_eq!(
            named(&window, &format!("fold:{source}")),
            format!(
                "{}, {source}, {}",
                window.list().listing().folds[0].title,
                owl_words::a11y::folded(
                    owl_words::Lang::French,
                    window.list().listing().folds[0].mails.len() as u64
                )
            )
        );
        let mails: Vec<LocalId> = window.list().listing().folds[0]
            .mails
            .iter()
            .map(|m| m.message)
            .collect();
        (source, mails)
    };
    assert!(mails.len() >= 3, "{mails:?}");
    bench.agent_label("travail", "secretaire", &mails[..3], "revue demandée");
    bench.agent_label("travail", "secretaire", &mails[..1], "CI rouge");
    // The user's label, or Gmail's, is not counted.
    bench
        .sql("travail")
        .execute(
            "INSERT INTO labels (message, label) VALUES (?1, 'Clients'), (?1, '\\Important')",
            [mails[1].0],
        )
        .unwrap();
    let (window, _fake, _link) = linked_at(
        &bench,
        owl_window::desktop::Desktop::none(),
        vec![(id("travail"), up_to_date())],
        Clock::mockup(),
    )
    .await;
    let fold = &window.list().listing().folds[0];
    assert_eq!(
        fold.labels,
        [("revue demandée".to_owned(), 3), ("CI rouge".to_owned(), 1)]
    );
    assert!(
        named(&window, &format!("fold:{source}"))
            .contains(&format!("revue demandée 3 · CI rouge 1 · {source}")),
        "{}",
        named(&window, &format!("fold:{source}"))
    );
}

/// Léo's school server (a plain IMAP account) as its store last saw it:
/// with or without UIDPLUS, with or without a `\Trash` mailbox.
async fn leo_window(bench: &Bench, uidplus: bool, trash: bool) -> (Window, FakeDaemon, Linked) {
    {
        let db = bench.sql("leo");
        db.execute("UPDATE meta SET server_uidplus = ?1", [uidplus])
            .unwrap();
        db.execute("DELETE FROM mailboxes WHERE special_use = '\\Trash'", [])
            .unwrap();
        if trash {
            db.execute(
                "INSERT INTO mailboxes (name, special_use, uidvalidity) VALUES ('Trash', '\\Trash', 3)",
                [],
            )
            .unwrap();
        }
    }
    let (mut window, fake, link) = linked_at(
        bench,
        owl_window::desktop::Desktop::none(),
        vec![(id("travail"), up_to_date()), (id("leo"), up_to_date())],
        Clock::mockup(),
    )
    .await;
    update(
        &mut window,
        Message::Sidebar(owl_window::sidebar::Message::Room(id("leo"))),
    )
    .await;
    assert_eq!(window.current(), Some(&id("leo")));
    (window, fake, link)
}

/// What a row's tools and the batch bar offer, by their keys' ends.
fn offered(window: &Window, row: ConversationId) -> (Vec<String>, Vec<String>) {
    let (tree, _) = window.accessible();
    let row_key = format!("row:{row}");
    let tools = tree
        .find(&row_key)
        .unwrap()
        .children
        .iter()
        .map(|n| n.key.trim_start_matches(&format!("{row_key}:")).to_owned())
        .collect();
    let bar = tree
        .find("list:batch")
        .map(|bar| {
            bar.children
                .iter()
                .map(|n| n.key.trim_start_matches("list:batch:").to_owned())
                .collect()
        })
        .unwrap_or_default();
    (tools, bar)
}

#[tokio::test]
async fn a_plain_server_offers_only_what_it_can_do() {
    let bench = Bench::new();
    bench.configure_world();
    bench.seed_world("travail", TRAVAIL);
    bench.seed_world("leo", "leo.martin@lycee-jean-moulin.example");

    // Without UIDPLUS: no Ranger, no Plus tard, no Corbeille; Lu stays.
    let (mut window, fake, _link) = leo_window(&bench, false, true).await;
    let rows = conversations(&window);
    assert!(!rows.is_empty());
    update(
        &mut window,
        Message::List(list::Message::Check {
            conversation: rows[0],
            range: false,
        }),
    )
    .await;
    let (tools, bar) = offered(&window, rows[0]);
    assert!(
        tools.iter().all(|t| t != "archive" && t != "later"),
        "{tools:?}"
    );
    assert_eq!(bar, ["read", "uncheck"]);
    for key in [Key::Archive, Key::Later, Key::Trash] {
        update(&mut window, Message::Triage(Msg::Key(key))).await;
    }
    assert!(window.picker().is_none() && window.trash_ask().is_none());
    assert!(gestures(&fake).is_empty(), "nothing it cannot do is asked");
    drop(window);
    drop(fake);

    // UIDPLUS, no `\Trash`: Ranger and Plus tard, no Corbeille.
    let (mut window, fake, _link) = leo_window(&bench, true, false).await;
    update(
        &mut window,
        Message::List(list::Message::Check {
            conversation: rows[0],
            range: false,
        }),
    )
    .await;
    let (tools, bar) = offered(&window, rows[0]);
    assert!(tools.iter().any(|t| t == "later"), "{tools:?}");
    assert_eq!(bar, ["archive", "read", "later", "uncheck"]);
    update(&mut window, Message::Triage(Msg::Key(Key::Trash))).await;
    assert!(window.trash_ask().is_none());
    drop(window);
    drop(fake);

    // And a `\Trash` mailbox: everything.
    let (mut window, _fake, _link) = leo_window(&bench, true, true).await;
    update(
        &mut window,
        Message::List(list::Message::Check {
            conversation: rows[0],
            range: false,
        }),
    )
    .await;
    assert_eq!(
        offered(&window, rows[0]).1,
        ["archive", "read", "later", "trash", "uncheck"]
    );
}
