//! The window's link (window-reading.md, section 2), against the sandbox's
//! background process: started when none answers, reconnected after it is
//! killed and started again, and one window only: a second `hocus-owl`
//! shows the first and ends.

use std::fs;
use std::process::Stdio;
use std::time::{Duration, Instant};

use owl_bench::Helper;
use owl_link::Event;
use owl_window::link::LinkEvent;
use rustix::process::{Pid, Signal, kill_process};

use crate::common::{Bench, Linked, Started, WAIT};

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
    let _daemon = Started(pid);
    let connection = link.until(connected).await;
    assert!(connection.welcome.accounts.is_empty());
    // The one answering is the one started: the writer's lock names it.
    let lock = fs::read_to_string(bench.paths.lock_file()).unwrap();
    assert_eq!(lock.trim(), pid.to_string());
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
        LinkEvent::Event(event) => matches!(**event, Event::Show { account: None }).then_some(()),
        _ => None,
    })
    .await;
}
