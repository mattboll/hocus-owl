//! `hocus-owl dev add-account` (copy.md section 11), the temporary developer
//! command, against the background process in the sandbox: the fake GNOME
//! accounts on the private bus, the private keyring, Dovecot behind the
//! proxy's Gmail layer. Both ways add the account, print the survey's facts
//! and start the copy on "y" only; no password in arguments, output, logs
//! or the configuration; a missing GNOME account says what to do.

use std::sync::Arc;
use std::sync::atomic::{AtomicBool, Ordering};
use std::time::Duration;

use owl_bench::{FakeGoa, Gmail, GoaAccount, Locale, Proxy};
use owl_secrets::{Keyring, Secret};
use rustix::process::{Pid, Signal, kill_process};

use crate::common::{Bench, hocus_owl, id};

const ADDRESS: &str = "adalovelace@gmail.com";
/// As the user typed it at Google's sign-in: the dots rule finds it.
const IDENTITY: &str = "Ada.Lovelace@gmail.com";
const GOA_ID: &str = "account_1763000000_0";
/// Gmail's app passwords look like this.
const PASSWORD: &str = "abcd efgh ijkl mnop";
const TEMPORARY: &str = "This developer command is temporary: it is removed in Sprint 5, \
                         replaced by the window's \"Ajouter un compte\".";

fn config(bench: &Bench) -> String {
    std::fs::read_to_string(bench.paths.config_file()).unwrap_or_default()
}

/// The copy's phase and the survey kept in the account's store, read as
/// readers read it.
fn sync_state(bench: &Bench, account: &str) -> (String, Option<String>) {
    let db = rusqlite::Connection::open_with_flags(
        bench.store_dir(account).join(owl_store::DATABASE),
        rusqlite::OpenFlags::SQLITE_OPEN_READ_ONLY,
    )
    .unwrap();
    db.query_row("SELECT phase, survey FROM sync_state", [], |r| {
        Ok((r.get(0)?, r.get(1)?))
    })
    .unwrap()
}

#[test]
fn its_help_names_its_removal_in_sprint_5() {
    let bench = Bench::new();
    let (out, ok) = hocus_owl(&bench, &["dev", "add-account", "--help"], "");
    assert!(ok, "{out}");
    assert!(
        out.contains("it is removed in Sprint 5, replaced by\nthe window's \"Ajouter un compte\""),
        "{out}"
    );
    let (out, ok) = hocus_owl(
        &bench,
        &[
            "dev",
            "add-account",
            "--name",
            "P",
            "--address",
            ADDRESS,
            "--app-password=x",
        ],
        "",
    );
    assert!(!ok);
    assert!(
        out.contains("an app password is never an argument"),
        "{out}"
    );
}

