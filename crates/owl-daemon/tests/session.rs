//! The background process and the user's session (daily-use.md, sections
//! 3.1 to 3.3, 3.11), on the bench's bus, which has no systemd: a fake
//! `org.freedesktop.systemd1` there stands for the user's service manager.
//! `--session` asks it for the unit and runs nothing else; without it, the
//! program is the background process itself. Run as the unit, a window it
//! starts is moved into a scope of its own before it runs. The session's
//! bus closing stops it as SIGTERM does.

use std::fs;
use std::os::unix::fs::PermissionsExt;
use std::process::Stdio;
use std::sync::{Arc, Mutex};
use std::time::{Duration, Instant};

use owl_bench::PrivateBus;
use owl_link::{Request, ShowAnswer, WindowRequest};
use owl_types::Origin;
use zbus::object_server::SignalEmitter;
use zbus::{OwnedObjectPath, OwnedVariant};

use crate::common::{Bench, WAIT, account};

const PATH: &str = "/org/freedesktop/systemd1";
const NAME: &str = "org.freedesktop.systemd1";

/// What the fake service manager was asked.
#[derive(Debug, Clone, PartialEq, Eq)]
enum Asked {
    StartUnit(String, String),
    Subscribe,
    /// A transient unit's name, and the PIDs it takes.
    Scope(String, Vec<u32>),
}

struct FakeSystemd {
    asked: Arc<Mutex<Vec<Asked>>>,
}

#[zbus::interface(name = "org.freedesktop.systemd1.Manager")]
impl FakeSystemd {
    fn start_unit(&self, name: String, mode: String) -> OwnedObjectPath {
        self.asked
            .lock()
            .unwrap()
            .push(Asked::StartUnit(name, mode));
        OwnedObjectPath::try_from("/org/freedesktop/systemd1/job/1").unwrap()
    }

    fn subscribe(&self) {
        self.asked.lock().unwrap().push(Asked::Subscribe);
    }

    async fn start_transient_unit(
        &self,
        name: String,
        _mode: String,
        properties: Vec<(String, OwnedVariant)>,
        _aux: Vec<(String, Vec<(String, OwnedVariant)>)>,
        #[zbus(signal_emitter)] emitter: SignalEmitter<'_>,
    ) -> OwnedObjectPath {
        let pids = properties
            .iter()
            .find(|(key, _)| key == "PIDs")
            .and_then(|(_, value)| Vec::<u32>::try_from(value.try_clone().ok()?).ok())
            .unwrap_or_default();
        self.asked
            .lock()
            .unwrap()
            .push(Asked::Scope(name.clone(), pids));
        let job = OwnedObjectPath::try_from("/org/freedesktop/systemd1/job/2").unwrap();
        // Its job done just after the answer, as systemd's.
        let emitter = emitter.into_owned();
        let done = job.clone();
        tokio::spawn(async move {
            tokio::time::sleep(Duration::from_millis(50)).await;
            let _ = FakeSystemd::job_removed(&emitter, 2, done, &name, "done").await;
        });
        job
    }

    #[zbus(signal)]
    async fn job_removed(
        emitter: &SignalEmitter<'_>,
        id: u32,
        job: OwnedObjectPath,
        unit: &str,
        result: &str,
    ) -> zbus::Result<()>;
}

/// The fake on the bench's bus, owning systemd's name.
async fn systemd(bus: &PrivateBus<'_>) -> (zbus::Connection, Arc<Mutex<Vec<Asked>>>) {
    let asked = Arc::new(Mutex::new(Vec::new()));
    let connection = bus.connection().await;
    connection
        .object_server()
        .at(
            PATH,
            FakeSystemd {
                asked: asked.clone(),
            },
        )
        .await
        .unwrap();
    connection.request_name(NAME).await.unwrap();
    (connection, asked)
}

#[tokio::test(flavor = "current_thread")]
async fn session_asks_the_service_manager_and_runs_nothing_else() {
    let bench = Bench::new();
    bench.configure(&[account("travail", "Travail")]);
    let bus = bench.sandbox.bus();
    let (_systemd, asked) = systemd(&bus).await;
    let mut command = bench.sandbox.ours("hocus-owl-daemon");
    command
        .arg("--session")
        .env("DBUS_SESSION_BUS_ADDRESS", bus.address())
        .stdin(Stdio::null());
    // Waited for on the loop, which serves the fake meanwhile.
    let out = tokio::process::Command::from(command)
        .output()
        .await
        .unwrap();
    let said = String::from_utf8_lossy(&out.stderr);
    assert!(out.status.success(), "{}: {said}", out.status);
    assert_eq!(
        *asked.lock().unwrap(),
        [Asked::StartUnit(
            "hocus-owl.service".to_owned(),
            "replace".to_owned()
        )]
    );
    // It never was the background process: no lock, no socket.
    assert!(!bench.paths.lock_file().exists(), "{said}");
    assert!(!bench.paths.socket().exists(), "{said}");
}

