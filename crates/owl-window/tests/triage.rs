//! Triage in the window (triage.md, sections 4, 5 and 6), through iced's
//! simulator over the world's seeded Travail and a fake background
//! process that keeps every request: each control's request in order, `z`
//! after each gesture and the toast saying what it undid, an agent's
//! toast, a search of three pages all checked, a refused record shown and
//! sent again, a gesture waiting offline and the network's return.

use std::time::{Duration, Instant};

use owl_link::{Event, GestureEvent, RecordState, Request};
use owl_store::{EntryKind, Outcome, Pace, Rights, TargetResult, Who};
use owl_types::{Actor, AgentName, AgentsDo, ConversationId, Gesture, GestureKind};
use owl_window::link::LinkEvent;
use owl_window::list::{self, Spot};
use owl_window::triage::{Key, Msg, STAY};
use owl_window::ui::motion::Pace as Hand;
use owl_window::{Message, Window, reader, search};

use crate::common::{
    self, AGENT_RECORD, Bench, FakeDaemon, Linked, Screen, id, linked, press, put_mail, run,
    up_to_date,
};

const TRAVAIL: &str = "alex.martin@ondine.example";

/// A request as the test reads it: its name, and the conversations a
/// gesture names.
fn said(request: &Request) -> (String, Vec<ConversationId>) {
    match request {
        Request::Gesture { gesture, .. } => (
            gesture.kind.name().to_owned(),
            gesture.conversations.clone(),
        ),
        Request::Opened { conversation, .. } => ("opened".to_owned(), vec![*conversation]),
        Request::Undo { .. } => ("undo".to_owned(), Vec::new()),
        Request::Retry { record, .. } => (format!("retry {record}"), Vec::new()),
        Request::Drop { record, .. } => (format!("drop {record}"), Vec::new()),
        other => (format!("{other:?}"), Vec::new()),
    }
}

fn asked(fake: &FakeDaemon) -> Vec<(String, Vec<ConversationId>)> {
    fake.gestures().iter().map(said).collect()
}

/// The list's conversations, newest first.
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

fn toast(window: &Window) -> (String, bool) {
    let toast = window.toast().expect("a toast");
    (toast.words.clone(), !toast.undo.is_empty())
}

async fn update(window: &mut Window, message: Message) {
    let task = window.update(message);
    run(window, task).await;
}

async fn key(window: &mut Window, key: Key) {
    update(window, Message::Triage(Msg::Key(key))).await;
}

