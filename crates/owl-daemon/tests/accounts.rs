//! Each account apart: a store that will not open puts its account alone
//! in an error state; the configuration read again on SIGHUP; a setting
//! written into the file as a person left it, never over a broken one.

use std::fs;

use owl_link::{CallError, DoneAnswer, Request, SettingsRequest};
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

    let archive = |messages| Gesture::on_messages(GestureKind::Archive, messages);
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

/// A person edits the file while the process runs, with no SIGHUP, then
/// the window changes a setting: the file is read again and the change
/// made in it, so their edits and comments stay, and are taken. A file
/// that no longer reads is not written: the request is refused, saying
/// so, and the last good configuration stays.
#[tokio::test(flavor = "current_thread")]
async fn a_setting_is_written_into_the_file_as_a_person_left_it() {
    let mut bench = Bench::new();
    bench.write_config(
        "version = 1\n# Mine.\n\n[[account]]\nid = \"travail\"\nname = \"Travail\"\n\
         address = \"travail@example.com\"\npresence = \"notify\"   # a note\n",
    );
    let daemon = bench.start().await;
    let window = daemon.connect(Origin::Window, None).await;

    bench.write_config(
        "version = 1\n# Mine.\n\n[[account]]\nid = \"travail\"\nname = \"Boulot\"\n\
         address = \"travail@example.com\"\npresence = \"notify\"   # a note\n",
    );
    let off = Request::Settings(SettingsRequest::SetAgents { on: false });
    let _: DoneAnswer = window.typed(off).await.unwrap();
    let written = fs::read_to_string(bench.paths.config_file()).unwrap();
    for line in [
        "# Mine.",
        "name = \"Boulot\"",
        "presence = \"notify\"   # a note",
        "[agents]\non = false",
    ] {
        assert!(written.contains(line), "\"{line}\" not in:\n{written}");
    }
    let status = window.status().await.unwrap();
    assert_eq!(status.accounts[0].name, "Boulot", "the edit taken");

    let broken = written.replace("presence = \"notify\"", "presence = \"sometimes\"");
    bench.write_config(&broken);
    let on = Request::Settings(SettingsRequest::SetAgents { on: true });
    let Err(CallError::Answer(problem)) = window.call(on).await else {
        panic!("written over a broken file");
    };
    assert_eq!(problem.code, "config");
    assert!(
        problem.words.contains(", line 8: ")
            && problem.words.contains(
                "The file is left as it is, and the last good configuration stays in use."
            ),
        "{problem}"
    );
    assert_eq!(
        fs::read_to_string(bench.paths.config_file()).unwrap(),
        broken
    );
    daemon
        .logged("the file does not read, so it is not written")
        .await;
    let status = window.status().await.unwrap();
    assert_eq!(status.accounts[0].name, "Boulot", "the last good one");
}
