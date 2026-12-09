//! The window's link (window-reading.md, section 2), against the sandbox's
//! background process: started when none answers, reconnected after it is
//! killed and started again, said not started once when its socket's path
//! cannot be used, and one window only: a second `hocus-owl` shows the
//! first and ends.

use std::fs;
use std::process::Stdio;
use std::time::{Duration, Instant};

use owl_bench::Helper;
use owl_config::Paths;
use owl_link::Event;
use owl_window::link::{Daemon, LinkEvent};
use owl_window::{Boot, Message, Window};
use owl_words::Lang;
use rustix::process::{Pid, Signal, kill_process};

use crate::common::{Bench, Linked, Started, WAIT, accounts, id, up_to_date};

fn connected(event: &LinkEvent) -> Option<owl_window::link::Connection> {
    match event {
        LinkEvent::Connected(connection) => Some(connection.clone()),
        _ => None,
    }
}

#[tokio::test]
async fn with_no_background_process_the_window_starts_one() {
    let bench = Bench::new();
    let mut link = Linked::start(bench.setup());
    let pid = link
        .until(|e| match e {
            LinkEvent::Started { pid } => Some(*pid),
            _ => None,
        })
        .await;
    let daemon = Started(pid);
    let connection = link.until(connected).await;
    assert!(connection.welcome.accounts.is_empty());
    // The one answering is the one started: the writer's lock names it.
    let lock = fs::read_to_string(bench.paths.lock_file()).unwrap();
    assert_eq!(lock.trim(), pid.to_string());
    daemon.stop().await;
}

/// A desktop program the window starts (the browser, the opener…) is
/// waited for once it ends: none stays a zombie (#232).
#[tokio::test]
async fn a_desktop_program_started_is_waited_for() {
    let bench = Bench::new();
    let said = bench.sandbox.home().join("program.pid");
    let program = owl_window::desktop::Program {
        program: "/bin/sh".into(),
        args: vec![
            "-c".into(),
            format!("echo $$ > '{}'", said.display()).into(),
        ],
        env: None,
        set: Vec::new(),
    };
    program.start(&[]).unwrap();
    let mut pid = None;
    for _ in 0..500 {
        pid = fs::read_to_string(&said)
            .ok()
            .and_then(|s| s.trim().parse::<u32>().ok());
        if pid.is_some() {
            break;
        }
        tokio::time::sleep(Duration::from_millis(10)).await;
    }
    let pid = pid.expect("the program said its PID");
    assert!(owl_bench::reaped(pid).await, "the program stays a zombie");
}

#[tokio::test]
async fn an_unusable_socket_path_is_said_not_started_once() {
    let bench = Bench::new();
    let mut setup = bench.setup();
    // Longer than a Unix socket's path may be (108 bytes on Linux).
    setup.socket = bench
        .sandbox
        .root()
        .join("r".repeat(120))
        .join("daemon.sock");
    let mut link = Linked::start(setup);
    // No background process started: it could not listen there either.
    assert!(matches!(link.next().await, LinkEvent::NotStarted));
    // And no loop: nothing more until "Réessayer".
    let quiet = tokio::time::timeout(Duration::from_millis(2500), link.next()).await;
    assert!(quiet.is_err(), "the link said {:?}", quiet.unwrap());
}

#[tokio::test]
async fn a_background_process_killed_and_started_again_is_reconnected() {
    let mut bench = Bench::new();
    let daemon = bench.start_daemon().await;
    let mut link = Linked::start(bench.setup());
    link.until(connected).await;

    let pid = Pid::from_raw(daemon.pid() as i32).unwrap();
    kill_process(pid, Signal::KILL).unwrap();
    drop(daemon);
    link.until(|e| matches!(e, LinkEvent::Gone).then_some(()))
        .await;
    // The window does not start one again: someone stopped it.
    let quiet = tokio::time::timeout(Duration::from_millis(2500), link.next()).await;
    assert!(quiet.is_err(), "the link said {:?}", quiet.unwrap());

    let _again = bench.start_daemon().await;
    let at = Instant::now();
    link.until(connected).await;
    // Within its 2 s, and the time a hello takes.
    assert!(at.elapsed() < Duration::from_secs(5), "{:?}", at.elapsed());
}

#[tokio::test]
async fn a_second_hocus_owl_shows_the_first_and_ends() {
    let mut bench = Bench::new();
    let _daemon = bench.start_daemon().await;
    let mut link = Linked::start(bench.setup());
    link.until(connected).await;

    let mut command = bench.sandbox.ours("hocus-owl");
    command
        .stdin(Stdio::null())
        .stdout(Stdio::null())
        .stderr(Stdio::null());
    let mut second = Helper::spawn("hocus-owl", command);
    let deadline = Instant::now() + WAIT;
    let status = loop {
        if let Some(status) = second.ended() {
            break status;
        }
        assert!(
            Instant::now() < deadline,
            "the second hocus-owl does not end"
        );
        tokio::time::sleep(Duration::from_millis(20)).await;
    };
    assert!(status.success(), "{status}");
    link.until(|e| match e {
        LinkEvent::Event(event) => {
            matches!(**event, Event::Show { account: None, .. }).then_some(())
        }
        _ => None,
    })
    .await;
}

#[test]
fn without_the_background_process_no_state_is_shown() {
    let bench = Bench::new();
    let boot = Boot {
        lang: Lang::French,
        paths: Paths::from_lookup(|name| bench.sandbox.var(name)).unwrap(),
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
    let (mut window, _) = Window::new(boot);
    let sync = |window: &mut Window| {
        let _ = window.update(Message::Link(LinkEvent::Event(Box::new(Event::Sync {
            account: id("travail"),
            sync: Box::new(up_to_date()),
        }))));
    };
    let _ = window.update(Message::Link(LinkEvent::Event(Box::new(accounts(
        "#8FB3FF",
    )))));
    sync(&mut window);
    assert!(window.state(&id("travail")).is_some());
    // Its states went with it: no stale "À jour" beside the banner.
    let _ = window.update(Message::Link(LinkEvent::Gone));
    assert!(window.state(&id("travail")).is_none());
    sync(&mut window);
    let _ = window.update(Message::Link(LinkEvent::NotStarted));
    assert!(window.state(&id("travail")).is_none());
}