async fn world(bench: &Bench) -> (Window, FakeDaemon, Linked) {
    bench.configure_world();
    bench.seed_world("travail", TRAVAIL);
    linked(
        bench,
        owl_window::desktop::Desktop::none(),
        vec![(id("travail"), up_to_date())],
    )
    .await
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

#[tokio::test]
async fn each_control_sends_its_request_and_z_undoes_each_gesture() {
    let bench = Bench::new();
    let (mut window, fake, _link) = world(&bench).await;
    let rows = conversations(&window);
    assert!(rows.len() >= 6, "{rows:?}");

    // "Tout cocher": every conversation; then "Tout décocher".
    press(&mut window, "Tout cocher").await;
    assert_eq!(window.list().checked(), rows);
    press(&mut window, "Tout décocher").await;
    assert!(window.list().checked().is_empty());

    // A box, then Shift and another: the range between.
    let check = |conversation| {
        Message::List(list::Message::Check {
            conversation,
            range: false,
        })
    };
    update(&mut window, check(rows[0])).await;
    update(&mut window, Message::Triage(Msg::Shift(true))).await;
    update(&mut window, check(rows[2])).await;
    update(&mut window, Message::Triage(Msg::Shift(false))).await;
    assert_eq!(window.list().checked(), rows[..3]);

    // The batch bar's "Ranger": one gesture, its toast, Annuler.
    click_node(&mut window, "list:batch:archive").await;
    assert_eq!(
        toast(&window),
        ("3 conversations lues et rangées".to_owned(), true)
    );
    assert!(window.list().checked().is_empty(), "the checks go");
    press(&mut window, "Annuler").await;
    assert_eq!(
        toast(&window),
        (
            "Annulé\u{202F}: 3 conversations lues et rangées".to_owned(),
            false
        )
    );

    // An unread conversation opened: marked read by opening.
    let unread = *rows
        .iter()
        .find(|c| window.list().row_of(**c).is_some_and(|r| r.unread))
        .expect("an unread conversation");
    let subject = window.list().row_of(unread).unwrap().subject.clone();
    update(
        &mut window,
        Message::List(list::Message::Press(Spot::Conversation(unread))),
    )
    .await;
    // `e` on it, then `z`.
    key(&mut window, Key::Archive).await;
    let quoted = format!("«\u{202F}{subject}\u{202F}»");
    assert_eq!(toast(&window).0, format!("{quoted} lue et rangée"));
    key(&mut window, Key::Undo).await;
    assert_eq!(
        toast(&window).0,
        format!("Annulé\u{202F}: {quoted} lue et rangée")
    );

    // `x` on the cursor, `⇧I` on what is checked, `z`.
    update(
        &mut window,
        Message::List(list::Message::Key(list::Key::Check)),
    )
    .await;
    assert_eq!(window.list().checked(), [unread]);
    key(&mut window, Key::Read).await;
    assert_eq!(toast(&window).0, "Lue");
    key(&mut window, Key::Undo).await;
    // `⇧U` with nothing checked: the conversation open; `z`.
    key(&mut window, Key::Unread).await;
    assert_eq!(toast(&window).0, "Non lu, gardé en haut");
    key(&mut window, Key::Undo).await;

    // The reader's toolbar: "Non lu", "Ranger" (by its node: the batch
    // bar and a fold say "Ranger" too).
    press(&mut window, "Non lu").await;
    click_node(&mut window, "reader:archive").await;

    // A row's hover: "Lu" or "Non lu", "Ranger".
    let other = rows[1];
    let read = window.list().row_of(other).unwrap().unread;
    let hovered = if read { "read" } else { "unread" };
    click_node(&mut window, &format!("row:{other}:{hovered}")).await;
    click_node(&mut window, &format!("row:{other}:archive")).await;

    // `* a` checks all, the batch bar's "Lu", `* n` with nothing left.
    key(&mut window, Key::Star).await;
    key(&mut window, Key::All).await;
    assert_eq!(window.list().checked(), rows);
    press(&mut window, "Lu").await;
    assert_eq!(
        toast(&window).0,
        format!("{} conversations lues", rows.len())
    );
    key(&mut window, Key::Star).await;
    key(&mut window, Key::All).await;
    key(&mut window, Key::Star).await;
    key(&mut window, Key::None).await;
    assert!(window.list().checked().is_empty());
    // `a` alone does nothing.
    key(&mut window, Key::All).await;
    assert!(window.list().checked().is_empty());

    let first = |kind: &str, c: &[ConversationId]| (kind.to_owned(), c.to_vec());
    assert_eq!(
        asked(&fake),
        [
            first("archive", &rows[..3]),
            first("undo", &[]),
            first("opened", &[unread]),
            first("archive", &[unread]),
            first("undo", &[]),
            first("mark_read", &[unread]),
            first("undo", &[]),
            first("mark_unread", &[unread]),
            first("undo", &[]),
            first("mark_unread", &[unread]),
            first("archive", &[unread]),
            first(if read { "mark_read" } else { "mark_unread" }, &[other]),
            first("archive", &[other]),
            first("mark_read", &rows),
        ]
    );
}

/// `conversation` opened by its row, then "Ranger": the background
/// process recorded it (the store says so) and the list is read again.
async fn range_open(window: &mut Window, bench: &Bench, conversation: ConversationId) {
    update(
        window,
        Message::List(list::Message::Press(Spot::Conversation(conversation))),
    )
    .await;
    click_node(window, "reader:archive").await;
    let mut store = bench.writer("travail");
    store
        .record(
            &Who::user(),
            &Gesture::on(GestureKind::Archive, vec![conversation]),
            &rights(),
            &mut Pace::new(),
            Instant::now(),
        )
        .unwrap();
    changed(window).await;
}

/// After "Ranger" on the conversation open, the list read again without
/// it opens the next one down.
#[tokio::test]
async fn the_next_conversation_opens_after_a_gesture() {
    let bench = Bench::new();
    let (mut window, _fake, _link) = world(&bench).await;
    let rows = conversations(&window);
    range_open(&mut window, &bench, rows[1]).await;
    assert!(!conversations(&window).contains(&rows[1]));
    assert_eq!(
        window.list().opened().map(|o| o.conversation),
        Some(rows[2])
    );
}

/// How many times the window said `conversation` opened.
fn openings(fake: &FakeDaemon, conversation: ConversationId) -> usize {
    asked(fake)
        .iter()
        .filter(|(name, on)| name == "opened" && on == &[conversation])
        .count()
}

/// A conversation ranged, the one under it unread: the window, on a
/// clock moved by hand and with the keyboard, opens that one by itself,
/// and the reader has read it from the store.
async fn opened_by_itself(window: &mut Window, bench: &Bench) -> (ConversationId, Hand) {
    let clock = Hand::manual();
    window.set_pace(clock.clone());
    update(window, Message::Focused(true)).await;
    let rows = conversations(window);
    let unread = |c: &ConversationId| window.list().row_of(*c).is_some_and(|r| r.unread);
    let at = (1..rows.len())
        .find(|i| unread(&rows[*i]))
        .expect("an unread conversation under another");
    let (ranged, next) = (rows[at - 1], rows[at]);
    range_open(window, bench, ranged).await;
    assert_eq!(window.list().opened().map(|o| o.conversation), Some(next));
    let shown = window.reader().shown().expect("a conversation shown");
    assert_eq!(shown.conversation, next);
    let read = shown.read.as_ref().and_then(|r| r.row.as_ref());
    assert!(read.is_some_and(|row| row.unread), "read from the store");
    (next, clock)
}

/// `by` went by on the window's clock, and it is told.
async fn after(window: &mut Window, clock: &Hand, by: Duration) {
    clock.advance(by);
    update(window, Message::Triage(Msg::Tick(clock.now()))).await;
}

const SHORT: Duration = Duration::from_millis(1);

/// The conversation the window opened by itself after a gesture is not
/// read by being shown (triage.md, section 2; S14, S27), nor by `k` to
/// another; one of the reader's keys in it marks it read, once.
#[tokio::test]
async fn the_conversation_opened_after_a_gesture_is_read_by_a_key_in_it() {
    let bench = Bench::new();
    let (mut window, fake, _link) = world(&bench).await;
    let (next, clock) = opened_by_itself(&mut window, &bench).await;
    after(&mut window, &clock, STAY - SHORT).await;
    assert_eq!(openings(&fake, next), 0, "shown, not his yet");
    let scroll = Message::Reader(reader::Msg::Key(reader::Key::Scroll(40.0)));
    update(&mut window, scroll.clone()).await;
    update(&mut window, scroll).await;
    assert_eq!(openings(&fake, next), 1);
}

/// He goes to another conversation without acting in it: it is left
/// unread; opened by him later, it is read as any other.
#[tokio::test]
async fn the_conversation_opened_after_a_gesture_and_left_stays_unread() {
    let bench = Bench::new();
    let (mut window, fake, _link) = world(&bench).await;
    let (next, clock) = opened_by_itself(&mut window, &bench).await;
    let other = *conversations(&window)
        .iter()
        .find(|c| **c != next)
        .expect("another conversation");
    let press = |c| Message::List(list::Message::Press(Spot::Conversation(c)));
    update(&mut window, press(other)).await;
    after(&mut window, &clock, STAY).await;
    assert_eq!(openings(&fake, next), 0, "left unread");
    update(&mut window, press(next)).await;
    assert_eq!(openings(&fake, next), 1, "his: he opened it");
}

/// The wheel turned over it, as a press in it, marks it read.
#[tokio::test]
async fn the_conversation_opened_after_a_gesture_is_read_by_a_scroll_in_it() {
    let bench = Bench::new();
    let (mut window, fake, _link) = world(&bench).await;
    let (next, _clock) = opened_by_itself(&mut window, &bench).await;
    // What the page says of the wheel turned at a point.
    let wheel = |window: &Window, at: iced::Point| -> Vec<Message> {
        let mut ui = common::simulator(window, (1280.0, 800.0));
        ui.point_at(at);
        ui.simulate([iced::Event::Mouse(iced::mouse::Event::WheelScrolled {
            delta: iced::mouse::ScrollDelta::Pixels { x: 0.0, y: -40.0 },
        })]);
        ui.into_messages()
            .filter(|m| matches!(m, Message::Reader(reader::Msg::Touched)))
            .collect()
    };
    let (list, page) = (
        iced::Point::new(400.0, 500.0),
        iced::Point::new(1000.0, 500.0),
    );
    assert!(wheel(&window, list).is_empty(), "over the list: not in it");
    let touched = wheel(&window, page);
    assert_eq!(touched.len(), 1, "the page says his scroll");
    for message in touched {
        update(&mut window, message).await;
    }
    assert_eq!(openings(&fake, next), 1);
    assert!(wheel(&window, page).is_empty(), "his now: no more said");
}

/// He stays on it: read after `STAY` with the keyboard; the time the
/// window is without the keyboard is not spent on it.
#[tokio::test]
async fn the_conversation_opened_after_a_gesture_is_read_once_he_stayed_on_it() {
    let bench = Bench::new();
    let (mut window, fake, _link) = world(&bench).await;
    let (next, clock) = opened_by_itself(&mut window, &bench).await;
    after(&mut window, &clock, STAY - SHORT).await;
    assert_eq!(openings(&fake, next), 0);
    update(&mut window, Message::Focused(false)).await;
    after(&mut window, &clock, STAY * 3).await;
    assert_eq!(openings(&fake, next), 0, "he is elsewhere");
    update(&mut window, Message::Focused(true)).await;
    after(&mut window, &clock, STAY - SHORT).await;
    assert_eq!(openings(&fake, next), 0, "counted from his return");
    after(&mut window, &clock, SHORT).await;
    after(&mut window, &clock, STAY).await;
    assert_eq!(openings(&fake, next), 1, "read, once");
}

/// "Non lu" on it: it stays unread while it is shown, however long.
#[tokio::test]
async fn non_lu_on_the_conversation_opened_after_a_gesture_keeps_it_unread() {
    let bench = Bench::new();
    let (mut window, fake, _link) = world(&bench).await;
    let (next, clock) = opened_by_itself(&mut window, &bench).await;
    key(&mut window, Key::Unread).await;
    assert_eq!(
        asked(&fake).last(),
        Some(&("mark_unread".to_owned(), vec![next]))
    );
    after(&mut window, &clock, STAY).await;
    update(
        &mut window,
        Message::Reader(reader::Msg::Key(reader::Key::Scroll(40.0))),
    )
    .await;
    assert_eq!(openings(&fake, next), 0);
}

/// "Ranger" on a fold opened moves the list's items under it up:
/// the next fold's head (a button) takes the place the opened head (no
/// button) had in the list's keyed column. The pointer over it, it is
/// drawn with its own state, never what was there before (#172: iced's
/// "Downcast on stateless state", and the window gone).
#[tokio::test]
async fn a_fold_ranged_leaves_the_items_under_it_their_own_state() {
    const SIZE: (f32, f32) = (1280.0, 800.0);
    let bench = Bench::new();
    let (mut window, _fake, _link) = world(&bench).await;
    let heads: Vec<usize> = window
        .list()
        .items()
        .iter()
        .filter_map(|item| match item {
            list::Item::Head(f) => Some(*f),
            _ => None,
        })
        .collect();
    let [first, second] = heads[..] else {
        panic!("two folds: {:?}", window.list().items());
    };
    let folds = window.list().listing().folds.clone();
    let mut screen = Screen::new(SIZE);
    screen.frame(&window, None);
    let source = folds[first].source.clone();
    update(
        &mut window,
        Message::List(list::Message::Press(Spot::Fold(source.clone()))),
    )
    .await;
    // Opened: its head is no button, its mails and its end under it.
    let items = window.list().items();
    assert!(items.contains(&list::Item::End(first)), "{items:?}");
    screen.frame(&window, None);
    update(
        &mut window,
        Message::List(list::Message::ArchiveFold(source)),
    )
    .await;
    // Its toast shows at once, the list as it was until the store says.
    assert!(window.toast().is_some());
    screen.frame(&window, None);
    // The background process recorded it: the store shows it.
    let mut conversations: Vec<ConversationId> =
        folds[first].mails.iter().map(|m| m.conversation).collect();
    conversations.dedup();
    bench
        .writer("travail")
        .record(
            &Who::user(),
            &Gesture::on(GestureKind::Archive, conversations),
            &rights(),
            &mut Pace::new(),
            Instant::now(),
        )
        .unwrap();
    changed(&mut window).await;
    let items = window.list().items();
    // The other fold's head where the opened one was.
    let list::Item::Head(f) = items[1] else {
        panic!("{items:?}");
    };
    assert_eq!(
        window.list().listing().folds[f].source,
        folds[second].source
    );
    let over = common::simulator(&window, SIZE)
        .find(folds[second].title.as_str())
        .expect("the second fold shows")
        .bounds()
        .center();
    screen.frame(&window, Some(over));
}

fn rights() -> Rights<'static> {
    static USER: owl_store::Audience = owl_store::Audience::User;
    Rights {
        account: "Travail",
        agents_on: false,
        agents_do: AgentsDo::Read,
        agents_read: &USER,
    }
}

