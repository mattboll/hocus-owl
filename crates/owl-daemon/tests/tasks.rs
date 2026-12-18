//! A long task that ends without being asked to, or panics, stops the
//! process with a failure, so that its unit starts it again; the log says
//! which task, never the panic's message (#248). A stop asked for exits 0
//! (`link::`, `sync::`, `session::`).

use std::fs::{self, File};
use std::process::{ExitStatus, Stdio};
use std::time::{Duration, Instant};

use owl_bench::Helper;

use crate::common::{Bench, WAIT, account};

/// The daemon with `task` made to die by `var`: how it ended, and its log.
async fn made_to_die(var: &str, task: &str) -> (ExitStatus, String) {
    let bench = Bench::new();
    bench.configure(&[account("travail", "Travail")]);
    let log = bench.sandbox.root().join("daemon.log");
    let mut command = bench.sandbox.ours("hocus-owl-daemon");
    command
        .env(var, task)
        .stdin(Stdio::null())
        .stdout(Stdio::null())
        .stderr(File::create(&log).unwrap());
    let mut daemon = Helper::spawn("hocus-owl-daemon", command);
    let deadline = Instant::now() + WAIT;
    let status = loop {
        if let Some(status) = daemon.ended() {
            break status;
        }
        assert!(
            Instant::now() < deadline,
            "it lives on:\n{}",
            fs::read_to_string(&log).unwrap_or_default()
        );
        tokio::time::sleep(Duration::from_millis(20)).await;
    };
    (status, fs::read_to_string(&log).unwrap())
}

#[tokio::test(flavor = "current_thread")]
async fn a_task_s_panic_stops_the_process_naming_it_not_its_message() {
    let (status, log) = made_to_die("OWL_TEST_TASK_PANICS", "rescanning").await;
    assert_eq!(status.code(), Some(1), "{status}\n{log}");
    assert!(log.contains("a long task panicked: stopping"), "{log}");
    assert!(log.contains("task=\"rescanning\""), "{log}");
    // Where, never what.
    assert!(log.contains("a panic (its message is not logged)"), "{log}");
    assert!(log.contains("tasks.rs"), "{log}");
    assert!(!log.contains("words the log never shows"), "{log}");
    // The stop of a signal's: the stores closed, the socket removed.
    assert!(log.contains("stopped"), "{log}");
}

#[tokio::test(flavor = "current_thread")]
async fn a_task_that_returns_stops_the_process_naming_it() {
    let (status, log) = made_to_die("OWL_TEST_TASK_ENDS", "pruning").await;
    assert_eq!(status.code(), Some(1), "{status}\n{log}");
    assert!(
        log.contains("a long task ended without being asked to: stopping"),
        "{log}"
    );
    assert!(log.contains("task=\"pruning\""), "{log}");
    assert!(log.contains("stopped"), "{log}");
}
