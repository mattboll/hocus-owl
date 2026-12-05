//! Motion (opening.md, section 6.5), on a test clock moved by hand: a
//! leaving row at 0, 140 and 280 ms; an undo halfway turns it back from
//! where it is; a mail arriving, rows an undo brings back, a fold archived
//! whole; no frames at rest; the desktop's reduced motion from a fake
//! portal on the bench's bus: every change at its end in the first frame,
//! no frames at all, the countdowns still, and the key followed while the
//! window is open. Each step is drawn as iced's runtime draws it, over the
//! last frame's state (#172).

use std::time::{Duration, Instant};

use iced::futures::StreamExt;
use iced::futures::channel::mpsc;
use owl_bench::{ColorScheme, FakePortal};
use owl_link::{Event, GestureAnswer, OutboxEvent};
use owl_store::{EntryKind, Rights, Who};
use owl_types::{AgentsDo, ConversationId, Gesture, GestureKind, OutboxState};
use owl_window::link::LinkEvent;
use owl_window::list::{Item, Piece};
use owl_window::portal::{self, Setting};
use owl_window::theme::Scheme;
use owl_window::triage::Msg;
use owl_window::ui::motion::{self, Pace, Pose};
use owl_window::{Message, Window};
use owl_words::Lang;

use crate::common::{self, Bench, Screen, WAIT, id, put_mail, run};

const TRAVAIL: &str = "alex.martin@ondine.example";
const SIZE: (f32, f32) = (1280.0, 800.0);

/// A mail that comes while the window is open.
const NEW_MAIL: &[u8] = b"From: =?utf-8?q?L=C3=A9a_Roux?= <lea.roux@ondine.example>\r\n\
To: Alex Martin <alex.martin@ondine.example>\r\n\
Subject: =?utf-8?q?Salle_r=C3=A9serv=C3=A9e_pour_jeudi?=\r\n\
Date: Thu, 26 Nov 2026 08:51:00 +0100\r\n\
Message-ID: <motion-new-1@ondine.example>\r\n\
MIME-Version: 1.0\r\n\
Content-Type: text/plain; charset=utf-8\r\n\
\r\n\
La salle 3 est a nous jeudi de 10 h a midi.\r\n";

fn rights() -> Rights<'static> {
    static USER: owl_store::Audience = owl_store::Audience::User;
    Rights {
        account: "Travail",
        agents_on: false,
        agents_do: AgentsDo::Read,
        agents_read: &USER,
    }
}

async fn update(window: &mut Window, message: Message) {
    let task = window.update(message);
    run(window, task).await;
}

