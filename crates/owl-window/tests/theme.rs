//! Light or dark, and the account's colour (window-reading.md, section 3):
//! the window is as the user chose in "Apparence", the choice kept by
//! the background process and told to the reader; with "Comme le bureau"
//! it follows a fake Settings portal on the bench's bus, live, and is
//! light when the desktop says neither; its accent follows the account's
//! colour as the background process sends it.

use iced::advanced::image::Handle;
use iced::futures::StreamExt;
use iced::futures::channel::mpsc;
use owl_bench::{ColorScheme, FakePortal, Sandbox};
use owl_config::{Appearance, Paths};
use owl_link::Event;
use owl_types::LocalId;
use owl_window::desktop::Desktop;
use owl_window::link::{Daemon, LinkEvent};
use owl_window::portal::{self, Setting};
use owl_window::reader::Body;
use owl_window::theme::{self, Scheme};
use owl_window::{Boot, Message, Window};
use owl_words::{Lang, settings as words};

use crate::common::{WAIT, accounts, id, world_boot};
use crate::driven::Driven;
use crate::reader::{Scene, mail_of, scene};

const FR: Lang = Lang::French;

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

/// The accounts as the daemon tells them, "Apparence" being `appearance`.
fn told(appearance: Appearance) -> Message {
    let Event::Accounts(mut answer) = accounts("#8FB3FF") else {
        unreachable!("`accounts` is the accounts' event");
    };
    answer.appearance = Some(appearance);
    Message::Link(LinkEvent::Event(Box::new(Event::Accounts(answer))))
}

#[tokio::test]
async fn the_scheme_follows_the_settings_portal() {
    let sandbox = Sandbox::new();
    let bus = sandbox.bus();
    let fake = FakePortal::start(&bus, ColorScheme::Dark);
    let connection = owl_bench::connect(bus.address()).await.unwrap();
    let (tx, mut schemes) = mpsc::channel(4);
    let follower = tokio::spawn(portal::follow(connection, tx));

    let mut window = window(&sandbox);
    // Light until the portal says otherwise.
    assert_eq!(window.scheme(), Scheme::Light);
    let _ = window.update(Message::Scheme(next(&mut schemes).await));
    assert_eq!(window.scheme(), Scheme::Dark);
    assert_eq!(*window.look().t, theme::DARK);

    fake.set(ColorScheme::Light);
    let _ = window.update(Message::Scheme(next(&mut schemes).await));
    assert_eq!(*window.look().t, theme::LIGHT);

    // "Comme le bureau", said by the daemon: the same, live.
    let _ = window.update(told(Appearance::Desktop));
    fake.set(ColorScheme::Dark);
    let _ = window.update(Message::Scheme(next(&mut schemes).await));
    assert_eq!(window.scheme(), Scheme::Dark);
    follower.abort();
}

/// One fallback (#247): a desktop that says neither light nor dark is
/// light, whether its portal has no preference, there is no portal on the
/// bus, or no bus.
#[tokio::test]
async fn a_desktop_that_says_neither_is_light() {
    // A portal with no preference, from the start and after a change.
    let sandbox = Sandbox::new();
    let bus = sandbox.bus();
    let fake = FakePortal::start(&bus, ColorScheme::NoPreference);
    let connection = owl_bench::connect(bus.address()).await.unwrap();
    let (tx, mut schemes) = mpsc::channel(4);
    let follower = tokio::spawn(portal::follow(connection, tx));
    assert_eq!(next(&mut schemes).await, Scheme::Light);
    fake.set(ColorScheme::Dark);
    assert_eq!(next(&mut schemes).await, Scheme::Dark);
    fake.set(ColorScheme::NoPreference);
    assert_eq!(next(&mut schemes).await, Scheme::Light);
    follower.abort();
    drop(fake);

    // A bus with no portal on it.
    let sandbox = Sandbox::new();
    let bus = sandbox.bus();
    let connection = owl_bench::connect(bus.address()).await.unwrap();
    let (tx, mut schemes) = mpsc::channel(4);
    let follower = tokio::spawn(portal::follow(connection, tx));
    assert_eq!(next(&mut schemes).await, Scheme::Light);
    follower.abort();
    // No bus at all.
    let (tx, mut schemes) = mpsc::channel(4);
    portal::run(None, tx).await;
    assert_eq!(next(&mut schemes).await, Scheme::Light);
    // And the window before any of them answers.
    assert_eq!(window(&sandbox).scheme(), Scheme::Light);
}

/// "Clair" and "Sombre" win over the desktop, whatever it says and
/// whenever it says it; "Comme le bureau" gives the window back to it at
/// once.
#[tokio::test]
async fn the_window_s_own_choice_wins_over_the_desktop() {
    let sandbox = Sandbox::new();
    let mut window = window(&sandbox);
    assert_eq!(window.appearance(), Appearance::Desktop);

    // Dark on a light desktop.
    let _ = window.update(Message::Scheme(Scheme::Light));
    let _ = window.update(told(Appearance::Dark));
    assert_eq!(window.scheme(), Scheme::Dark);
    assert_eq!(*window.look().t, theme::DARK);
    // The desktop goes dark, then light again: nothing follows.
    for desktop in [Scheme::Dark, Scheme::Light] {
        let _ = window.update(Message::Scheme(desktop));
        assert_eq!(window.scheme(), Scheme::Dark);
    }

    // Light on a dark desktop.
    let _ = window.update(Message::Scheme(Scheme::Dark));
    let _ = window.update(told(Appearance::Light));
    assert_eq!(window.scheme(), Scheme::Light);
    assert_eq!(*window.look().t, theme::LIGHT);

    // "Comme le bureau": the desktop's, dark, at once; then live.
    let _ = window.update(told(Appearance::Desktop));
    assert_eq!(window.scheme(), Scheme::Dark);
    let _ = window.update(Message::Scheme(Scheme::Light));
    assert_eq!(window.scheme(), Scheme::Light);

    // A background process that does not say it: as the desktop.
    let _ = window.update(told(Appearance::Dark));
    let _ = window.update(Message::Link(LinkEvent::Event(Box::new(accounts(
        "#8FB3FF",
    )))));
    assert_eq!(window.appearance(), Appearance::Desktop);
    assert_eq!(window.scheme(), Scheme::Light);
}

