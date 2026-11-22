//! The tray icon (window-reading.md, section 11) on the bench's private
//! bus: a fake StatusNotifierWatcher sees the item, and again after it
//! restarts; the dot and the tooltip per presence, after commits; a click
//! shows the window.

use std::fs;
use std::os::unix::fs::PermissionsExt;
use std::time::{Duration, Instant};

use owl_bench::PrivateBus;
use owl_link::Event;
use owl_types::{Gesture, GestureKind, LocalId, Origin};
use tokio::sync::mpsc;
use tokio::time::timeout;
use zbus::proxy::CacheProperties;

use crate::common::{Bench, WAIT, id};

const WATCHER: &str = "org.kde.StatusNotifierWatcher";

/// What a desktop's shell serves: it records each item registered.
struct FakeWatcher(mpsc::UnboundedSender<String>);

#[zbus::interface(name = "org.kde.StatusNotifierWatcher")]
impl FakeWatcher {
    fn register_status_notifier_item(&self, service: &str) {
        let _ = self.0.send(service.to_owned());
    }

    fn register_status_notifier_host(&self, _service: &str) {}

    #[zbus(property)]
    fn is_status_notifier_host_registered(&self) -> bool {
        true
    }

    #[zbus(property)]
    fn protocol_version(&self) -> i32 {
        0
    }
}

/// A watcher on the bench's bus, owning the watcher's name.
struct Watcher {
    connection: zbus::Connection,
    registered: mpsc::UnboundedReceiver<String>,
}

impl Watcher {
    async fn start(bus: &PrivateBus<'_>) -> Watcher {
        let (tx, registered) = mpsc::unbounded_channel();
        let connection = bus.connection().await;
        connection
            .object_server()
            .at("/StatusNotifierWatcher", FakeWatcher(tx))
            .await
            .unwrap();
        connection.request_name(WATCHER).await.unwrap();
        Watcher {
            connection,
            registered,
        }
    }

    /// The next item registered: its bus name.
    async fn next(&mut self) -> String {
        timeout(WAIT, self.registered.recv())
            .await
            .expect("no item registered within 10 s")
            .expect("the watcher ended")
    }

    /// The shell stops: the name has no owner, as when its process ends.
    async fn stop(self) {
        self.connection.release_name(WATCHER).await.unwrap();
    }
}

#[zbus::proxy(
    interface = "org.kde.StatusNotifierItem",
    default_path = "/StatusNotifierItem"
)]
trait Item {
    #[zbus(property)]
    fn id(&self) -> zbus::Result<String>;
    #[zbus(property)]
    fn status(&self) -> zbus::Result<String>;
    #[zbus(property)]
    fn icon_pixmap(&self) -> zbus::Result<Vec<(i32, i32, Vec<u8>)>>;
    #[zbus(property)]
    fn tool_tip(&self) -> zbus::Result<(String, Vec<(i32, i32, Vec<u8>)>, String, String)>;
    fn activate(&self, x: i32, y: i32) -> zbus::Result<()>;
}

/// The item a watcher saw, read as a host reads it: never cached.
async fn item<'c>(connection: &'c zbus::Connection, name: &str) -> ItemProxy<'c> {
    ItemProxy::builder(connection)
        .destination(name.to_owned())
        .cache_properties(CacheProperties::No)
        .build()
        .await
        .unwrap()
}

