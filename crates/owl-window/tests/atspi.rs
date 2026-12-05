//! The window read back as a screen reader reads it, through AT-SPI
//! (spike 3's way, Hocuspanda's `hocus-a11y` test's): a session bus of
//! the bench's own, its accessibility bus (`at-spi-bus-launcher`, which
//! starts `at-spi2-registryd`), the window on Travail with CONT-63's mail
//! open in the reader, its tree handed over by the bridge, and AT-SPI's
//! own library (its Python binding) walking it. Never the session's
//! buses: every process has the sandbox's home, runtime folder and bus.
//!
//! Ignored, run on purpose (it needs dbus-daemon, at-spi2-core and
//! python3-gi with gir1.2-atspi-2.0, which CI lacks):
//! `cargo nextest run -p owl-window atspi:: --run-ignored only`.

use std::io::{BufRead, BufReader, Read};
use std::path::Path;
use std::process::{Command, Stdio};
use std::sync::mpsc;
use std::time::{Duration, Instant};

use owl_bench::{Helper, Sandbox};
use owl_link::Event;
use owl_window::Message;
use owl_window::a11y::{self, Bridge};
use owl_window::link::LinkEvent;

use crate::common::{id, put_mail};
use crate::reader::scene;

const CHILD: &str = "OWL_ATSPI_CHILD";
const LAUNCHER: &str = "/usr/libexec/at-spi-bus-launcher";
const REGISTRY: &str = "/usr/libexec/at-spi2-registryd";
/// Succeeds once AT-SPI's registry lists applications.
const REGISTRY_UP: &str = "import gi, sys; gi.require_version('Atspi', '2.0'); \
    from gi.repository import Atspi; sys.exit(0 if Atspi.get_desktop(0).get_child_count() >= 0 else 1)";
const WAIT: Duration = Duration::from_secs(20);
const TRAVAIL: &str = "alex.martin@ondine.example";
const SUBJECT: &str = "Le calendrier du portail";

/// CONT-63's page (owl-reader's fixture), as Hélène's mail.
fn cont_63() -> Vec<u8> {
    let page = std::fs::read_to_string(
        Path::new(env!("CARGO_MANIFEST_DIR")).join("../owl-reader/tests/fixtures/cont-63.html"),
    )
    .unwrap();
    format!(
        "From: =?utf-8?q?H=C3=A9l=C3=A8ne_Vauquois?= <helene@ateliers-vauquois.example>\r\n\
         To: Alex Martin <{TRAVAIL}>\r\nSubject: {SUBJECT}\r\n\
         Date: Thu, 26 Nov 2026 08:20:00 +0100\r\n\
         Message-ID: <cont-63@ateliers-vauquois.example>\r\nMIME-Version: 1.0\r\n\
         Content-Type: text/html; charset=utf-8\r\n\r\n{}",
        page.replace('\n', "\r\n")
    )
    .into_bytes()
}

/// The window, in this test's process run again with the bench's bus:
/// CONT-63's mail open, the tree shown as soon as something listens,
/// until its input closes.
async fn child() {
    eprintln!("the window starts");
    let mut s = scene(false).await;
    eprintln!("Travail shown");
    let before = s.w.window.list().listing().entries.len();
    let message = {
        let mut store = s.bench.writer("travail");
        let message = put_mail(&mut store, TRAVAIL, &cont_63(), 4000, "inbox-90-cont63.eml");
        owl_sync::threads::thread_new(&mut store).unwrap();
        message
    };
    s.mails.push(("inbox-90-cont63.eml".to_owned(), message));
    s.w.update(Message::Link(LinkEvent::Event(Box::new(Event::Changed {
        account: id("travail"),
        seq: 1,
        kinds: owl_link::Kinds::all(),
    }))));
    s.w.until("CONT-63's mail listed", |w| {
        w.list().listing().entries.len() > before
    })
    .await;
    s.open("inbox-90-cont63.eml").await;
    eprintln!("CONT-63's mail open");

    let (tell, events) = mpsc::channel();
    let mut bridge = Bridge::new(move |event| {
        let _ = tell.send(event);
    });
    bridge.focused(true);
    eprintln!("the bridge waits for a screen reader");
    let (ended, end) = mpsc::channel();
    std::thread::spawn(move || {
        let mut rest = Vec::new();
        let _ = std::io::stdin().read_to_end(&mut rest);
        let _ = ended.send(());
    });
    loop {
        if end.try_recv().is_ok() {
            return;
        }
        match events.recv_timeout(Duration::from_millis(50)) {
            Ok(a11y::Event::Listening(true)) => {
                bridge.forget();
                let (tree, _) = s.w.window.accessible();
                bridge.show(tree);
                println!("shown");
            }
            Ok(a11y::Event::Listening(false)) => println!("not listened"),
            Ok(a11y::Event::Asked { key, act }) => println!("asked {key} {act:?}"),
            Err(mpsc::RecvTimeoutError::Timeout) => {}
            Err(mpsc::RecvTimeoutError::Disconnected) => return,
        }
    }
}