#[tokio::test]
async fn through_gnome_s_accounts_the_copy_starts_on_yes_only() {
    let bench = Bench::new();
    let bus = bench.sandbox.bus();
    let dovecot = bench.sandbox.gmail_dovecot();
    dovecot.seed_fixture("INBOX", "three");
    let goa = FakeGoa::start(&bus, [GoaAccount::google(GOA_ID, IDENTITY)]);
    let proxy = Proxy::gmail(
        dovecot.addr(),
        Gmail::new(Locale::French).tokens(goa.tokens()),
    );
    let imap = proxy.addr().to_string();
    let daemon = bench
        .start_with(&[
            ("DBUS_SESSION_BUS_ADDRESS", bus.address()),
            ("OWL_TEST_IMAP", &imap),
        ])
        .await;
    let add = [
        "dev",
        "add-account",
        "--name",
        "Travail",
        "--address",
        ADDRESS,
    ];

    let (out, ok) = hocus_owl(&bench, &add, "n\n");
    assert!(ok, "{out}\n{}", daemon.log());
    assert!(out.starts_with(TEMPORARY), "{out}");
    let store = bench.store_dir("travail");
    for said in [
        "Before copying Travail (adalovelace@gmail.com):",
        "What:      3 messages,",
        "from All Mail and the Trash.",
        &format!("Where:     {}, on a disk with ", store.display()),
        "How long:  the last 30 days first (3 messages, ",
        "): under an hour; everything: under an hour, at most 2 GB a day.",
        "Gmail:     nothing changes there; the copy only reads.",
        "Start the copy? [y/N] ",
        "Nothing is copied. Travail stays added, its copy waiting",
    ] {
        assert!(out.contains(said), "\"{said}\" not in:\n{out}");
    }
    assert!(!daemon.log().contains("copy started"), "{}", daemon.log());
    let written = config(&bench);
    for line in [
        "id = \"travail\"",
        "name = \"Travail\"",
        "address = \"adalovelace@gmail.com\"",
        "sign-in = \"goa\"",
        &format!("goa-account = \"{GOA_ID}\""),
    ] {
        assert!(written.contains(line), "\"{line}\" not in:\n{written}");
    }
    assert!(
        store.join(owl_store::DATABASE).exists(),
        "its store is open"
    );

    // Again, and "y": the same account, its copy started.
    let (out, ok) = hocus_owl(&bench, &add, "y\n");
    assert!(ok, "{out}\n{}", daemon.log());
    assert!(out.starts_with(TEMPORARY), "{out}");
    assert!(out.contains("Travail's copy is started."), "{out}");
    daemon.logged("copy started").await;
    assert_ne!(
        sync_state(&bench, "travail").0,
        "not_started",
        "kept in the store"
    );
    assert_eq!(config(&bench).matches("[[account]]").count(), 1);

    // Once more: nothing to ask.
    let (out, ok) = hocus_owl(&bench, &add, "");
    assert!(ok, "{out}\n{}", daemon.log());
    assert!(out.contains("Travail's copy has started already."), "{out}");
    assert!(!out.contains("Start the copy?"), "{out}");
    let status = daemon
        .connect(owl_types::Origin::Cli, None)
        .await
        .status()
        .await
        .unwrap();
    assert_eq!(status.accounts.len(), 1);
    assert_eq!(status.accounts[0].id, id("travail"));
    assert!(!daemon.log().contains(ADDRESS), "{}", daemon.log());
}

#[tokio::test]
async fn with_an_app_password_never_shown_nor_logged() {
    let bench = Bench::new();
    let keyring = bench.sandbox.keyring().await;
    let bus = keyring.bus();
    let dovecot = bench.sandbox.gmail_dovecot();
    dovecot.seed_fixture("INBOX", "three");
    let proxy = Proxy::gmail(
        dovecot.addr(),
        Gmail::new(Locale::French).app_password(ADDRESS, PASSWORD),
    );
    let imap = proxy.addr().to_string();
    let daemon = bench
        .start_with(&[
            ("DBUS_SESSION_BUS_ADDRESS", bus.address()),
            ("OWL_TEST_IMAP", &imap),
        ])
        .await;
    let add = [
        "dev",
        "add-account",
        "--name",
        "Perso",
        "--address",
        ADDRESS,
        "--app-password",
        "--presence",
        "on-demand",
    ];

    // A wrong one: Gmail's refusal, nothing added.
    let (out, ok) = hocus_owl(&bench, &add, "not-the-app-password\n");
    assert!(!ok, "{out}");
    assert!(
        out.contains(
            "Gmail refused the app password of adalovelace@gmail.com. Changing the account's \
             password revokes them: create a new one."
        ),
        "{out}"
    );
    assert_eq!(config(&bench), "", "nothing written");

    let (out, ok) = hocus_owl(&bench, &add, &format!("{PASSWORD}\ny\n"));
    assert!(ok, "{out}\n{}", daemon.log());
    assert!(out.starts_with(TEMPORARY), "{out}");
    assert!(
        out.contains("App password for adalovelace@gmail.com (not shown): "),
        "{out}"
    );
    assert!(out.contains("What:      3 messages,"), "{out}");
    assert!(out.contains("Perso's copy is started."), "{out}");
    daemon.logged("copy started").await;
    assert_ne!(sync_state(&bench, "perso").0, "not_started");

    let written = config(&bench);
    assert!(written.contains("sign-in = \"app-password\""), "{written}");
    assert!(written.contains("presence = \"on-demand\""), "{written}");
    let kept = Keyring::on(bus.connection().await)
        .app_password(&id("perso"))
        .await
        .unwrap();
    assert_eq!(kept, Some(Secret::new(PASSWORD)), "kept in the keyring");
    for (place, text) in [
        ("the output", &out),
        ("the log", &daemon.log()),
        ("the configuration", &written),
    ] {
        for secret in [PASSWORD, "not-the-app-password"] {
            assert!(!text.contains(secret), "the password in {place}:\n{text}");
        }
    }
}