async fn changed(window: &mut Window) {
    update(
        window,
        Message::Link(LinkEvent::Event(Box::new(Event::Changed {
            account: id("travail"),
            seq: 1,
            kinds: owl_link::Kinds::all(),
        }))),
    )
    .await;
}

/// An agent's gesture on the account shown: its toast names it; Annuler
/// undoes it and says whose it was.
#[tokio::test]
async fn an_agent_s_gesture_is_toasted_and_undone() {
    let bench = Bench::new();
    let (mut window, fake, _link) = world(&bench).await;
    let event = |state| GestureEvent {
        account: id("travail"),
        record: AGENT_RECORD,
        kind: GestureKind::Archive,
        who: Actor::Agent(AgentName::new("secretaire").unwrap()),
        conversations: 4,
        state,
        done: 0,
        moot: 0,
        refused: 0,
        words: None,
        draft: None,
    };
    for state in [RecordState::Waiting, RecordState::Done] {
        update(
            &mut window,
            Message::Link(LinkEvent::Event(Box::new(Event::Gesture(Box::new(event(
                state,
            )))))),
        )
        .await;
    }
    assert_eq!(
        toast(&window),
        ("secretaire a rangé 4 conversations".to_owned(), true)
    );
    press(&mut window, "Annuler").await;
    assert_eq!(
        toast(&window).0,
        "Annulé\u{202F}: 4 conversations lues et rangées par secretaire"
    );
    assert_eq!(asked(&fake), [("undo".to_owned(), Vec::new())]);
    // Another account's agent: no toast here.
    let _ = window.update(Message::Triage(Msg::Close));
    let mut perso = event(RecordState::Waiting);
    perso.account = id("perso");
    perso.record = 7;
    update(
        &mut window,
        Message::Link(LinkEvent::Event(Box::new(Event::Gesture(Box::new(perso))))),
    )
    .await;
    assert!(window.toast().is_none());
}

