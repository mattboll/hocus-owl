//! A long task that ends without being asked to, or panics, stops the
//! process with a failure, so that its unit starts it again; the log says
//! which task, never the panic's message (#248). A stop asked for exits 0
//! (`link::`, `sync::`, `session::`). An account's sync that panics is
//! that account's alone: `error` with a bug's words, then its sync again
//! after the account's backoff, the other accounts going on (#287).

use std::fs::{self, File};
use std::process::{ExitStatus, Stdio};
use std::time::{Duration, Instant};

use owl_bench::Helper;
use owl_link::{Client, SyncState, SyncStatus};
use owl_types::Origin;

use crate::common::{Bench, Daemon, WAIT, account, id};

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

/// `account`'s sync as `status` says it.
async fn sync_of(client: &Client, account: &str) -> SyncStatus {
    let status = client.status().await.expect("a status");
    let account = status
        .accounts
        .into_iter()
        .find(|a| a.id == id(account))
        .expect("the account");
    account.sync.expect("a sync object")
}

/// Polls `account`'s sync until `done`; every state seen on the way.
async fn until(
    client: &Client,
    daemon: &Daemon,
    account: &str,
    done: impl Fn(&SyncStatus) -> bool,
) -> SyncStatus {
    let deadline = Instant::now() + WAIT;
    let mut seen = Vec::new();
    loop {
        let sync = sync_of(client, account).await;
        if seen.last() != Some(&sync.state) {
            seen.push(sync.state);
        }
        if done(&sync) {
            return sync;
        }
        assert!(
            Instant::now() < deadline,
            "{account} never came to what the test waits for: {seen:?}\n{}",
            daemon.log()
        );
        tokio::time::sleep(Duration::from_millis(20)).await;
    }
}

#[tokio::test(flavor = "current_thread")]
async fn an_account_s_panic_is_its_own_and_its_sync_starts_again() {
    let bench = Bench::new();
    bench.configure(&[account("travail", "Travail"), account("maison", "Maison")]);
    // No server answers here: nothing reaches a real one.
    let vars = [
        ("OWL_TEST_ACCOUNT_PANICS", "travail"),
        ("OWL_TEST_IMAP", "127.0.0.1:1"),
    ];
    let mut daemon = bench.start_with(&vars).await;
    let client = daemon.connect(Origin::Cli, None).await;

    let stopped = until(&client, &daemon, "travail", |s| s.state == SyncState::Error).await;
    assert_eq!(
        stopped.words,
        "Travail stopped on a bug of Hocus Owl: its sync stopped short."
    );
    // Meanwhile the other account's sync takes the user's go.
    until(&client, &daemon, "maison", |s| {
        s.state == SyncState::WaitingToStart
    })
    .await;
    client.start_copy(id("maison")).await.unwrap();
    until(&client, &daemon, "maison", |s| {
        s.state != SyncState::WaitingToStart
    })
    .await;
    // Panicked twice, then started again after both backoffs: waiting
    // for the user's go, as before.
    until(&client, &daemon, "travail", |s| {
        s.state == SyncState::WaitingToStart
    })
    .await;
    assert!(daemon.helper.ended().is_none(), "{}", daemon.log());

    let log = daemon.log();
    let restarts: Vec<&str> = log
        .lines()
        .filter(|l| l.contains("the account's sync panicked: started again"))
        .collect();
    assert_eq!(restarts.len(), 2, "{log}");
    assert!(
        restarts.iter().all(|l| l.contains("account=travail")),
        "{log}"
    );
    // Where, never what; the account by its id, never its address.
    assert!(log.contains("a panic (its message is not logged)"), "{log}");
    assert!(log.contains("syncing/mod.rs"), "{log}");
    assert!(!log.contains("words the log never shows"), "{log}");
    assert!(!log.contains("travail@example.com"), "{log}");
    daemon.stop().await;
}