#[tokio::test]
async fn a_missing_gnome_account_says_what_to_do() {
    let bench = Bench::new();
    let bus = bench.sandbox.bus();
    let _goa = FakeGoa::start(&bus, [GoaAccount::google("account_2", "bruno@gmail.com")]);
    // Nothing listens there: no server may be reached.
    let daemon = bench
        .start_with(&[
            ("DBUS_SESSION_BUS_ADDRESS", bus.address()),
            ("OWL_TEST_IMAP", "127.0.0.1:1"),
        ])
        .await;
    let (out, ok) = hocus_owl(
        &bench,
        &[
            "dev",
            "add-account",
            "--name",
            "Travail",
            "--address",
            ADDRESS,
        ],
        "y\n",
    );
    assert!(!ok, "{out}");
    assert!(out.starts_with(TEMPORARY), "{out}");
    assert!(
        out.contains(
            "adalovelace@gmail.com is not in GNOME's online accounts. Add it there first: \
             GNOME's Settings, Online Accounts, Google. Outside GNOME, open them with \
             `XDG_CURRENT_DESKTOP=GNOME gnome-control-center online-accounts`."
        ),
        "{out}"
    );
    assert!(!out.contains("Start the copy?"), "{out}");
    assert_eq!(config(&bench), "", "nothing written");
    assert!(!daemon.log().contains("copy started"));
}

/// One writer a store: the configuration read again (SIGHUP, here many
/// times a millisecond) while an account is added never opens its store
/// a second time, nor drops the account it is adding.
#[tokio::test]
async fn reading_the_configuration_again_while_adding_opens_the_store_once() {
    let bench = Bench::new();
    let bus = bench.sandbox.bus();
    let dovecot = bench.sandbox.gmail_dovecot();
    dovecot.seed_fixture("INBOX", "three");
    let goa = FakeGoa::start(&bus, [GoaAccount::google(GOA_ID, IDENTITY)]);
    let proxy = Proxy::gmail(
        dovecot.addr(),
        Gmail::new(Locale::French).tokens(goa.tokens()),
    );
    let imap = proxy.addr().to_string();
    let daemon = bench
        .start_with(&[
            ("DBUS_SESSION_BUS_ADDRESS", bus.address()),
            ("OWL_TEST_IMAP", &imap),
        ])
        .await;
    let pid = Pid::from_raw(daemon.pid() as i32).unwrap();
    let adding = Arc::new(AtomicBool::new(true));
    let hangups = {
        let adding = Arc::clone(&adding);
        std::thread::spawn(move || {
            while adding.load(Ordering::Relaxed) {
                kill_process(pid, Signal::HUP).unwrap();
                std::thread::sleep(Duration::from_micros(500));
            }
        })
    };
    let add = [
        "dev",
        "add-account",
        "--name",
        "Travail",
        "--address",
        ADDRESS,
    ];
    let (out, ok) = hocus_owl(&bench, &add, "n\n");
    adding.store(false, Ordering::Relaxed);
    hangups.join().unwrap();
    assert!(ok, "{out}\n{}", daemon.log());

    daemon.logged("configuration read again").await;
    let log = daemon.log();
    let opened = log
        .lines()
        .filter(|l| l.contains("store open") && l.contains("account=travail"))
        .count();
    assert_eq!(opened, 1, "{log}");
    let client = daemon.connect(owl_types::Origin::Cli, None).await;
    let status = client.status().await.unwrap();
    assert_eq!(status.accounts.len(), 1, "{log}");
}