/// Three pages of results (100 rows a page), all checked by "Tout
/// cocher", the rows of the third never read: one gesture names them all.
#[tokio::test]
async fn a_three_page_search_is_checked_whole() {
    let bench = Bench::new();
    bench.configure_world();
    bench.seed_world("travail", TRAVAIL);
    {
        let mut store = bench.writer("travail");
        for n in 0..250u32 {
            let raw = format!(
                "From: Facture <factures@fournisseur.example>\r\nTo: {TRAVAIL}\r\n\
                 Subject: Relevé quasar {n}\r\nMessage-ID: <quasar-{n}@fournisseur.example>\r\n\
                 Date: Mon, 2 Nov 2026 08:{:02}:00 +0000\r\n\r\nRelevé quasar numéro {n}.\r\n",
                n % 60
            );
            put_mail(
                &mut store,
                TRAVAIL,
                raw.as_bytes(),
                5000 + n,
                "archive-quasar.eml",
            );
        }
        owl_sync::threads::thread_new(&mut store).unwrap();
    }
    let (mut window, fake, _link) = linked(
        &bench,
        owl_window::desktop::Desktop::none(),
        vec![(id("travail"), up_to_date())],
    )
    .await;
    update(
        &mut window,
        Message::Search(search::Msg::Input("quasar".to_owned())),
    )
    .await;
    update(&mut window, Message::Search(search::Msg::Run)).await;
    let hits = window.search().shown().unwrap().hits().len();
    assert_eq!(hits, 250);
    press(&mut window, "Tout cocher").await;
    assert_eq!(window.search().shown().unwrap().checked().len(), 250);
    press(&mut window, "Lu").await;
    let asked = asked(&fake);
    assert_eq!(asked.len(), 1, "{asked:?}");
    assert_eq!(asked[0].0, "mark_read");
    assert_eq!(asked[0].1.len(), 250);
    assert_eq!(toast(&window).0, "250 conversations lues");
}

