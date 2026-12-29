//! `hocus-owl status` and `hocus-owl check`, the programs as built, on
//! stores of invented mail.

use std::fs;
use std::path::PathBuf;

use owl_link::{CallError, Request, WindowRequest};
use owl_types::Origin;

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

/// What `hocus-owl` printed on its error output, and its exit code.
fn refused(bench: &Bench, args: &[&str]) -> (Option<i32>, String) {
    let out = bench
        .sandbox
        .ours("hocus-owl")
        .args(args)
        .output()
        .expect("hocus-owl runs");
    (
        out.status.code(),
        String::from_utf8_lossy(&out.stderr).into_owned(),
    )
}

/// Section 15: the window replaced the developer commands and the copy's
/// pause; the usage holds the window (alone, and on a `mailto:` link),
/// `status`, `check` and `mcp`.
#[test]
fn the_usage_is_the_window_status_check_and_mcp() {
    let bench = Bench::new();
    let (code, usage) = refused(&bench, &["--help"]);
    assert_eq!(code, Some(2), "{usage}");
    let commands: Vec<&str> = usage
        .lines()
        .map(|l| l.trim_start())
        .map(|l| l.strip_prefix("usage: ").unwrap_or(l))
        .filter_map(|l| l.strip_prefix("hocus-owl "))
        // The window's line: the command alone, then what it does.
        .map(|l| {
            if l.starts_with("  ") {
                ""
            } else {
                l.split(' ').next().unwrap_or(l)
            }
        })
        .collect();
    assert_eq!(
        commands,
        ["", "mailto:…", "status", "check", "mcp"],
        "{usage}"
    );
    assert!(
        !usage.contains("dev") && !usage.contains("pause"),
        "{usage}"
    );
    for gone in [
        &["dev", "search", "travail", "devis"][..],
        &["dev", "add-account", "--help"],
        &["dev", "agents", "travail"],
        &["dev", "set-apart", "travail", "--list"],
        &["copy", "pause", "travail"],
        &["copy", "resume"],
    ] {
        let (code, said) = refused(&bench, gone);
        assert_eq!(code, Some(2), "{gone:?}: {said}");
        assert_eq!(said.trim_end(), usage.trim_end(), "{gone:?}");
    }
}

/// Section 6: a reader the system keeps out of namespaces of its own is
/// said by `status`, once a window told; never by an agent.
#[tokio::test(flavor = "current_thread")]
async fn status_says_a_reader_running_without_its_namespaces() {
    let mut bench = Bench::new();
    bench.configure(&[account("travail", "Travail")]);
    let daemon = bench.start().await;
    let (ok, said) = run(&bench, &["status"]);
    assert!(ok, "{said}");
    // Its own sentence, not the word: the program's path may hold "reader".
    assert!(!said.contains("The window's reader"), "{said}");

    let agent = daemon.connect(Origin::Mcp, Some("secretary")).await;
    match agent
        .call(Request::Window(WindowRequest::ReaderRefused { errno: 1 }))
        .await
    {
        Err(CallError::Answer(problem)) => assert_eq!(problem.code, "not_allowed"),
        other => panic!("an agent said it: {other:?}"),
    }
    let window = daemon.connect(Origin::Window, None).await;
    window
        .call(Request::Window(WindowRequest::ReaderRefused { errno: 1 }))
        .await
        .unwrap();
    let (ok, said) = run(&bench, &["status"]);
    assert!(ok, "{said}");
    assert!(
        said.ends_with(
            "The window's reader runs without namespaces of its own: the system refused them \
             (errno 1). It still holds no network code.\n"
        ),
        "{said}"
    );
    let (ok, json) = run(&bench, &["status", "--json"]);
    assert!(ok && json.contains("\"reader_refused\": 1"), "{json}");
    daemon
        .logged("the window's reader runs without namespaces of its own")
        .await;
}

/// Every command that asks the background process says, when none runs,
/// that none does and how to start it; and fails.
#[test]
fn each_command_says_plainly_that_no_background_process_runs() {
    let bench = Bench::new();
    for args in [
        &["status"][..],
        &["status", "--json"],
        &["status", "--wire"],
        &["check"],
        &["check", "travail"],
    ] {
        let out = bench
            .sandbox
            .ours("hocus-owl")
            .args(args)
            .output()
            .expect("hocus-owl runs");
        // On stderr: a script reading `--json` gets no prose.
        let said = String::from_utf8_lossy(&out.stderr);
        assert_eq!(out.status.code(), Some(1), "{args:?}: {said}");
        assert!(out.stdout.is_empty(), "{args:?}: {:?}", out.stdout);
        assert!(
            said.starts_with("No background process runs (nothing answers at ")
                && said.ends_with("): start hocus-owl-daemon.\n"),
            "{args:?}: {said}"
        );
    }
}

/// What the command cannot read is refused before anything is asked, with
/// its reason in words, and the usage's exit code.
#[test]
fn the_command_refuses_what_it_cannot_read_in_words() {
    let bench = Bench::new();
    let (code, said) = refused(&bench, &["check", "Travail!"]);
    assert_eq!(code, Some(2), "{said}");
    assert_eq!(
        said,
        "hocus-owl: `Travail!` is not an account id: lower-case letters, digits and single \
         dashes, at most 40\n"
    );
    let (code, said) = refused(&bench, &["mcp", "--agent", "my agent"]);
    assert_eq!(code, Some(2), "{said}");
    assert!(
        said.starts_with("hocus-owl mcp: `my agent` is not an agent's name: "),
        "{said}"
    );
    let (code, usage) = refused(&bench, &["--help"]);
    assert_eq!(code, Some(2), "{usage}");
    for wrong in [
        &["status", "--verbose"][..],
        &["check", "travail", "perso"],
        &["mcp"],
        &["mcp", "--agent"],
    ] {
        let (code, said) = refused(&bench, wrong);
        assert_eq!(code, Some(2), "{wrong:?}: {said}");
        assert_eq!(said, usage, "{wrong:?}");
    }
}

/// An account the background process does not know: said in its words,
/// never its code, and the command fails.
#[tokio::test(flavor = "current_thread")]
async fn check_says_an_unknown_account_in_words() {
    let mut bench = Bench::new();
    bench.configure(&[account("travail", "Travail")]);
    let _daemon = bench.start().await;
    let out = bench
        .sandbox
        .ours("hocus-owl")
        .args(["check", "perso"])
        .output()
        .expect("hocus-owl runs");
    let said = String::from_utf8_lossy(&out.stdout);
    assert_eq!(out.status.code(), Some(1), "{said}");
    assert_eq!(said, "perso: There is no account \"perso\" in Hocus Owl.\n");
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
        .pragma_update(None, "user_version", owl_store::schema::LATEST + 1)
        .unwrap();
    let _daemon = bench.start().await;

    let (ok, said) = run(&bench, &["status"]);
    println!("$ hocus-owl status\n{said}");
    assert!(ok, "{said}");
    let all: Vec<&str> = said.lines().collect();
    // The background process first (daily-use.md, section 3.8).
    assert!(
        all[0].starts_with(&format!("Background process {}, PID ", owl_link::VERSION)),
        "{said}"
    );
    let lines = &all[1..];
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
             Hocus Owl"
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
