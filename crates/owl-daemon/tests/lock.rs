//! One background process at a time: a second is refused naming the
//! first's PID; one killed -9 leaves a lock the next takes at once.

use std::fs;

use owl_link::{GestureRequest, Request};
use owl_types::{Gesture, GestureKind, LocalId, Origin};
use rustix::process::Signal;

use crate::common::{Bench, account, id};

#[tokio::test(flavor = "current_thread")]
async fn a_second_daemon_is_refused_naming_the_first_s_pid() {
    let mut bench = Bench::new();
    bench.configure(&[account("travail", "Travail")]);
    let first = bench.start().await;

    let second = bench
        .sandbox
        .ours("hocus-owl-daemon")
        .output()
        .expect("the second daemon runs");
    assert!(!second.status.success(), "a second daemon was let in");
    let said = String::from_utf8_lossy(&second.stderr);
    assert!(
        said.contains(&format!(
            "another hocus-owl-daemon is running (PID {})",
            first.pid()
        )),
        "{said}"
    );

    // The first is untouched, its socket still its own.
    let client = first.connect(Origin::Cli, None).await;
    assert_eq!(client.status().await.unwrap().accounts.len(), 1);
}

#[tokio::test(flavor = "current_thread")]
async fn a_daemon_killed_9_is_replaced_at_once() {
    let mut bench = Bench::new();
    bench.configure(&[account("travail", "Travail")]);
    bench.seed("travail", 3);
    let mut first = bench.start().await;
    let client = first.connect(Origin::Window, None).await;
    client
        .call(Request::Gesture(GestureRequest::Gesture {
            account: id("travail"),
            gesture: Gesture::on_messages(GestureKind::Archive, vec![LocalId(1)]),
        }))
        .await
        .unwrap();
    drop(client);

    first.signal(Signal::KILL);
    first.ended().await;
    // Its socket is left behind, and its PID in the lock.
    assert!(bench.paths.socket().exists());

    let second = bench.start().await;
    let lock = fs::read_to_string(bench.paths.lock_file()).unwrap();
    assert_eq!(lock.trim(), second.pid().to_string());
    let client = second.connect(Origin::Cli, None).await;
    let status = client.status().await.unwrap();
    assert_eq!(status.accounts[0].state, "ready", "{}", second.log());
    assert_eq!(status.accounts[0].messages, 3);
    // The gesture recorded before the kill is still the last to undo.
    let undone = client.undo(id("travail")).await.unwrap();
    assert_eq!(undone.words, "Undone: 1 conversation read and archived");
}