/// The pixels the reader drew at the top of `message`, and the page they
/// are of: drawn anew each time the scheme changes.
fn page(window: &Window, message: LocalId) -> Option<(u64, Vec<u8>)> {
    let Body::Read { doc: Some(doc), .. } = &mail_of(window, message)?.body else {
        return None;
    };
    match &doc.tiles.values().next()?.handle {
        Handle::Rgba { pixels, .. } => Some((doc.id, pixels.to_vec())),
        _ => None,
    }
}

/// `message`'s page once the reader drew it again after `before`.
async fn drawn_again(w: &mut Driven, message: LocalId, before: u64) -> (u64, Vec<u8>) {
    w.until("the mail drawn again", move |w| {
        page(w, message).is_some_and(|(doc, _)| doc != before)
    })
    .await;
    page(&w.window, message).unwrap()
}

/// "Apparence" in the settings' "Tous les comptes" (#247, S55), against
/// the bench's background process and the reader: each choice is asked of
/// the daemon, which writes it; the window and the mail the reader draws
/// follow at once; with "Comme le bureau" both follow the desktop again;
/// the next start reads the choice in the configuration.
#[tokio::test]
async fn each_appearance_is_kept_and_reaches_the_window_and_the_reader() {
    let mut s = scene(true).await;
    let message = s.mail("inbox-01-lenoir.eml");
    s.open("inbox-01-lenoir.eml").await;
    let w = &mut s.w;
    w.until("the mail drawn", move |w| page(w, message).is_some())
        .await;
    // A desktop that says nothing: light.
    assert_eq!(w.window.scheme(), Scheme::Light);
    let (first, light) = page(&w.window, message).unwrap();

    w.update(Message::Settings(id("travail")));
    w.until("the settings sheet", |w| w.sheets().settings().is_some())
        .await;
    for words in [words::APPEARANCE, words::AS_DESKTOP, words::LIGHT] {
        assert!(w.shows(words.get(FR)), "{}", words.get(FR));
    }

    // "Sombre", on a light desktop.
    w.click(words::DARK.get(FR));
    w.until("the window dark", |w| w.scheme() == Scheme::Dark)
        .await;
    assert_eq!(w.window.appearance(), Appearance::Dark);
    assert_eq!(*w.window.look().t, theme::DARK);
    assert!(s.bench.config().contains("appearance = \"dark\""));
    let (second, dark) = drawn_again(w, message, first).await;
    assert_ne!(dark, light, "the mail drawn dark");

    // The desktop goes dark; "Clair" on it.
    w.update(Message::Scheme(Scheme::Dark));
    w.click(words::LIGHT.get(FR));
    w.until("the window light", |w| w.scheme() == Scheme::Light)
        .await;
    assert!(s.bench.config().contains("appearance = \"light\""));
    let (third, drawn) = drawn_again(w, message, second).await;
    assert!(drawn == light, "the mail drawn light again");

    // "Comme le bureau": dark, as the desktop now is.
    w.click(words::AS_DESKTOP.get(FR));
    w.until("the window as the desktop", |w| {
        w.appearance() == Appearance::Desktop
    })
    .await;
    assert_eq!(w.window.scheme(), Scheme::Dark);
    assert!(s.bench.config().contains("appearance = \"desktop\""));
    let (fourth, drawn) = drawn_again(w, message, third).await;
    assert!(drawn == dark, "the mail drawn dark again");
    // And it follows the desktop live.
    w.update(Message::Scheme(Scheme::Light));
    assert_eq!(w.window.scheme(), Scheme::Light);
    let (_, drawn) = drawn_again(w, message, fourth).await;
    assert!(drawn == light, "the mail follows the desktop");

    // "Sombre" kept: another window, after the background process started
    // again, is dark on its light desktop as soon as it is linked.
    w.click(words::DARK.get(FR));
    w.until("the window dark", |w| w.scheme() == Scheme::Dark)
        .await;
    let Scene { mut bench, w, .. } = s;
    drop(w);
    let _daemon = bench.start_daemon().await;
    let boot = world_boot(&bench, "travail", FR, Desktop::none());
    let mut again = Driven::boot(&bench, Some(&bench.paths.socket()), boot);
    assert_eq!(again.window.scheme(), Scheme::Light);
    again
        .until("the choice read again", |w| {
            w.appearance() == Appearance::Dark
        })
        .await;
    assert_eq!(again.window.scheme(), Scheme::Dark);
}

#[tokio::test]
async fn the_accent_follows_the_account_s_colour() {
    let sandbox = Sandbox::new();
    let mut window = window(&sandbox);
    let _ = window.update(Message::Scheme(Scheme::Dark));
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