/// Walks the application named `argv[1]`: each node's role, name, the
/// attributes a screen reader reads (level, posinset, setsize), a table's
/// counts through its Table interface, a link's target.
const READER: &str = r#"
import sys, time
import gi
gi.require_version('Atspi', '2.0')
from gi.repository import Atspi

name = sys.argv[1]
deadline = time.time() + 15
app = None
while app is None and time.time() < deadline:
    desktop = Atspi.get_desktop(0)
    for i in range(desktop.get_child_count()):
        a = desktop.get_child_at_index(i)
        if a is not None and (a.get_name() or '') == name and a.get_child_count() > 0:
            app = a
    if app is None:
        time.sleep(0.1)
if app is None:
    print('no application')
    sys.exit(1)

def walk(acc, depth):
    line = '  ' * depth + acc.get_role_name() + ' | ' + (acc.get_name() or '')
    attrs = acc.get_attributes() or {}
    for key in ('level', 'posinset', 'setsize'):
        if key in attrs:
            line += ' | %s=%s' % (key, attrs[key])
    table = acc.get_table_iface() if hasattr(acc, 'get_table_iface') else None
    if acc.get_role_name() == 'table':
        if table is None:
            line += ' | table-iface=none'
        else:
            line += ' | rows=%d columns=%d' % (table.get_n_rows(), table.get_n_columns())
    if acc.get_role_name() == 'link':
        link = acc.get_hyperlink()
        if link is not None:
            line += ' | uri=' + (link.get_uri(0) or '')
    states = acc.get_state_set()
    marks = [n for n in ('selected', 'expanded', 'collapsed', 'modal', 'focused')
             if states.contains(getattr(Atspi.StateType, n.upper()))]
    if marks:
        line += ' | ' + ','.join(marks)
    print(line, flush=True)
    for i in range(acc.get_child_count()):
        walk(acc.get_child_at_index(i), depth + 1)

walk(app, 0)
"#;

fn has_binding() -> bool {
    Command::new("python3")
        .args([
            "-I",
            "-c",
            "import gi; gi.require_version('Atspi', '2.0'); from gi.repository import Atspi",
        ])
        .env_clear()
        .env("PATH", "/usr/bin:/bin")
        .stdout(Stdio::null())
        .stderr(Stdio::null())
        .status()
        .is_ok_and(|s| s.success())
}

/// A command with the sandbox's environment and the bench's bus only.
fn private(sandbox: &Sandbox, program: impl AsRef<std::ffi::OsStr>, bus: &str) -> Command {
    let mut command = Command::new(program);
    command
        .env_clear()
        .envs(sandbox.vars())
        .env("DBUS_SESSION_BUS_ADDRESS", bus)
        .env("GSETTINGS_BACKEND", "memory")
        .env("NO_AT_BRIDGE", "1")
        .current_dir(sandbox.home());
    command
}

fn lines(out: impl Read + Send + 'static) -> mpsc::Receiver<String> {
    let (said, heard) = mpsc::channel();
    std::thread::spawn(move || {
        for line in BufReader::new(out).lines() {
            let Ok(line) = line else { return };
            if said.send(line).is_err() {
                return;
            }
        }
    });
    heard
}