/// A record the server refused: its row's chip, the reader's line with
/// "Réessayer" and "Laisser", each sending its request.
#[tokio::test]
async fn a_refused_record_is_shown_and_sent_again() {
    let bench = Bench::new();
    bench.configure_world();
    bench.seed_world("travail", TRAVAIL);
    let (record, conversation) = refused(&bench, "[LIMIT] Too many commands");
    let (mut window, fake, _link) = linked(
        &bench,
        owl_window::desktop::Desktop::none(),
        vec![(id("travail"), up_to_date())],
    )
    .await;
    let (tree, _) = window.accessible();
    let row = tree
        .find(&format!("row:{conversation}"))
        .unwrap_or_else(|| panic!("{}", tree.dump()));
    assert!(row.name.contains("pas fait sur Gmail"), "{}", row.name);
    update(
        &mut window,
        Message::List(list::Message::Press(Spot::Conversation(conversation))),
    )
    .await;
    let (tree, _) = window.accessible();
    assert_eq!(
        tree.find("reader:refused").map(|n| n.name.as_str()),
        Some("Gmail a refusé\u{202F}: [LIMIT] Too many commands")
    );
    press(&mut window, "Réessayer").await;
    press(&mut window, "Laisser").await;
    let asked = asked(&fake);
    assert_eq!(
        asked.iter().map(|(n, _)| n.as_str()).collect::<Vec<_>>(),
        [
            "opened".to_owned(),
            format!("retry {}", record.0),
            format!("drop {}", record.0)
        ]
    );
}

