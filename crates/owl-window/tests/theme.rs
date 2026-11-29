//! Light or dark, and the account's colour (window-reading.md, section 3):
//! the window follows a fake Settings portal on the bench's bus, live, and
//! dark without one; its accent follows the account's colour as the
//! background process sends it.

use iced::futures::StreamExt;
use iced::futures::channel::mpsc;
use owl_bench::{ColorScheme, FakePortal, Sandbox};
use owl_config::Paths;
use owl_window::link::{Daemon, LinkEvent};
use owl_window::portal::{self, Setting};
use owl_window::theme::{self, Scheme};
use owl_window::{Boot, Message, Window};
use owl_words::Lang;

use crate::common::{WAIT, accounts, id};

fn window(sandbox: &Sandbox) -> Window {
    let boot = Boot {
        lang: Lang::French,
        paths: Paths::from_lookup(|name| sandbox.var(name)).unwrap(),
        daemon: Daemon {
            program: "/nonexistent/hocus-owl-daemon".into(),
            env: Some(Vec::new()),
        },
        account: None,
        conversation: None,
        activation_token: None,
        session_bus: None,
        desktop: owl_window::desktop::Desktop::none(),
        clock: owl_window::clock::Clock::System,
        restart: Default::default(),
    };
    Window::new(boot).0
}

/// The next scheme the portal's follower says, past what it says of
/// motion (`motion::`'s).
async fn next(settings: &mut mpsc::Receiver<Setting>) -> Scheme {
    loop {
        let setting = tokio::time::timeout(WAIT, settings.next())
            .await
            .expect("no scheme in time")
            .expect("the portal's follower ended");
        if let Setting::Scheme(scheme) = setting {
            return scheme;
        }
    }
}

#[tokio::test]
async fn the_scheme_follows_the_settings_portal() {
    let sandbox = Sandbox::new();
    let bus = sandbox.bus();
    let fake = FakePortal::start(&bus, ColorScheme::Light);
    let connection = owl_bench::connect(bus.address()).await.unwrap();
    let (tx, mut schemes) = mpsc::channel(4);
    let follower = tokio::spawn(portal::follow(connection, tx));

    let mut window = window(&sandbox);
    // Dark until the portal says otherwise.
    assert_eq!(window.scheme(), Scheme::Dark);
    let _ = window.update(Message::Scheme(next(&mut schemes).await));
    assert_eq!(window.scheme(), Scheme::Light);
    assert_eq!(*window.look().t, theme::LIGHT);

    fake.set(ColorScheme::Dark);
    let _ = window.update(Message::Scheme(next(&mut schemes).await));
    assert_eq!(*window.look().t, theme::DARK);

    // No preference: the desktop's default look, light.
    fake.set(ColorScheme::NoPreference);
    let _ = window.update(Message::Scheme(next(&mut schemes).await));
    assert_eq!(window.scheme(), Scheme::Light);
    follower.abort();
}

#[tokio::test]
async fn without_a_portal_the_window_is_dark() {
    // A bus with no portal on it.
    let sandbox = Sandbox::new();
    let bus = sandbox.bus();
    let connection = owl_bench::connect(bus.address()).await.unwrap();
    let (tx, mut schemes) = mpsc::channel(4);
    let follower = tokio::spawn(portal::follow(connection, tx));
    assert_eq!(next(&mut schemes).await, Scheme::Dark);
    follower.abort();
    // No bus at all.
    let (tx, mut schemes) = mpsc::channel(4);
    portal::run(None, tx).await;
    assert_eq!(next(&mut schemes).await, Scheme::Dark);
}

#[tokio::test]
async fn the_accent_follows_the_account_s_colour() {
    let sandbox = Sandbox::new();
    let mut window = window(&sandbox);
    // No account: the mockup's grey.
    assert_eq!(window.look().accent, theme::Accent::none(Scheme::Dark));

    let _ = window.update(Message::Link(LinkEvent::Event(Box::new(accounts(
        "#8FB3FF",
    )))));
    assert_eq!(window.current(), Some(&id("travail")));
    let blue = theme::parse("#8FB3FF").unwrap();
    assert_eq!(window.look().accent.acc, blue);

    // Its colour changed in its settings: the window follows at once.
    let _ = window.update(Message::Link(LinkEvent::Event(Box::new(accounts(
        "#3FB8AF",
    )))));
    let teal = theme::parse("#3FB8AF").unwrap();
    assert_eq!(window.look().accent.acc, teal);
    // In light, its text is darkened to read; in dark, it reads as it is.
    let _ = window.update(Message::Scheme(Scheme::Light));
    let accent = window.look().accent;
    assert_ne!(accent.text, teal);
    assert!(accent.text.relative_contrast(theme::LIGHT.win) >= theme::READABLE);
}