#[tokio::test]
#[ignore = "needs at-spi2-core and AT-SPI's Python binding; run on purpose"]
async fn a_screen_reader_reads_the_list_the_reader_and_what_at_spi_drops() {
    if std::env::var_os(CHILD).is_some() {
        child().await;
        return;
    }
    assert!(
        Path::new(LAUNCHER).exists() && Path::new(REGISTRY).exists() && has_binding(),
        "this test needs {LAUNCHER} and {REGISTRY} (at-spi2-core) and AT-SPI's Python binding (python3-gi, \
         gir1.2-atspi-2.0): install them"
    );
    let sandbox = Sandbox::new();
    let bus = sandbox.bus();
    let address = bus.address().to_owned();

    // The accessibility bus, turned on as a screen reader turns it on.
    let mut launcher = private(&sandbox, LAUNCHER, &address);
    launcher
        .arg("--launch-immediately")
        .stdin(Stdio::null())
        .stdout(Stdio::null())
        .stderr(Stdio::null());
    let _launcher = Helper::spawn("at-spi-bus-launcher", launcher);
    let call = |args: &[&str]| {
        private(&sandbox, "gdbus", &address)
            .args([
                "call",
                "--session",
                "-d",
                "org.a11y.Bus",
                "-o",
                "/org/a11y/bus",
                "-m",
            ])
            .args(args)
            .output()
            .is_ok_and(|o| o.status.success())
    };
    let until = Instant::now() + WAIT;
    while !call(&["org.a11y.Bus.GetAddress"]) {
        assert!(Instant::now() < until, "the accessibility bus did not come");
        std::thread::sleep(Duration::from_millis(50));
    }
    assert!(call(&[
        "org.freedesktop.DBus.Properties.Set",
        "org.a11y.Status",
        "IsEnabled",
        "<true>",
    ]));
    // The registry, started here: the launcher's bus (dbus-broker, user
    // scope) would ask systemd for it, which the sandbox has not.
    let mut registry = private(&sandbox, REGISTRY, &address);
    registry
        .stdin(Stdio::null())
        .stdout(Stdio::null())
        .stderr(Stdio::null());
    let _registry = Helper::spawn("at-spi2-registryd", registry);
    let until = Instant::now() + WAIT;
    while !private(&sandbox, "python3", &address)
        .args(["-I", "-c", REGISTRY_UP])
        .output()
        .is_ok_and(|o| o.status.success())
    {
        assert!(Instant::now() < until, "AT-SPI's registry did not come");
        std::thread::sleep(Duration::from_millis(100));
    }

    // The window: this test again, with the bench's bus.
    let exe = std::env::current_exe().unwrap();
    let mut program = private(&sandbox, &exe, &address);
    program
        .env(CHILD, "1")
        .args([
            "--exact",
            "atspi::a_screen_reader_reads_the_list_the_reader_and_what_at_spi_drops",
            "--nocapture",
            "--include-ignored",
        ])
        .stdin(Stdio::piped())
        .stdout(Stdio::piped())
        .stderr(std::fs::File::create(sandbox.root().join("window.log")).unwrap());
    let mut window = Helper::spawn("the window", program);
    let log = || std::fs::read_to_string(sandbox.root().join("window.log")).unwrap_or_default();
    let said = lines(window.child().stdout.take().unwrap());
    let input = window.child().stdin.take();
    let until = Instant::now() + Duration::from_secs(60);
    loop {
        let left = until.saturating_duration_since(Instant::now());
        match said.recv_timeout(left) {
            Ok(line) if line == "shown" => break,
            Ok(_) => {}
            Err(_) => {
                let enabled = private(&sandbox, "gdbus", &address)
                    .args([
                        "call",
                        "--session",
                        "-d",
                        "org.a11y.Bus",
                        "-o",
                        "/org/a11y/bus",
                        "-m",
                        "org.freedesktop.DBus.Properties.Get",
                        "org.a11y.Status",
                        "IsEnabled",
                    ])
                    .output()
                    .map(|o| {
                        format!(
                            "{}{}",
                            String::from_utf8_lossy(&o.stdout),
                            String::from_utf8_lossy(&o.stderr)
                        )
                    })
                    .unwrap_or_default();
                panic!(
                    "the window heard nobody listen (IsEnabled: {enabled}):\n{}",
                    log()
                )
            }
        }
    }

    // Named after its program, as accesskit_unix names an application.
    let name = exe.file_name().unwrap().to_string_lossy().into_owned();
    let read = private(&sandbox, "python3", &address)
        .args(["-I", "-c", READER, &name])
        .output()
        .unwrap();
    let tree = String::from_utf8_lossy(&read.stdout).into_owned();
    println!("{tree}");
    assert!(
        read.status.success(),
        "{tree}\n{}",
        String::from_utf8_lossy(&read.stderr)
    );
    let line = |start: &str| {
        tree.lines()
            .map(str::trim_start)
            .find(|l| l.starts_with(start))
            .unwrap_or_else(|| panic!("no line starting {start:?} in:\n{tree}"))
            .to_owned()
    };
    line("frame | Hocus Owl, Travail");
    let list = line("list box | Boîte de réception, Travail, ");
    // Its place among the conversations: "4 sur 18".
    let selected = line(&format!("list item | Hélène Vauquois, {SUBJECT}"));
    let size = list
        .trim_start_matches("list box | Boîte de réception, Travail, ")
        .trim_end_matches(" conversations");
    assert!(
        selected.contains(&format!(" | setsize={size}")) && selected.contains("selected,focused"),
        "{selected}"
    );
    // The heading's level and the table's counts: in the names, since
    // AT-SPI's adapter drops them (AccessKit's issues 843, 854, 871).
    line(&format!("heading | {SUBJECT}, titre de niveau 1"));
    let heading = line("heading | Re: Devis pour la refonte du portail client, titre de niveau 1");
    let table = line("table | tableau, 2 lignes, 2 colonnes");
    // What AT-SPI's adapter carries itself (spike 3's gaps): no level
    // attribute, no Table interface. When AccessKit carries them, these
    // fail, and the names' words can go.
    assert!(!heading.contains("level="), "{heading}");
    assert!(table.contains("table-iface=none"), "{table}");
    line("link | notre espace projet | uri=https://verrieres-lenoir.example/projet/portail");
    line("image | Plan des trois boutiques");

    // Its input closed, it ends on its own.
    drop(input);
    let until = Instant::now() + WAIT;
    while window.ended().is_none() && Instant::now() < until {
        std::thread::sleep(Duration::from_millis(20));
    }
}