/// The newest inbox conversation marked read and refused by the server, as
/// the sender leaves it (the row shows what was asked, in the inbox still):
/// its record and conversation.
fn refused(bench: &Bench, words: &str) -> (owl_store::RecordId, ConversationId) {
    let mut store = bench.writer("travail");
    let reader = owl_store::Reader::open(&bench.store_dir("travail"), &id("travail")).unwrap();
    let listing = reader.list(owl_store::List::Inbox, None).unwrap();
    let conversation = listing
        .entries
        .iter()
        .find_map(|e| match e.kind {
            EntryKind::Conversation { id, .. } => Some(id),
            EntryKind::Fold(_) => None,
        })
        .unwrap();
    let recorded = store
        .record(
            &Who::user(),
            &Gesture::on(GestureKind::MarkUnread, vec![conversation]),
            &rights(),
            &mut Pace::new(),
            Instant::now(),
        )
        .unwrap();
    let record = store.begin(recorded.id).unwrap().unwrap();
    let outcomes: Vec<Outcome> = record
        .targets
        .iter()
        .map(|t| Outcome {
            message: t.message,
            result: TargetResult::Refused(words.to_owned()),
            sent_to: None,
            modseq: None,
        })
        .collect();
    store.settle(recorded.id, &outcomes).unwrap().unwrap();
    (recorded.id, conversation)
}