#[tokio::test(flavor = "current_thread")]
async fn without_a_service_manager_session_is_the_background_process() {
    let bench = Bench::new();
    bench.configure(&[account("travail", "Travail")]);
    let bus = bench.sandbox.bus();
    let mut command = bench.sandbox.ours("hocus-owl-daemon");
    command
        .arg("--session")
        .env("DBUS_SESSION_BUS_ADDRESS", bus.address())
        .stdin(Stdio::null())
        .stdout(Stdio::null())
        .stderr(Stdio::null());
    let mut helper = owl_bench::Helper::spawn("hocus-owl-daemon", command);
    let deadline = Instant::now() + WAIT;
    loop {
        assert!(helper.ended().is_none(), "it ended");
        let hello = owl_harness::hello(Origin::Cli, None);
        if let Ok(client) = owl_link::Client::connect(&bench.paths.socket(), hello).await {
            let status = client.status().await.unwrap();
            assert_eq!(status.accounts.len(), 1);
            assert_eq!(status.service, None);
            break;
        }
        assert!(Instant::now() < deadline, "no background process answers");
        tokio::time::sleep(Duration::from_millis(20)).await;
    }
}

#[tokio::test(flavor = "current_thread")]
async fn the_session_s_bus_closing_stops_it_as_sigterm_does() {
    let bench = Bench::new();
    bench.configure(&[account("travail", "Travail")]);
    let bus = bench.sandbox.bus();
    let mut daemon = bench
        .start_with(&[("DBUS_SESSION_BUS_ADDRESS", bus.address())])
        .await;
    // Once it follows the bus: one gone before is never reached.
    daemon.logged("following the session's bus").await;
    drop(bus);
    let ended = daemon.ended().await;
    assert!(ended.success(), "{ended}\n{}", daemon.log());
    let log = daemon.log();
    assert!(log.contains("the session's bus closed: stopping"), "{log}");
    assert!(log.contains("stopped"), "{log}");
    assert!(!bench.paths.socket().exists(), "its socket is left");
}

#[tokio::test(flavor = "current_thread")]
async fn run_as_the_unit_a_window_it_starts_runs_in_a_scope_of_its_own() {
    let bench = Bench::new();
    bench.configure(&[account("travail", "Travail")]);
    let bus = bench.sandbox.bus();
    let (_systemd, asked) = systemd(&bus).await;
    // The test's window says its PID once it runs.
    let program = bench.sandbox.root().join("window");
    fs::write(&program, "#!/bin/sh\necho $$ >> \"$HOME/window.log\"\n").unwrap();
    fs::set_permissions(&program, fs::Permissions::from_mode(0o700)).unwrap();
    let log = bench.sandbox.home().join("window.log");
    let daemon = bench
        .start_with(&[
            ("DBUS_SESSION_BUS_ADDRESS", bus.address()),
            ("INVOCATION_ID", "0123456789abcdef0123456789abcdef"),
            ("OWL_TEST_WINDOW", program.to_str().unwrap()),
        ])
        .await;
    let user = daemon.connect(Origin::Cli, None).await;
    assert_eq!(
        user.status().await.unwrap().service.as_deref(),
        Some("systemd")
    );
    let shown: ShowAnswer = user
        .typed(Request::Window(WindowRequest::ShowWindow {
            account: None,
            mailto: None,
        }))
        .await
        .unwrap();
    assert_eq!(shown, ShowAnswer::Started);
    let deadline = Instant::now() + WAIT;
    let pid: u32 = loop {
        if let Some(pid) = fs::read_to_string(&log)
            .ok()
            .and_then(|said| said.trim().parse().ok())
        {
            break pid;
        }
        assert!(
            Instant::now() < deadline,
            "the window never ran:\n{}",
            daemon.log()
        );
        tokio::time::sleep(Duration::from_millis(20)).await;
    };
    let asked = asked.lock().unwrap().clone();
    assert!(
        asked.contains(&Asked::Scope(
            format!("app-hocus\\x2dowl-{pid}.scope"),
            vec![pid]
        )),
        "{asked:?}\n{}",
        daemon.log()
    );
    assert!(
        daemon
            .log()
            .contains("the window moved into a scope of its own")
    );
    daemon.stop().await;
}
