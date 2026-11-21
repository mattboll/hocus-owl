//! `hocus-owl status` and `hocus-owl check`, the programs as built, on
//! stores of invented mail.

use std::fs;
use std::path::PathBuf;

use crate::common::{Bench, account};

fn run(bench: &Bench, args: &[&str]) -> (bool, String) {
    let out = bench
        .sandbox
        .ours("hocus-owl")
        .args(args)
        .output()
        .expect("hocus-owl runs");
    (
        out.status.success(),
        String::from_utf8_lossy(&out.stdout).into_owned(),
    )
}

#[test]
fn status_says_plainly_that_no_background_process_runs() {
    let bench = Bench::new();
    let (ok, said) = run(&bench, &["status"]);
    assert!(!ok);
    assert!(
        said.starts_with("No background process runs (nothing answers at "),
        "{said}"
    );
}

#[tokio::test(flavor = "current_thread")]
async fn status_shows_each_account() {
    let mut bench = Bench::new();
    bench.configure(&[
        account("travail", "Travail"),
        account("perso", "Perso"),
        account("archives", "Archives 2019"),
    ]);
    bench.seed("travail", 240);
    bench.seed("perso", 37);
    // A store written by a newer hocus-owl.
    let archives = bench.store_dir("archives");
    fs::create_dir_all(&archives).unwrap();
    rusqlite::Connection::open(archives.join("store.sqlite"))
        .unwrap()
        .pragma_update(None, "user_version", 9)
        .unwrap();
    let _daemon = bench.start().await;

    let (ok, said) = run(&bench, &["status"]);
    println!("$ hocus-owl status\n{said}");
    assert!(ok, "{said}");
    let lines: Vec<&str> = said.lines().collect();
    assert_eq!(
        [lines[0], lines[2]],
        [
            "Travail, travail@example.com: Travail's copy waits for your go: nothing is copied \
             before it.",
            "Perso, perso@example.com: Perso's copy waits for your go: nothing is copied before \
             it.",
        ],
        "{said}"
    );
    assert!(
        lines[1].starts_with("  travail: 240 messages here, "),
        "{said}"
    );
    assert!(lines[1].ends_with(" MB on disk."), "{said}");
    assert!(
        lines[3].starts_with("  perso: 37 messages here, "),
        "{said}"
    );
    assert!(
        lines[4].starts_with(
            "Archives 2019, archives@example.com: This store was written by a newer version of \
             hocus-owl"
        ),
        "{said}"
    );
    assert!(
        lines[5].starts_with("  archives: 0 messages here, "),
        "{said}"
    );
}

#[tokio::test(flavor = "current_thread")]
async fn check_names_the_messages_whose_file_is_altered() {
    let mut bench = Bench::new();
    bench.configure(&[account("travail", "Travail")]);
    bench.seed("travail", 4);
    let _daemon = bench.start().await;
    let (ok, said) = run(&bench, &["check"]);
    assert!(ok, "{said}");
    assert_eq!(said, "travail: 4 messages, every file intact.\n");

    // A file the disk altered: message 3's.
    let db = rusqlite::Connection::open_with_flags(
        bench.store_dir("travail").join("store.sqlite"),
        rusqlite::OpenFlags::SQLITE_OPEN_READ_ONLY,
    )
    .unwrap();
    let hash: String = db
        .query_row("SELECT blob FROM messages WHERE id = 3", [], |r| r.get(0))
        .unwrap();
    let blob: PathBuf = bench
        .store_dir("travail")
        .join("blobs")
        .join(&hash[..2])
        .join(format!("{hash}.zst"));
    fs::write(&blob, b"something else").unwrap();

    let (ok, said) = run(&bench, &["check", "travail"]);
    assert!(!ok);
    assert!(
        said.starts_with("travail: 4 messages, 1 damaged (3): "),
        "{said}"
    );
    let state: String = db
        .query_row("SELECT state FROM messages WHERE id = 3", [], |r| r.get(0))
        .unwrap();
    assert_eq!(state, "damaged");
}