/// The world's Travail, its clock in the test's hands, the desktop asking
/// for motion.
async fn world(bench: &Bench) -> (Window, Pace) {
    bench.configure_world();
    bench.seed_world("travail", TRAVAIL);
    let mut window = common::travail_window(bench, Lang::French, Scheme::Light).await;
    let pace = Pace::manual();
    window.set_pace(pace.clone());
    update(&mut window, Message::Motion(false)).await;
    (window, pace)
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

/// The item showing `conversation`, listed or leaving.
fn item_of(window: &Window, conversation: ConversationId) -> Option<usize> {
    let list = window.list();
    list.items().iter().position(|item| match *item {
        Item::Row(n) => matches!(
            list.listing().entries.get(n).map(|e| e.kind),
            Some(EntryKind::Conversation { id, .. }) if id == conversation
        ),
        _ => false,
    })
}

/// What leaves, by item.
fn leaving(window: &Window) -> Vec<usize> {
    window
        .list()
        .items()
        .iter()
        .enumerate()
        .filter(|(_, item)| matches!(item, Item::Gone(..)))
        .map(|(i, _)| i)
        .collect()
}

/// `conversations` archived as the background process records it: the
/// store shows it, and says it changed.
async fn archive(bench: &Bench, window: &mut Window, conversations: Vec<ConversationId>) {
    bench
        .writer("travail")
        .record(
            &Who::user(),
            &Gesture::on(GestureKind::Archive, conversations),
            &rights(),
            &mut owl_store::Pace::new(),
            Instant::now(),
        )
        .unwrap();
    changed(window).await;
}

/// The last gesture undone, as the background process does it.
async fn undo_in_store(bench: &Bench, window: &mut Window) {
    bench
        .writer("travail")
        .undo(&Who::user(), &rights())
        .unwrap();
    changed(window).await;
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

/// `ms` later, a frame.
async fn frame(window: &mut Window, pace: &Pace, ms: u64) {
    pace.advance(Duration::from_millis(ms));
    update(window, Message::Frame(pace.now())).await;
}

/// The toast a gesture's answer shows.
async fn toasted(window: &mut Window, n: u64) {
    update(
        window,
        Message::Triage(Msg::Answered {
            words: format!("{n} conversations lues et rangées"),
            line: None,
            answers: vec![(
                id("travail"),
                Ok(GestureAnswer {
                    journal: 1,
                    state: None,
                    conversations: n,
                    messages: n,
                }),
            )],
        }),
    )
    .await;
}

/// A send held, as the background process tells it.
fn held(entry: i64) -> Message {
    Message::Link(LinkEvent::Event(Box::new(Event::Outbox(Box::new(
        OutboxEvent {
            account: id("travail"),
            entry,
            draft: entry * 10,
            state: OutboxState::Held,
            hold_ms: Some(10_000),
            words: None,
            sent_copy: None,
            from: None,
            copy_from: None,
        },
    )))))
}

fn close(a: f32, b: f32) -> bool {
    (a - b).abs() < 1e-3
}

fn same(a: Pose, b: Pose) -> bool {
    close(a.x, b.x) && close(a.y, b.y) && close(a.opacity, b.opacity) && close(a.height, b.height)
}

#[tokio::test]
async fn a_leaving_row_slides_fades_then_closes_on_its_time() {
    let bench = Bench::new();
    let (mut window, pace) = world(&bench).await;
    let mut screen = Screen::new(SIZE);
    screen.frame(&window, None);
    assert!(!window.moving(), "at rest, no frame is asked for");

    let rows = conversations(&window);
    let gone = rows[0];
    let next = item_of(&window, rows[1]).unwrap();
    let total = window.list().heights().total();
    let next_top = window.list().heights().top(next);
    let its_height = window
        .list()
        .heights()
        .height(item_of(&window, gone).unwrap());
    archive(&bench, &mut window, vec![gone]).await;

    // At 0 ms: where it was, whole; the store no longer lists it.
    assert!(!conversations(&window).contains(&gone));
    let [ghost] = leaving(&window)[..] else {
        panic!("one row leaving: {:?}", window.list().items());
    };
    assert_eq!(window.list().items()[ghost], Item::Gone(0, Piece::Row));
    assert_eq!(window.list().pose(ghost), Pose::REST);
    assert!(window.moving(), "frames while it moves");
    assert_eq!(window.list().heights().total(), total, "its room kept");
    screen.frame(&window, None);

    // At 140 ms: slid right and faded, its room still kept.
    frame(&mut window, &pace, 140).await;
    let half = window.list().pose(ghost);
    assert!(same(half, motion::leaving(0.5)), "{half:?}");
    assert!(half.x > 0.0 && half.x < motion::SLIDE, "{half:?}");
    assert!(half.opacity > 0.0 && half.opacity < 1.0, "{half:?}");
    assert!(close(half.height, 1.0), "{half:?}");
    let below = item_of(&window, rows[1]).unwrap();
    assert!(close(window.list().heights().top(below), next_top));
    screen.frame(&window, None);

    // Past its slide, its height closes.
    frame(&mut window, &pace, 70).await;
    let closing = window.list().pose(ghost);
    assert!(
        closing.height < 1.0 && closing.opacity <= 0.0,
        "{closing:?}"
    );
    screen.frame(&window, None);

    // At 280 ms: gone, the rows under it up by its height, no more frames.
    frame(&mut window, &pace, 70).await;
    assert!(leaving(&window).is_empty(), "{:?}", window.list().items());
    assert!(close(window.list().heights().total(), total - its_height));
    assert!(!window.moving(), "at rest again, no frame");
    screen.frame(&window, None);
}

#[tokio::test]
async fn an_undo_halfway_turns_the_row_back_from_where_it_is() {
    let bench = Bench::new();
    let (mut window, pace) = world(&bench).await;
    let mut screen = Screen::new(SIZE);
    let gone = conversations(&window)[1];
    archive(&bench, &mut window, vec![gone]).await;
    frame(&mut window, &pace, 140).await;
    let ghost = leaving(&window)[0];
    let halfway = window.list().pose(ghost);
    screen.frame(&window, None);

    // Listed again while it leaves: back in its place, from where it was.
    undo_in_store(&bench, &mut window).await;
    assert!(leaving(&window).is_empty());
    let back = item_of(&window, gone).expect("listed again");
    let now = window.list().pose(back);
    assert!(same(now, halfway), "no jump: {now:?} from {halfway:?}");
    screen.frame(&window, None);
    frame(&mut window, &pace, 70).await;
    let returning = window.list().pose(back);
    assert!(returning.x < halfway.x, "{returning:?} after {halfway:?}");
    assert!(returning.opacity > halfway.opacity);
    screen.frame(&window, None);

    // Home, and its glow gone: at rest.
    frame(&mut window, &pace, 300).await;
    assert_eq!(window.list().pose(back), Pose::REST);
    frame(&mut window, &pace, motion::GLOW.as_millis() as u64).await;
    assert!(!window.moving());
}

/// While the copy lists headers, the rows it brings are drawn still: no
/// frame for a copy (smoothness.md, section 1.3).
#[tokio::test]
async fn rows_a_copy_lists_arrive_still() {
    let bench = Bench::new();
    let (mut window, _pace) = world(&bench).await;
    let mut sync = common::up_to_date();
    sync.state = owl_link::SyncState::Copying;
    sync.copy.phase = owl_link::Phase::Headers;
    update(
        &mut window,
        Message::Link(LinkEvent::Event(Box::new(Event::Sync {
            account: id("travail"),
            sync: Box::new(sync),
        }))),
    )
    .await;
    {
        let mut store = bench.writer("travail");
        put_mail(&mut store, TRAVAIL, NEW_MAIL, 900, "inbox-new");
        owl_sync::threads::thread_new(&mut store).unwrap();
    }
    changed(&mut window).await;
    let new = conversations(&window)[0];
    let at = item_of(&window, new).unwrap();
    assert_eq!(window.list().pose(at), Pose::REST, "on screen, still");
    assert!(!window.moving(), "no frame asked");
}

#[tokio::test]
async fn a_mail_arriving_drops_in_and_an_undo_brings_rows_back_from_the_right() {
    let bench = Bench::new();
    bench.configure_world();
    bench.seed_world("travail", TRAVAIL);
    let (mut window, fake, _link) = common::linked(
        &bench,
        owl_window::desktop::Desktop::none(),
        vec![(id("travail"), common::up_to_date())],
    )
    .await;
    let pace = Pace::manual();
    window.set_pace(pace.clone());
    update(&mut window, Message::Motion(false)).await;
    let mut screen = Screen::new(SIZE);
    screen.frame(&window, None);

    // A mail comes: from above, fading in, its ground in the account's
    // colour.
    {
        let mut store = bench.writer("travail");
        put_mail(&mut store, TRAVAIL, NEW_MAIL, 900, "inbox-new");
        owl_sync::threads::thread_new(&mut store).unwrap();
    }
    changed(&mut window).await;
    let new = conversations(&window)[0];
    let at = item_of(&window, new).unwrap();
    let first = window.list().pose(at);
    assert!(close(first.y, -motion::DROP) && close(first.opacity, 0.0));
    screen.frame(&window, None);
    frame(&mut window, &pace, 100).await;
    let coming = window.list().pose(at);
    assert!(coming.y > first.y && coming.y < 0.0, "{coming:?}");
    frame(&mut window, &pace, 300).await;
    assert_eq!(window.list().pose(at), Pose::REST);
    assert!(window.moving(), "its glow still fades");
    frame(&mut window, &pace, 1000).await;
    assert!(!window.moving());

    // Two rows archived and gone; Annuler brings them back from where
    // they went.
    let two = conversations(&window)[1..3].to_vec();
    archive(&bench, &mut window, two.clone()).await;
    assert_eq!(leaving(&window).len(), 2);
    frame(&mut window, &pace, 300).await;
    assert!(leaving(&window).is_empty());
    update(&mut window, Message::Triage(Msg::Undo)).await;
    // `update` ran the request: the fake heard Annuler.
    assert!(matches!(
        fake.gestures().last(),
        Some(owl_link::Request::Undo { .. })
    ));
    undo_in_store(&bench, &mut window).await;
    for conversation in &two {
        let at = item_of(&window, *conversation).expect("back");
        let pose = window.list().pose(at);
        assert!(
            close(pose.x, motion::SLIDE) && close(pose.y, 0.0),
            "{pose:?}"
        );
    }
    screen.frame(&window, None);
    frame(&mut window, &pace, 150).await;
    screen.frame(&window, None);
    frame(&mut window, &pace, 1200).await;
    for conversation in &two {
        let at = item_of(&window, *conversation).unwrap();
        assert_eq!(window.list().pose(at), Pose::REST);
    }
    // Annuler's own toast still counts down its 10 s; closed, nothing moves.
    assert!(window.moving());
    update(&mut window, Message::Triage(Msg::Close)).await;
    assert!(!window.moving());
}

#[tokio::test]
async fn a_fold_archived_whole_folds_up_then_leaves() {
    let bench = Bench::new();
    let (mut window, pace) = world(&bench).await;
    let mut screen = Screen::new(SIZE);
    let folds = window.list().listing().folds.clone();
    let source = folds[0].source.clone();
    update(
        &mut window,
        Message::List(owl_window::list::Message::Press(
            owl_window::list::Spot::Fold(source.clone()),
        )),
    )
    .await;
    screen.frame(&window, None);
    let mut mails: Vec<ConversationId> = folds[0].mails.iter().map(|m| m.conversation).collect();
    mails.dedup();
    archive(&bench, &mut window, mails).await;

    // Its head, its mails and its end leave together.
    let pieces: Vec<Item> = leaving(&window)
        .into_iter()
        .map(|i| window.list().items()[i])
        .collect();
    assert_eq!(pieces.first(), Some(&Item::Gone(0, Piece::Head)));
    assert_eq!(pieces.last(), Some(&Item::Gone(0, Piece::End)));
    assert_eq!(pieces.len(), folds[0].mails.len() + 2);
    let head = leaving(&window)[0];
    screen.frame(&window, None);

    // Its mails fold up first; the card waits.
    frame(&mut window, &pace, 100).await;
    let mail = window.list().pose(head + 1);
    assert!(mail.height < 1.0 && mail.opacity < 1.0, "{mail:?}");
    assert_eq!(window.list().pose(head), Pose::REST);
    screen.frame(&window, None);
    // Then the card leaves as a row does.
    frame(&mut window, &pace, 150).await;
    assert!(window.list().pose(head).x > 0.0);
    screen.frame(&window, None);
    frame(&mut window, &pace, 200).await;
    assert!(leaving(&window).is_empty());
    assert!(!window.moving());
    screen.frame(&window, None);
}

/// The settings the portal's follower says next.
async fn next(settings: &mut mpsc::Receiver<Setting>) -> Setting {
    tokio::time::timeout(WAIT, settings.next())
        .await
        .expect("no setting in time")
        .expect("the portal's follower ended")
}

/// What the follower says until it says something of motion, given to
/// the window.
async fn follow(window: &mut Window, settings: &mut mpsc::Receiver<Setting>) -> bool {
    loop {
        match next(settings).await {
            Setting::Scheme(scheme) => update(window, Message::Scheme(scheme)).await,
            Setting::DoubleClick(_) => {}
            Setting::Reduced(reduced) => {
                update(window, Message::Motion(reduced)).await;
                return reduced;
            }
        }
    }
}

#[tokio::test]
async fn with_reduced_motion_nothing_moves_and_the_key_is_followed() {
    let bench = Bench::new();
    let bus = bench.sandbox.bus();
    let fake = FakePortal::start(&bus, ColorScheme::Light);
    fake.set_reduced_motion(Some(true));
    bench.configure_world();
    bench.seed_world("travail", TRAVAIL);
    let mut window = common::travail_window(&bench, Lang::French, Scheme::Light).await;
    let pace = Pace::manual();
    window.set_pace(pace.clone());
    let connection = owl_bench::connect(bus.address()).await.unwrap();
    let (tx, mut settings) = mpsc::channel(8);
    let follower = tokio::spawn(portal::follow(connection, tx));
    assert!(
        follow(&mut window, &mut settings).await,
        "reduced, read at start"
    );
    assert!(window.still());
    let mut screen = Screen::new(SIZE);
    screen.frame(&window, None);

    // A gesture: its end in the first frame, no frames at all.
    let rows = conversations(&window);
    let total = window.list().heights().total();
    let their_heights: f32 = rows[..2]
        .iter()
        .map(|c| {
            window
                .list()
                .heights()
                .height(item_of(&window, *c).unwrap())
        })
        .sum();
    archive(&bench, &mut window, rows[..2].to_vec()).await;
    assert!(leaving(&window).is_empty(), "{:?}", window.list().items());
    assert!(close(
        window.list().heights().total(),
        total - their_heights
    ));
    assert!(!window.moving());
    // The toast, still: its countdown whole, no frames.
    toasted(&mut window, 2).await;
    assert!(window.toast().is_some());
    assert!(!window.moving());
    screen.frame(&window, None);
    // Undone: back at once.
    undo_in_store(&bench, &mut window).await;
    for conversation in &rows[..2] {
        let at = item_of(&window, *conversation).expect("back");
        assert_eq!(window.list().pose(at), Pose::REST);
    }
    assert!(!window.moving());
    // A send held: its seconds count in its words, its line still.
    update(&mut window, held(1)).await;
    assert!(!window.moving());
    let said = window.sending().bars()[0].clone();
    assert_eq!(window.sending().seconds_left(&said), Some(10));
    screen.frame(&window, None);
    // A sheet: there at once.
    update(&mut window, Message::Settings(id("travail"))).await;
    assert!(window.sheets().is_open());
    assert!(!window.moving());
    screen.frame(&window, None);
    update(&mut window, Message::Sheet(owl_window::sheets::Msg::Close)).await;

    // The desktop's switch turned off while the window is open: what
    // happens next moves.
    fake.set_reduced_motion(Some(false));
    assert!(!follow(&mut window, &mut settings).await);
    assert!(!window.still());
    archive(&bench, &mut window, rows[2..3].to_vec()).await;
    assert_eq!(leaving(&window).len(), 1);
    assert!(window.moving());
    screen.frame(&window, None);

    // And on again halfway: what moves ends at once.
    frame(&mut window, &pace, 140).await;
    fake.set_reduced_motion(Some(true));
    assert!(follow(&mut window, &mut settings).await);
    assert!(leaving(&window).is_empty());
    assert!(!window.moving());
    screen.frame(&window, None);
    follower.abort();
}

#[tokio::test]
async fn without_the_portal_s_key_gnome_s_animations_say_it() {
    let bench = Bench::new();
    let bus = bench.sandbox.bus();
    let fake = FakePortal::start(&bus, ColorScheme::Dark);
    fake.set_animations(Some(false));
    let connection = owl_bench::connect(bus.address()).await.unwrap();
    let (tx, mut settings) = mpsc::channel(8);
    let follower = tokio::spawn(portal::follow(connection, tx));
    let said = |settings: Vec<Setting>| {
        settings.into_iter().find_map(|s| match s {
            Setting::Reduced(reduced) => Some(reduced),
            Setting::Scheme(_) | Setting::DoubleClick(_) => None,
        })
    };
    let first = vec![next(&mut settings).await, next(&mut settings).await];
    assert_eq!(said(first), Some(true), "GNOME's animations off");
    fake.set_animations(Some(true));
    assert_eq!(next(&mut settings).await, Setting::Reduced(false));
    // The portal's own key, once it has one, wins over GNOME's.
    fake.set_reduced_motion(Some(true));
    assert_eq!(next(&mut settings).await, Setting::Reduced(true));
    fake.set_animations(Some(true));
    assert_eq!(next(&mut settings).await, Setting::Reduced(true));
    follower.abort();

    // Neither: motion on.
    let other = Bench::new();
    let bus = other.sandbox.bus();
    let _quiet = FakePortal::start(&bus, ColorScheme::Dark);
    let connection = owl_bench::connect(bus.address()).await.unwrap();
    let (tx, mut settings) = mpsc::channel(8);
    let follower = tokio::spawn(portal::follow(connection, tx));
    let first = vec![next(&mut settings).await, next(&mut settings).await];
    assert_eq!(said(first), Some(false));
    follower.abort();
}

/// The empty inbox's drawing (smoothness.md, section 3.2): the inbox
/// emptied while shown, it settles once its row has left, 2 s, then no
/// frame is asked; with reduced motion, or opened on an empty inbox, it is
/// still from the start.
#[tokio::test]
async fn the_empty_inbox_s_drawing_settles_once_then_is_still() {
    let bench = Bench::new();
    bench.configure_world();
    {
        let mut store = bench.writer("travail");
        put_mail(&mut store, TRAVAIL, NEW_MAIL, 900, "inbox-new");
        owl_sync::threads::thread_new(&mut store).unwrap();
    }
    let mut window = common::travail_window(&bench, Lang::French, Scheme::Light).await;
    let pace = Pace::manual();
    window.set_pace(pace.clone());
    update(&mut window, Message::Motion(false)).await;
    assert!(!window.list().asleep(false));
    let mut screen = Screen::new(SIZE);
    screen.frame(&window, None);

    let all = conversations(&window);
    archive(&bench, &mut window, all).await;
    assert!(window.moving());
    assert!(!window.list().asleep(false), "its row still leaving");
    screen.frame(&window, None);
    frame(&mut window, &pace, 300).await;
    assert!(window.list().asleep(false));
    assert!(window.moving(), "it settles");
    screen.frame(&window, None);
    frame(&mut window, &pace, 1000).await;
    assert!(window.moving());
    screen.frame(&window, None);
    frame(&mut window, &pace, 1001).await;
    assert!(!window.moving(), "still after 2 s");
    screen.frame(&window, None);

    // Back, then emptied again with reduced motion: still at once.
    undo_in_store(&bench, &mut window).await;
    update(&mut window, Message::Motion(true)).await;
    assert!(!window.list().asleep(false));
    let all = conversations(&window);
    archive(&bench, &mut window, all).await;
    assert!(window.list().asleep(false));
    assert!(!window.moving());
    screen.frame(&window, None);

    // A window opened on the empty inbox: still.
    let mut window = common::travail_window(&bench, Lang::French, Scheme::Light).await;
    window.set_pace(pace.clone());
    update(&mut window, Message::Motion(false)).await;
    assert!(window.list().asleep(false));
    assert!(!window.moving());
}
