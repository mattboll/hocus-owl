//! Each account apart: a store that will not open puts its account alone
//! in an error state; the configuration read again on SIGHUP.

use std::fs;

use owl_link::CallError;
use owl_types::{Gesture, GestureKind, LocalId, Origin};
use rustix::process::Signal;

use crate::common::{Bench, account, id};

#[tokio::test(flavor = "current_thread")]
async fn a_broken_store_leaves_the_other_account_working() {
    let mut bench = Bench::new();
    bench.configure(&[account("travail", "Travail"), account("perso", "Perso")]);
    bench.seed("travail", 3);
    // A database the disk mangled.
    let perso = bench.store_dir("perso");
    fs::create_dir_all(&perso).unwrap();
    fs::write(
        perso.join("store.sqlite"),
        b"not a database, whatever it was",
    )
    .unwrap();

    let daemon = bench.start().await;
    let client = daemon.connect(Origin::Window, None).await;
    let status = client.status().await.unwrap();
    let [travail, perso] = &status.accounts[..] else {
        panic!("{status:?}");
    };
    assert_eq!((travail.state.as_str(), travail.messages), ("ready", 3));
    assert_eq!(perso.state, "error");
    let words = perso.words.as_deref().unwrap();
    assert!(words.starts_with("The store could not open"), "{words}");

    let archive = |messages| Gesture {
        kind: GestureKind::Archive,
        messages,
    };
    client
        .gesture(id("travail"), archive(vec![LocalId(1)]))
        .await
        .unwrap();
    let Err(CallError::Answer(problem)) =
        client.gesture(id("perso"), archive(vec![LocalId(1)])).await
    else {
        panic!("a gesture on a broken store was taken");
    };
    assert_eq!(problem.code, "account_error");
    assert!(
        problem.words.starts_with("Perso cannot be used: "),
        "{problem}"
    );
    // The broken store is left as it was.
    assert_eq!(
        fs::read(bench.store_dir("perso").join("store.sqlite")).unwrap(),
        b"not a database, whatever it was"
    );
}

#[tokio::test(flavor = "current_thread")]
async fn sighup_reads_the_configuration_again() {
    let mut bench = Bench::new();
    bench.configure(&[account("travail", "Travail")]);
    let daemon = bench.start().await;
    let client = daemon.connect(Origin::Cli, None).await;
    assert_eq!(client.status().await.unwrap().accounts.len(), 1);

    bench.configure(&[account("travail", "Travail"), account("perso", "Perso")]);
    daemon.signal(Signal::HUP);
    daemon.logged("configuration read again").await;
    let status = client.status().await.unwrap();
    let states: Vec<_> = status
        .accounts
        .iter()
        .map(|a| (a.id.as_str(), a.state.as_str()))
        .collect();
    assert_eq!(states, [("travail", "ready"), ("perso", "ready")]);
    assert!(bench.store_dir("perso").join("store.sqlite").is_file());

    // An invalid file is reported and the last good configuration kept.
    bench.write_config("version = 1\n[[account]]\nid = \"travail\"\n");
    daemon.signal(Signal::HUP);
    daemon.logged("kept the last good one").await;
    assert_eq!(client.status().await.unwrap().accounts.len(), 2);
}
