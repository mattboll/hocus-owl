//! The tray icon (window-reading.md, section 11) on the bench's private
//! bus: a fake StatusNotifierWatcher sees the item, and again after it
//! restarts; the dot and the tooltip per presence, after commits; a click
//! starts the window, brings it to the front with the host's token, or
//! closes it when it is in front.

use std::fs;
use std::os::unix::fs::PermissionsExt;
use std::path::{Path, PathBuf};
use std::time::{Duration, Instant};

use owl_bench::PrivateBus;
use owl_link::Event;
use owl_types::{Gesture, GestureKind, LocalId, Origin};
use tokio::sync::mpsc;
use tokio::time::timeout;
use zbus::proxy::CacheProperties;

use crate::common::{Bench, Seeder, WAIT, crlf, id};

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
    fn secondary_activate(&self, x: i32, y: i32) -> zbus::Result<()>;
    fn provide_xdg_activation_token(&self, token: &str) -> zbus::Result<()>;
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
    Gesture::on_messages(kind, messages.iter().copied().map(LocalId).collect())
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
    // Travail's seeded mail is to travail@example.com, not the account's
    // own address: unread, never important.
    bench.write_config(
        "version = 1\n\
         [[account]]\nid = \"travail\"\nname = \"Travail\"\naddress = \"travail@owl.example\"\n\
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

/// The test's window: a script that says it was started, and how; and
/// the file it writes.
pub(crate) fn window_program(bench: &Bench) -> (PathBuf, PathBuf) {
    let program = bench.sandbox.root().join("window");
    fs::write(
        &program,
        "#!/bin/sh\necho \"started $*${XDG_ACTIVATION_TOKEN:+ token $XDG_ACTIVATION_TOKEN}\" >> \"$HOME/window.log\"\n",
    )
    .unwrap();
    fs::set_permissions(&program, fs::Permissions::from_mode(0o700)).unwrap();
    (program, bench.sandbox.home().join("window.log"))
}

/// What the test's window wrote, once it wrote something.
pub(crate) async fn started(log: &Path) -> String {
    let deadline = Instant::now() + WAIT;
    loop {
        let said = fs::read_to_string(log).unwrap_or_default();
        if !said.is_empty() {
            return said;
        }
        assert!(Instant::now() < deadline, "the window was not started");
        tokio::time::sleep(Duration::from_millis(20)).await;
    }
}

#[tokio::test(flavor = "current_thread")]
async fn a_click_starts_the_window_or_tells_the_one_connected() {
    let bench = Bench::new();
    bench.configure(&[crate::common::account("travail", "Travail")]);
    let (program, log) = window_program(&bench);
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
    assert_eq!(started(&log).await, "started \n");

    // A window connected is told, and none is started.
    let window = daemon.connect(Origin::Window, None).await;
    item.activate(0, 0).await.unwrap();
    let event = timeout(WAIT, window.next_event()).await.unwrap();
    assert_eq!(
        event,
        Some(Event::Show {
            account: None,
            conversation: None,
            activation_token: None,
            sheet: None,
            place: None,
            outbox: None,
            mailto: None,
        })
    );
    assert_eq!(fs::read_to_string(&log).unwrap(), "started \n");
}

/// The event a click told the window, within [`WAIT`].
async fn told(window: &owl_link::Client) -> Event {
    timeout(WAIT, window.next_event())
        .await
        .expect("no event within 10 s")
        .expect("the link ended")
}

const SHOW: Event = Event::Show {
    account: None,
    conversation: None,
    activation_token: None,
    sheet: None,
    place: None,
    outbox: None,
    mailto: None,
};

/// #133: a click closes the window in front, brings back one behind,
/// starts one when none is connected; a window that lost the focus just
/// before the click (the panel took it) is still in front.
#[tokio::test(flavor = "current_thread")]
async fn a_click_closes_the_window_in_front_and_brings_back_one_behind() {
    let bench = Bench::new();
    bench.configure(&[crate::common::account("travail", "Travail")]);
    let (program, log) = window_program(&bench);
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
    let window = daemon.connect(Origin::Window, None).await;

    // Behind other windows: brought to the front.
    window
        .window_state(false, Some(id("travail")))
        .await
        .unwrap();
    item.activate(0, 0).await.unwrap();
    assert_eq!(told(&window).await, SHOW);

    // In front: closed.
    window
        .window_state(true, Some(id("travail")))
        .await
        .unwrap();
    item.activate(0, 0).await.unwrap();
    assert_eq!(told(&window).await, Event::Close);

    // The panel took the focus as it was pressed, just before the click.
    window
        .window_state(false, Some(id("travail")))
        .await
        .unwrap();
    item.activate(0, 0).await.unwrap();
    assert_eq!(told(&window).await, Event::Close);

    // Gone to another window a while ago: brought back. The grace counts
    // from the daemon's reading of the state, before its answer.
    tokio::time::sleep(Duration::from_millis(1_100)).await;
    item.activate(0, 0).await.unwrap();
    assert_eq!(told(&window).await, SHOW);
    // The account shown changed meanwhile, still behind: brought back.
    window.window_state(false, None).await.unwrap();
    item.activate(0, 0).await.unwrap();
    assert_eq!(told(&window).await, SHOW);
    // One event a click, and no window started.
    assert!(
        timeout(Duration::from_millis(200), window.next_event())
            .await
            .is_err()
    );
    assert!(!log.exists(), "no window started");

    // Closed: started again.
    drop(window);
    let deadline = Instant::now() + WAIT;
    while !log.exists() {
        assert!(Instant::now() < deadline, "the window was not started");
        item.activate(0, 0).await.unwrap();
        tokio::time::sleep(Duration::from_millis(50)).await;
    }
    assert!(started(&log).await.starts_with("started \n"));
}

/// The host's token for the click (`ProvideXdgActivationToken`) goes to
/// the window with it, once: in `show`, or in the started window's
/// `XDG_ACTIVATION_TOKEN`; one given before another gesture is dropped.
#[tokio::test(flavor = "current_thread")]
async fn the_host_s_token_goes_with_the_click() {
    let bench = Bench::new();
    bench.configure(&[crate::common::account("travail", "Travail")]);
    let (program, log) = window_program(&bench);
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

    item.provide_xdg_activation_token("panel-1").await.unwrap();
    item.activate(0, 0).await.unwrap();
    assert_eq!(started(&log).await, "started  token panel-1\n");

    let window = daemon.connect(Origin::Window, None).await;
    item.provide_xdg_activation_token("panel-2").await.unwrap();
    item.activate(0, 0).await.unwrap();
    assert_eq!(
        told(&window).await,
        Event::Show {
            account: None,
            conversation: None,
            activation_token: Some("panel-2".to_owned()),
            sheet: None,
            place: None,
            outbox: None,
            mailto: None,
        }
    );
    // Spent: the next click without one has none.
    item.activate(0, 0).await.unwrap();
    assert_eq!(told(&window).await, SHOW);
    // Given before a middle click, not the next click's.
    item.provide_xdg_activation_token("panel-3").await.unwrap();
    item.secondary_activate(0, 0).await.unwrap();
    item.activate(0, 0).await.unwrap();
    assert_eq!(told(&window).await, SHOW);
}

#[tokio::test(flavor = "current_thread")]
async fn a_person_writing_directly_makes_it_red_and_a_click_opens_their_account() {
    let bench = Bench::new();
    // The address the seeded mail's facts were worked out for.
    bench.write_config(
        "version = 1\n\
         [[account]]\nid = \"perso\"\nname = \"Perso\"\naddress = \"perso@example.com\"\n\
         [[account]]\nid = \"travail\"\nname = \"Travail\"\naddress = \"owl@owl.example\"\n",
    );
    let mut seeder = Seeder::open(&bench, "travail");
    // Two newsletters of one list, unread: folded in the inbox.
    for n in 1..=2 {
        seeder.put(&crlf(&format!(
            "From: La Gazette <news@gazette.example>\n\
             To: owl@owl.example\n\
             List-Id: La Gazette <gazette.example>\n\
             Subject: La Gazette, numéro {n}\n\
             Message-ID: <gazette-{n}@gazette.example>\n\
             Date: Mon, 21 Sep 2026 08:00:00 +0000\n\n\
             Les nouvelles de la semaine.\n"
        )));
    }
    // A person writes to the account directly.
    let direct = seeder.put(&crlf(
        "From: Hélène Vauquois <helene@ateliers-vauquois.example>\n\
         To: owl@owl.example\n\
         Subject: Le devis du portail\n\
         Message-ID: <devis@ateliers-vauquois.example>\n\
         Date: Mon, 21 Sep 2026 09:00:00 +0000\n\n\
         Bonjour, voici le devis.\n",
    ));
    drop(seeder);
    let db = rusqlite::Connection::open_with_flags(
        bench.store_dir("travail").join("store.sqlite"),
        rusqlite::OpenFlags::SQLITE_OPEN_READ_ONLY,
    )
    .unwrap();
    let facts: Vec<(bool, Option<String>)> = db
        .prepare("SELECT direct, fold_source FROM messages ORDER BY id")
        .unwrap()
        .query_map([], |r| Ok((r.get(0)?, r.get(1)?)))
        .unwrap()
        .collect::<Result<_, _>>()
        .unwrap();
    assert_eq!(
        facts,
        [
            (false, Some("gazette.example".to_owned())),
            (false, Some("gazette.example".to_owned())),
            (true, None),
        ],
        "the seeded mail's facts"
    );
    drop(db);

    let (program, log) = window_program(&bench);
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
    let red = (
        "red",
        "NeedsAttention",
        "Perso: all read\nTravail: 1 important unread",
    );
    shows(&item, red).await;

    // Read: only the folded newsletters are left, and they are blue.
    let client = daemon.connect(Origin::Cli, None).await;
    client
        .gesture(id("travail"), gesture(GestureKind::MarkRead, &[direct.0]))
        .await
        .unwrap();
    shows(
        &item,
        ("blue", "Active", "Perso: all read\nTravail: 2 unread"),
    )
    .await;
    client
        .gesture(id("travail"), gesture(GestureKind::MarkUnread, &[direct.0]))
        .await
        .unwrap();
    shows(&item, red).await;

    // A click opens the window on the account the person wrote to.
    item.activate(0, 0).await.unwrap();
    assert_eq!(started(&log).await, "started --account travail\n");
}

/// Triage's section 9: an agent's mark turns the dot red within a second,
/// as the tray reads the store at most once a second; the user's "Pas
/// important" takes it back, and its undo brings it again.
#[tokio::test(flavor = "current_thread")]
async fn an_agent_s_mark_turns_it_red_within_a_second() {
    let bench = Bench::new();
    // The mark's label already named: naming it at first use writes the
    // configuration, a change the tray reads too, and its next read would
    // wait for the second after that one.
    bench.write_config(
        "version = 1\n\
         [[account]]\nid = \"travail\"\nname = \"Travail\"\naddress = \"owl@owl.example\"\n\
         agents-read = \"all\"\nagents-do = \"tidy\"\nimportant-label = \"Marked important\"\n",
    );
    // Three newsletters of one list, unread: folded, blue.
    let mut seeder = Seeder::open(&bench, "travail");
    let newsletters: Vec<LocalId> = (1..=3)
        .map(|n| {
            seeder.put(&crlf(&format!(
                "From: La Gazette <news@gazette.example>\n\
                 To: owl@owl.example\n\
                 List-Id: La Gazette <gazette.example>\n\
                 Subject: La Gazette, numéro {n}\n\
                 Message-ID: <gazette-{n}@gazette.example>\n\
                 Date: Mon, 21 Sep 2026 08:00:00 +0000\n\n\
                 Les nouvelles de la semaine.\n"
            )))
        })
        .collect();
    drop(seeder);
    let bus = bench.sandbox.bus();
    let mut watcher = Watcher::start(&bus).await;
    let daemon = bench
        .start_with(&[("DBUS_SESSION_BUS_ADDRESS", bus.address())])
        .await;
    let connection = bus.connection().await;
    let item = item(&connection, &watcher.next().await).await;
    let blue = ("blue", "Active", "Travail: 3 unread");
    let red = ("red", "NeedsAttention", "Travail: 1 important unread");
    shows(&item, blue).await;

    // Past the last read's second, so the next commit is read at once.
    tokio::time::sleep(Duration::from_millis(1_100)).await;
    let agent = daemon.connect(Origin::Mcp, Some("secretaire")).await;
    let asked = Instant::now();
    agent
        .gesture(
            id("travail"),
            gesture(GestureKind::MarkImportant, &[newsletters[1].0]),
        )
        .await
        .unwrap();
    while dot(&item).await != "red" {
        assert!(
            asked.elapsed() < Duration::from_secs(1),
            "not red within a second\n{}",
            daemon.log()
        );
        tokio::time::sleep(Duration::from_millis(20)).await;
    }
    println!("red {:?} after the request", asked.elapsed());
    shows(&item, red).await;

    let window = daemon.connect(Origin::Window, None).await;
    window
        .gesture(
            id("travail"),
            gesture(GestureKind::UnmarkImportant, &[newsletters[1].0]),
        )
        .await
        .unwrap();
    shows(&item, blue).await;
    let undone = window.undo(id("travail")).await.unwrap();
    assert_eq!(
        undone.words,
        "Undone: 1 conversation marked as not important"
    );
    shows(&item, red).await;
}