/// Offline, a gesture waits: the row's clock, the banner's count, the
/// toast's line; the network back and the gesture done, "Réseau revenu".
#[tokio::test]
async fn a_gesture_waits_offline_and_is_said_done_when_the_network_is_back() {
    let bench = Bench::new();
    bench.configure_world();
    bench.seed_world("travail", TRAVAIL);
    let mut offline = up_to_date();
    offline.state = owl_link::SyncState::Offline;
    offline.since = Some("2026-11-26T07:31:00Z".to_owned());
    let (mut window, _fake, _link) = linked(
        &bench,
        owl_window::desktop::Desktop::none(),
        vec![(id("travail"), offline.clone())],
    )
    .await;
    let rows = conversations(&window);
    // One checked, read here only for now.
    update(
        &mut window,
        Message::List(list::Message::Check {
            conversation: rows[0],
            range: false,
        }),
    )
    .await;
    press(&mut window, "Lu").await;
    let shown = window.toast().unwrap();
    assert_eq!(
        shown.line.as_deref(),
        Some("Ici seulement pour l\u{2019}instant\u{202F}: partira sur Gmail au retour du réseau")
    );
    // The background process recorded it: it waits.
    let mut store = bench.writer("travail");
    let recorded = store
        .record(
            &Who::user(),
            &Gesture::on(GestureKind::MarkUnread, vec![rows[0]]),
            &rights(),
            &mut Pace::new(),
            Instant::now(),
        )
        .unwrap();
    changed(&mut window).await;
    let (tree, _) = window.accessible();
    let row = tree.find(&format!("row:{}", rows[0])).unwrap();
    assert!(row.name.contains(", en attente"), "{}", row.name);
    let banner = tree.find("banner:0").unwrap();
    assert_eq!(
        banner.description.as_deref(),
        Some("1 geste attend ici et partira au retour du réseau")
    );

    // Back online; sent and done.
    update(
        &mut window,
        Message::Link(LinkEvent::Event(Box::new(Event::Sync {
            account: id("travail"),
            sync: Box::new(up_to_date()),
        }))),
    )
    .await;
    let record = store.begin(recorded.id).unwrap().unwrap();
    let done: Vec<Outcome> = record
        .targets
        .iter()
        .map(|t| Outcome {
            message: t.message,
            result: TargetResult::Done,
            sent_to: None,
            modseq: None,
        })
        .collect();
    store.settle(recorded.id, &done).unwrap().unwrap();
    changed(&mut window).await;
    assert_eq!(
        toast(&window),
        (
            "Réseau revenu\u{202F}: 1 geste fait sur Gmail".to_owned(),
            false
        )
    );
}

/// Section 9's reason lines, the first that holds: a person writing
/// directly, an agent's mark by its name, a mark known by its label only;
/// "Pas important" on a mark alone, sending `unmark_important` with its
/// toast, and absent on a mail written to you directly.
#[tokio::test]
async fn the_reason_lines_and_pas_important_on_a_mark_only() {
    use crate::driven::shows;

    let bench = Bench::new();
    bench.configure_world();
    let ids = bench.seed_world("travail", TRAVAIL);
    bench.mark_world(&ids);
    let (mut window, fake, _link) = linked(
        &bench,
        owl_window::desktop::Desktop::none(),
        vec![(id("travail"), up_to_date())],
    )
    .await;
    let rows = conversations(&window);
    let by_subject = |window: &Window, start: &str| {
        *rows
            .iter()
            .find(|c| {
                window
                    .list()
                    .row_of(**c)
                    .is_some_and(|r| r.subject.starts_with(start) && r.important)
            })
            .unwrap_or_else(|| panic!("no important {start:?} in the inbox"))
    };
    let direct = by_subject(&window, "Planning de décembre");
    let marked = by_subject(&window, "[ondine/atelier-api] Run failed");
    let labelled = by_subject(&window, "Rappel : entretiens annuels");

    let open = |conversation| Message::List(list::Message::Press(Spot::Conversation(conversation)));
    update(&mut window, open(direct)).await;
    assert!(shows(
        &window,
        "Important\u{202F}: Sophie t’écrit directement"
    ));
    assert!(!shows(&window, "Pas important"));

    update(&mut window, open(labelled)).await;
    assert!(shows(
        &window,
        "Important\u{202F}: marqué important (libellé «\u{202F}Marqué important\u{202F}»)"
    ));
    assert!(shows(&window, "Pas important"));

    update(&mut window, open(marked)).await;
    assert!(shows(
        &window,
        "Important\u{202F}: marqué important par secretaire"
    ));
    let before = fake.gestures().len();
    press(&mut window, "Pas important").await;
    assert_eq!(
        asked(&fake)[before..],
        [("unmark_important".to_owned(), vec![marked])]
    );
    assert_eq!(
        toast(&window),
        (
            "«\u{202F}[ondine/atelier-api] Run failed: CI - main (…\u{202F}»\u{202F}: pas important"
                .to_owned(),
            true
        )
    );

    // A screen reader's click asks the same.
    click_node(&mut window, "reader:not-important").await;
    assert_eq!(
        asked(&fake)[before + 1..],
        [("unmark_important".to_owned(), vec![marked])]
    );
}
