//! The window after an upgrade (daily-use.md, sections 3.6 and 3.11), over
//! the world's Travail and a fake background process; a test's
//! [`Relaunch`] stands for `execve` and notes what the window asks. On
//! `upgrading` the draft is saved and closed first, then the relaunch is
//! asked on the same account, place, conversation and draft; a sheet open
//! holds it back until it closes, unless another protocol refuses the
//! window; a window that missed `upgrading` relaunches when the version
//! it meets is the one its program on disk answers now.

use std::sync::Arc;
use std::time::Duration;

use owl_link::{DraftRequest, Event, Problem, Request};
use owl_window::app::Link;
use owl_window::composer::{Msg, Open};
use owl_window::desktop::{Desktop, FakeRelaunch, Relaunch, Relaunched};
use owl_window::link::LinkEvent;
use owl_window::list::Opened;
use owl_window::sheets;
use owl_window::{Message, Window};

use crate::common::{Bench, id};
use crate::composer::{Pump, conversation_of, mail, world};

const SETTLE: Duration = Duration::from_millis(300);

fn relaunching() -> (Desktop, Arc<FakeRelaunch>) {
    let fake = Arc::new(FakeRelaunch::default());
    let desktop = Desktop {
        relaunch: Relaunch::Fake(fake.clone()),
        ..Desktop::none()
    };
    (desktop, fake)
}

fn upgrading() -> Message {
    Message::Link(LinkEvent::Event(Box::new(Event::Upgrading {
        version: "0.2.0".to_owned(),
    })))
}

fn args(words: &[&str]) -> Vec<String> {
    words.iter().map(|w| (*w).to_owned()).collect()
}

#[tokio::test]
async fn upgrading_saves_the_draft_then_relaunches_on_the_same_place() {
    let bench = Bench::new();
    let (desktop, relaunch) = relaunching();
    let (mut window, fake, _link, names) = world(&bench, desktop).await;
    let mut pump = Pump::new();
    // A conversation open, and a new message being written.
    let message = mail(&names, "inbox-01-");
    let conversation = conversation_of(&window, message).await;
    pump.send(
        &mut window,
        Message::Reveal(
            id("travail"),
            Some(Opened {
                conversation,
                message,
                named: false,
            }),
        ),
    );
    pump.settle(&mut window, SETTLE).await;
    pump.send(
        &mut window,
        Message::Composer(Msg::Open(Open::new(id("travail")))),
    );
    pump.settle(&mut window, SETTLE).await;
    pump.send(
        &mut window,
        Message::Composer(Msg::Edit(iced::widget::text_editor::Action::Edit(
            iced::widget::text_editor::Edit::Insert('B'),
        ))),
    );
    let before = fake.drafts().len();

    pump.send(&mut window, upgrading());
    pump.settle(&mut window, SETTLE).await;
    let after: Vec<Request> = fake.drafts()[before..]
        .iter()
        .map(|(_, r)| r.clone())
        .collect();
    match &after[..] {
        [
            Request::Draft(DraftRequest::DraftSave { fields, .. }),
            Request::Draft(DraftRequest::DraftClose { .. }),
        ] => assert_eq!(fields.text, "B"),
        other => panic!("before the relaunch: {other:?}"),
    }
    assert_eq!(
        relaunch.asked(),
        [Relaunched {
            args: args(&[
                "--account",
                "travail",
                "--place",
                "inbox",
                "--conversation",
                &conversation.to_string(),
                "--draft",
                "1",
                "--size",
                "1280x800",
            ]),
            token: None,
        }]
    );
    // Told again meanwhile: asked once.
    pump.send(&mut window, upgrading());
    pump.settle(&mut window, SETTLE).await;
    assert_eq!(relaunch.asked().len(), 1);
}

#[tokio::test]
async fn a_sheet_open_holds_the_relaunch_until_it_closes() {
    let bench = Bench::new();
    let (desktop, relaunch) = relaunching();
    let (mut window, _fake, _link, _) = world(&bench, desktop).await;
    let mut pump = Pump::new();
    pump.send(&mut window, Message::Settings(id("travail")));
    pump.settle(&mut window, SETTLE).await;
    assert!(window.sheets().is_open());
    pump.send(&mut window, upgrading());
    pump.settle(&mut window, SETTLE).await;
    assert_eq!(relaunch.asked(), [], "relaunched under its sheet");

    pump.send(&mut window, Message::Sheet(sheets::Msg::Close));
    pump.settle(&mut window, SETTLE).await;
    assert_eq!(
        relaunch.asked(),
        [Relaunched {
            args: args(&[
                "--account",
                "travail",
                "--place",
                "inbox",
                "--size",
                "1280x800"
            ]),
            token: None,
        }]
    );
}

#[tokio::test]
async fn another_protocol_relaunches_at_once_under_a_sheet() {
    let bench = Bench::new();
    let (desktop, relaunch) = relaunching();
    let (mut window, _fake, _link, _) = world(&bench, desktop).await;
    let mut pump = Pump::new();
    pump.send(&mut window, Message::Settings(id("travail")));
    pump.send(&mut window, upgrading());
    pump.settle(&mut window, SETTLE).await;
    assert_eq!(relaunch.asked(), []);
    // The new background process speaks another protocol.
    pump.send(
        &mut window,
        Message::Link(LinkEvent::Refused(Problem::protocol())),
    );
    pump.settle(&mut window, SETTLE).await;
    assert_eq!(relaunch.asked().len(), 1);
}

/// The connection the window holds, as the background process of
/// `version` would welcome it.
fn welcome_of(window: &Window, version: &str) -> Message {
    let Link::Up(connection) = window.link() else {
        panic!("not linked");
    };
    let mut connection = connection.clone();
    connection.welcome.version = version.to_owned();
    Message::Link(LinkEvent::Connected(connection))
}

#[tokio::test]
async fn a_window_that_missed_upgrading_relaunches_on_its_program_s_version() {
    let bench = Bench::new();
    let (desktop, relaunch) = relaunching();
    let (mut window, _fake, _link, _) = world(&bench, desktop).await;
    let mut pump = Pump::new();
    relaunch.on_disk("0.2.0");
    // Another build's background process: nothing changes.
    let other = welcome_of(&window, "0.1.9+elsewhere");
    pump.send(&mut window, other);
    pump.settle(&mut window, SETTLE).await;
    assert_eq!(relaunch.asked(), []);
    // The version its own program on disk now says: it relaunches.
    let upgraded = welcome_of(&window, "0.2.0");
    pump.send(&mut window, upgraded);
    pump.settle(&mut window, SETTLE).await;
    assert_eq!(relaunch.asked().len(), 1, "{:?}", relaunch.asked());
}
