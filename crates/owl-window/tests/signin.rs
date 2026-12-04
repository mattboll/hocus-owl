//! A sign-in that expired, from its notification (daily-use.md, section
//! 4.6; #141): `show` with the sheet, or `--sheet reconnect` at start,
//! opens the account's reconnecting sheet over it.

use owl_link::{Event, ShowSheet};
use owl_window::desktop::Desktop;
use owl_window::link::LinkEvent;
use owl_window::{Boot, Message, Restart, Window};
use owl_words::Lang;

use crate::common::{Bench, accounts, id, linked, run, up_to_date, world_boot};

const TRAVAIL: &str = "alex.martin@ondine.example";

#[tokio::test]
async fn show_with_the_sheet_opens_it_on_that_account() {
    let bench = Bench::new();
    bench.configure_world();
    bench.seed_world("travail", TRAVAIL);
    let (mut window, _fake, _link) =
        linked(&bench, Desktop::none(), vec![(id("travail"), up_to_date())]).await;
    assert!(window.sheets().reconnect().is_none());
    let task = window.update(Message::Link(LinkEvent::Event(Box::new(Event::Show {
        account: Some(id("travail")),
        conversation: None,
        message: None,
        activation_token: None,
        sheet: Some(ShowSheet::Reconnect),
        place: None,
        outbox: None,
        mailto: None,
    }))));
    run(&mut window, task).await;
    assert_eq!(window.current(), Some(&id("travail")));
    assert!(
        window.sheets().reconnect().is_some(),
        "no reconnecting sheet"
    );
}

#[tokio::test]
async fn started_with_the_sheet_the_window_opens_it() {
    let bench = Bench::new();
    bench.configure_world();
    bench.seed_world("travail", TRAVAIL);
    let boot = Boot {
        restart: Restart {
            sheet: Some(ShowSheet::Reconnect),
            ..Restart::default()
        },
        ..world_boot(&bench, "travail", Lang::French, Desktop::none())
    };
    let (mut window, _) = Window::new(boot);
    assert!(window.sheets().reconnect().is_none());
    let task = window.update(Message::Link(LinkEvent::Event(Box::new(accounts(
        "#8FB3FF",
    )))));
    run(&mut window, task).await;
    assert!(
        window.sheets().reconnect().is_some(),
        "no reconnecting sheet"
    );
}
