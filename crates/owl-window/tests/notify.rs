//! The window's side of the notifications (daily-use.md, sections 1.7 and
//! 1.8; #139): it tells the background process its focus and the account
//! it shows (`window_state`), at each change and at each connection; a
//! notification's click (`show` with a conversation, or `--conversation`
//! at start) opens that conversation; and "Me prévient" says the bubbles.

use owl_link::Event;
use owl_store::EntryKind;
use owl_types::{AccountId, ConversationId};
use owl_window::desktop::Desktop;
use owl_window::link::LinkEvent;
use owl_window::list::Spot;
use owl_window::{Boot, Message, Window};
use owl_words::Lang;

use crate::common::{
    Bench, FakeDaemon, Linked, accounts, id, linked, run, simulator, up_to_date, world_boot,
};

const TRAVAIL: &str = "alex.martin@ondine.example";

async fn update(window: &mut Window, message: Message) {
    let task = window.update(message);
    run(window, task).await;
}

async fn world(bench: &Bench) -> (Window, FakeDaemon, Linked) {
    bench.configure_world();
    bench.seed_world("travail", TRAVAIL);
    linked(bench, Desktop::none(), vec![(id("travail"), up_to_date())]).await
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

fn state(focused: bool, account: &str) -> (bool, Option<AccountId>) {
    (focused, Some(id(account)))
}

#[tokio::test]
async fn the_window_tells_its_focus_and_the_account_it_shows() {
    let bench = Bench::new();
    let (mut window, fake, _link) = world(&bench).await;
    // Connected: said once, unfocused until the desktop says otherwise.
    assert_eq!(fake.window_states(), [state(false, "travail")]);

    update(&mut window, Message::Focused(true)).await;
    update(&mut window, Message::Focused(true)).await;
    assert_eq!(
        fake.window_states(),
        [state(false, "travail"), state(true, "travail")],
        "a change only"
    );
    // Another account, in front: "he looked" at it.
    update(&mut window, Message::Nth(1)).await;
    let other = window.current().cloned().unwrap();
    assert_ne!(other, id("travail"));
    update(&mut window, Message::Focused(false)).await;
    assert_eq!(
        fake.window_states(),
        [
            state(false, "travail"),
            state(true, "travail"),
            (true, Some(other.clone())),
            (false, Some(other)),
        ]
    );
}

#[tokio::test]
async fn a_notification_s_click_opens_its_conversation() {
    let bench = Bench::new();
    let (mut window, _fake, _link) = world(&bench).await;
    let shown = conversations(&window);
    let wanted = shown[3];
    update(
        &mut window,
        Message::Link(LinkEvent::Event(Box::new(Event::Show {
            account: Some(id("travail")),
            conversation: Some(wanted),
            message: None,
            activation_token: None,
            sheet: None,
            place: None,
            outbox: None,
            mailto: None,
        }))),
    )
    .await;
    let (account, opened) = window.opened().expect("a conversation opened");
    assert_eq!((account, opened.conversation), (id("travail"), wanted));
    assert_eq!(window.list().cursor(), Some(&Spot::Conversation(wanted)));
}

#[tokio::test]
async fn started_with_a_conversation_the_window_opens_it() {
    let bench = Bench::new();
    bench.configure_world();
    bench.seed_world("travail", TRAVAIL);
    // Its id, as the world's window lists it.
    let first =
        crate::common::travail_window(&bench, Lang::French, owl_window::theme::Scheme::Light).await;
    let wanted = conversations(&first)[2];
    drop(first);

    let boot = Boot {
        conversation: Some(wanted),
        ..world_boot(&bench, "travail", Lang::French, Desktop::none())
    };
    let (mut window, _) = Window::new(boot);
    let opened = window.update(Message::Link(LinkEvent::Event(Box::new(accounts(
        "#8FB3FF",
    )))));
    run(&mut window, opened).await;
    let (account, opened) = window.opened().expect("a conversation opened");
    assert_eq!((account, opened.conversation), (id("travail"), wanted));
}

#[tokio::test]
async fn me_previent_says_the_dot_and_the_bubbles() {
    let bench = Bench::new();
    let (mut window, _fake, _link) = world(&bench).await;
    update(&mut window, Message::Settings(id("travail"))).await;
    let line = owl_words::account::NOTIFY_LINE.get(Lang::French);
    assert!(
        line.ends_with("et une bulle pour chaque mail important"),
        "{line}"
    );
    let mut ui = simulator(&window, (1280.0, 800.0));
    assert!(ui.find(line).is_ok(), "the settings sheet says {line}");
}