/// The dot on the 48-pixel owl, by the colour at its centre.
async fn dot(item: &ItemProxy<'_>) -> &'static str {
    let pixmaps = item.icon_pixmap().await.unwrap();
    let (side, _, argb) = pixmaps
        .iter()
        .find(|(w, h, _)| (*w, *h) == (48, 48))
        .expect("a 48-pixel owl");
    // The dot's centre: 4.4 units from the top and the right of 24.
    let (x, y) = (39, 8);
    let at = ((y * side + x) * 4) as usize;
    match argb[at..at + 4] {
        [255, 0x8F, 0xB3, 0xFF] => "blue",
        [255, 0xEF, 0x5B, 0x5B] => "red",
        _ => "none",
    }
}

/// The dot, the status and the tooltip's text, once they are `want`.
async fn shows(item: &ItemProxy<'_>, want: (&str, &str, &str)) {
    let deadline = Instant::now() + WAIT;
    loop {
        let status = item.status().await.unwrap();
        let (_, _, title, text) = item.tool_tip().await.unwrap();
        assert_eq!(title, "hocus-owl");
        let now = (dot(item).await, status.as_str(), text.as_str());
        if now == want {
            return;
        }
        assert!(
            Instant::now() < deadline,
            "the icon shows {now:?}, not {want:?}"
        );
        tokio::time::sleep(Duration::from_millis(50)).await;
    }
}

fn gesture(kind: GestureKind, messages: &[i64]) -> Gesture {
    Gesture {
        kind,
        messages: messages.iter().copied().map(LocalId).collect(),
    }
}

#[tokio::test(flavor = "current_thread")]
async fn the_watcher_sees_the_item_and_again_after_it_restarts() {
    let bench = Bench::new();
    bench.configure(&[crate::common::account("travail", "Travail")]);
    let bus = bench.sandbox.bus();
    let mut watcher = Watcher::start(&bus).await;
    let daemon = bench
        .start_with(&[("DBUS_SESSION_BUS_ADDRESS", bus.address())])
        .await;
    let name = watcher.next().await;
    assert_eq!(
        name,
        format!("org.kde.StatusNotifierItem-{}-1", daemon.pid())
    );
    let connection = bus.connection().await;
    assert_eq!(
        item(&connection, &name).await.id().await.unwrap(),
        "hocus-owl"
    );

    // The shell restarts: the new one is told too, and again.
    watcher.stop().await;
    for _ in 0..2 {
        let mut again = Watcher::start(&bus).await;
        assert_eq!(again.next().await, name);
        again.stop().await;
    }
}

#[tokio::test(flavor = "current_thread")]
async fn only_notifying_inboxes_make_the_dot_said_line_by_line() {
    let bench = Bench::new();
    bench.write_config(
        "version = 1\n\
         [[account]]\nid = \"travail\"\nname = \"Travail\"\naddress = \"travail@example.com\"\n\
         [[account]]\nid = \"leo\"\nname = \"Léo\"\naddress = \"leo@example.com\"\npresence = \"window\"\n\
         [[account]]\nid = \"archives\"\nname = \"Archives\"\naddress = \"archives@example.com\"\npresence = \"on-demand\"\n\
         [[account]]\nid = \"perso\"\nname = \"Perso\"\naddress = \"perso@example.com\"\n",
    );
    // Unread mail in every inbox but Perso's, each in its conversation.
    bench.seed("travail", 2);
    bench.seed("leo", 3);
    bench.seed("archives", 4);
    let bus = bench.sandbox.bus();
    let mut watcher = Watcher::start(&bus).await;
    let daemon = bench
        .start_with(&[
            ("DBUS_SESSION_BUS_ADDRESS", bus.address()),
            ("LANG", "fr_FR.UTF-8"),
        ])
        .await;
    let connection = bus.connection().await;
    let item = item(&connection, &watcher.next().await).await;
    shows(
        &item,
        (
            "blue",
            "Active",
            "Travail\u{202F}: 2 non lus\nPerso\u{202F}: tout est lu",
        ),
    )
    .await;

    // Read here, not yet on the server: the dot goes after the commit,
    // whatever Léo's (window only) and Archives' (on demand) say.
    let client = daemon.connect(Origin::Cli, None).await;
    client
        .gesture(id("travail"), gesture(GestureKind::MarkRead, &[1, 2]))
        .await
        .unwrap();
    shows(
        &item,
        (
            "none",
            "Active",
            "Travail\u{202F}: tout est lu\nPerso\u{202F}: tout est lu",
        ),
    )
    .await;
    client
        .gesture(id("travail"), gesture(GestureKind::MarkUnread, &[2]))
        .await
        .unwrap();
    shows(
        &item,
        (
            "blue",
            "Active",
            "Travail\u{202F}: 1 non lu\nPerso\u{202F}: tout est lu",
        ),
    )
    .await;
}

#[tokio::test(flavor = "current_thread")]
async fn a_click_starts_the_window_or_tells_the_one_connected() {
    let bench = Bench::new();
    bench.configure(&[crate::common::account("travail", "Travail")]);
    // The test's window: it says it was started, and how.
    let program = bench.sandbox.root().join("window");
    fs::write(
        &program,
        "#!/bin/sh\necho \"started $*\" >> \"$HOME/window.log\"\n",
    )
    .unwrap();
    fs::set_permissions(&program, fs::Permissions::from_mode(0o700)).unwrap();
    let log = bench.sandbox.home().join("window.log");
    let bus = bench.sandbox.bus();
    let mut watcher = Watcher::start(&bus).await;
    let daemon = bench
        .start_with(&[
            ("DBUS_SESSION_BUS_ADDRESS", bus.address()),
            ("OWL_TEST_WINDOW", program.to_str().unwrap()),
        ])
        .await;
    let connection = bus.connection().await;
    let item = item(&connection, &watcher.next().await).await;

    item.activate(0, 0).await.unwrap();
    let deadline = Instant::now() + WAIT;
    while fs::read_to_string(&log).unwrap_or_default().is_empty() {
        assert!(Instant::now() < deadline, "the window was not started");
        tokio::time::sleep(Duration::from_millis(20)).await;
    }
    assert_eq!(fs::read_to_string(&log).unwrap(), "started \n");

    // A window connected is told, and none is started.
    let window = daemon.connect(Origin::Window, None).await;
    item.activate(0, 0).await.unwrap();
    let event = timeout(WAIT, window.next_event()).await.unwrap();
    assert_eq!(event, Some(Event::Show { account: None }));
    assert_eq!(fs::read_to_string(&log).unwrap(), "started \n");
}
