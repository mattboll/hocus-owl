//! Adding an account in one request (`add_account` with the address and
//! the sign-in at once, the form Sprint 3's command used and the link
//! keeps), against the background process in the sandbox: the fake GNOME
//! accounts on the private bus, the private keyring, Dovecot behind the
//! proxy's Gmail layer. Both ways add the account with the survey's facts
//! and copy nothing before `start_copy`; no password in logs or the
//! configuration; a missing GNOME account says what to do. The window's
//! way (`try_sign_in`, then `add_account` from its attempt) is
//! `window::`'s, but for a plain account's submission server and user,
//! kept as tried (opening.md section 3.3).

use std::sync::Arc;
use std::sync::atomic::{AtomicBool, Ordering};
use std::time::Duration;

use owl_bench::{Act, FakeGoa, Gmail, GoaAccount, Locale, Proxy, Smtp, SmtpSetup, Step};
use owl_config::{Presence, SignInMethod, SmtpTls};
use owl_link::{
    AccountRequest, AddAccount, AddAccountAnswer, AppPassword, CallError, Client, Problem, Request,
    TrySignInAnswer,
};
use owl_secrets::{Keyring, Secret};
use owl_types::Origin;
use rustix::process::{Pid, Signal, kill_process};

use crate::common::{Bench, Daemon, id};

const ADDRESS: &str = "_adalovelace@gmail.com";
/// As the user typed it at Google's sign-in: the dots rule finds it.
const IDENTITY: &str = "_Ada.Lovelace@gmail.com";
const GOA_ID: &str = "account_1763000000_0";
/// Gmail's app passwords look like this.
const PASSWORD: &str = "abcd efgh ijkl mnop";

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

/// `name` added in one request, through GNOME's accounts or with
/// `app_password`.
async fn add(
    client: &Client,
    name: &str,
    presence: Presence,
    app_password: Option<&str>,
) -> Result<AddAccountAnswer, CallError> {
    let sign_in = match app_password {
        Some(_) => SignInMethod::AppPassword,
        None => SignInMethod::Goa,
    };
    client
        .add_account(
            name,
            ADDRESS,
            sign_in,
            presence,
            app_password.map(AppPassword::new),
        )
        .await
}

fn refusal(result: Result<AddAccountAnswer, CallError>, daemon: &Daemon) -> Problem {
    match result {
        Err(CallError::Answer(problem)) => problem,
        other => panic!("not refused: {other:?}\n{}", daemon.log()),
    }
}

#[tokio::test]
async fn through_gnome_s_accounts_nothing_is_copied_before_start_copy() {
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
    let client = daemon.connect(Origin::Cli, None).await;

    let added = add(&client, "Travail", Presence::Notify, None)
        .await
        .unwrap_or_else(|e| panic!("not added: {e}\n{}", daemon.log()));
    let store = bench.store_dir("travail");
    assert_eq!(added.account, id("travail"));
    assert_eq!(added.store, store);
    assert!(!added.started);
    // The survey's facts, "Avant de copier"'s: All Mail and the Trash.
    assert!(added.facts.gmail);
    assert_eq!(added.facts.messages, 3);
    assert_eq!(added.facts.recent_messages, 3);
    assert!(!daemon.log().contains("copy started"), "{}", daemon.log());
    let written = config(&bench);
    for line in [
        "id = \"travail\"",
        "name = \"Travail\"",
        "address = \"_adalovelace@gmail.com\"",
        "sign-in = \"goa\"",
        &format!("goa-account = \"{GOA_ID}\""),
    ] {
        assert!(written.contains(line), "\"{line}\" not in:\n{written}");
    }
    assert!(
        store.join(owl_store::DATABASE).exists(),
        "its store is open"
    );
    assert_eq!(sync_state(&bench, "travail").0, "not_started");

    // Added again: the same account. Then the user's go.
    let again = add(&client, "Travail", Presence::Notify, None)
        .await
        .unwrap();
    assert_eq!(again.account, id("travail"));
    let started = client.start_copy(id("travail")).await.unwrap();
    assert_eq!(
        started.words,
        "Travail's copy is started. `hocus-owl status` follows it."
    );
    daemon.logged("copy started").await;
    assert_ne!(
        sync_state(&bench, "travail").0,
        "not_started",
        "kept in the store"
    );
    assert_eq!(config(&bench).matches("[[account]]").count(), 1);

    // Once more: nothing to ask.
    let again = add(&client, "Travail", Presence::Notify, None)
        .await
        .unwrap();
    assert!(again.started);
    let status = client.status().await.unwrap();
    assert_eq!(status.accounts.len(), 1);
    assert_eq!(status.accounts[0].id, id("travail"));
    assert!(!daemon.log().contains(ADDRESS), "{}", daemon.log());
}

#[tokio::test]
async fn with_an_app_password_never_logged_nor_written_but_to_the_keyring() {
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
    let client = daemon.connect(Origin::Cli, None).await;

    // A wrong one: Gmail's refusal, nothing added.
    let wrong = add(
        &client,
        "Perso",
        Presence::OnDemand,
        Some("not-the-app-password"),
    )
    .await;
    assert_eq!(
        refusal(wrong, &daemon).words,
        "Gmail refused the app password of _adalovelace@gmail.com. Changing the account's \
         password revokes them: create a new one."
    );
    assert_eq!(config(&bench), "", "nothing written");

    let added = add(&client, "Perso", Presence::OnDemand, Some(PASSWORD))
        .await
        .unwrap_or_else(|e| panic!("not added: {e}\n{}", daemon.log()));
    assert_eq!(added.facts.messages, 3);
    client.start_copy(id("perso")).await.unwrap();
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
    for (place, text) in [("the log", &daemon.log()), ("the configuration", &written)] {
        for secret in [PASSWORD, "not-the-app-password"] {
            assert!(!text.contains(secret), "the password in {place}:\n{text}");
        }
    }
}

#[tokio::test]
async fn a_missing_gnome_account_says_what_to_do() {
    let bench = Bench::new();
    let bus = bench.sandbox.bus();
    let _goa = FakeGoa::start(&bus, [GoaAccount::google("account_2", "_bruno@gmail.com")]);
    // Nothing listens there: no server may be reached.
    let daemon = bench
        .start_with(&[
            ("DBUS_SESSION_BUS_ADDRESS", bus.address()),
            ("OWL_TEST_IMAP", "127.0.0.1:1"),
        ])
        .await;
    let client = daemon.connect(Origin::Cli, None).await;
    let missing = add(&client, "Travail", Presence::Notify, None).await;
    assert_eq!(
        refusal(missing, &daemon).words,
        "_adalovelace@gmail.com is not in GNOME's online accounts. Add it there first: \
         GNOME's Settings, Online Accounts, Google. Outside GNOME, open them with \
         `XDG_CURRENT_DESKTOP=GNOME gnome-control-center online-accounts`. Then add the \
         account here again, or sign in with an app password instead."
    );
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
    let client = daemon.connect(Origin::Cli, None).await;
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
    let added = add(&client, "Travail", Presence::Notify, None).await;
    adding.store(false, Ordering::Relaxed);
    hangups.join().unwrap();
    added.unwrap_or_else(|e| panic!("not added: {e}\n{}", daemon.log()));

    daemon.logged("configuration read again").await;
    let log = daemon.log();
    let opened = log
        .lines()
        .filter(|l| l.contains("store open") && l.contains("account=travail"))
        .count();
    assert_eq!(opened, 1, "{log}");
    let status = client.status().await.unwrap();
    assert_eq!(status.accounts.len(), 1, "{log}");
}

/// `try_sign_in` for a plain server, the window's way.
fn plain(address: &str, smtp: Option<&str>) -> Request {
    let domain = address.rsplit_once('@').map_or("", |(_, d)| d);
    Request::Account(AccountRequest::TrySignIn {
        address: address.to_owned(),
        sign_in: SignInMethod::AppPassword,
        goa_account: None,
        server: Some(format!("imap.{domain}:993")),
        app_password: Some(AppPassword::new(owl_bench::PASSWORD)),
        smtp: smtp.map(str::to_owned),
        smtp_tls: smtp.map(|_| SmtpTls::Starttls),
        user: Some(owl_bench::USER.to_owned()),
    })
}

/// A plain account added the window's way (opening.md section 3.3): its
/// submission server tried before the attempt is held, refused in words
/// when it offers no TLS, nothing written then; kept with how its TLS
/// begins, and the name it signs in with, once added; with none given,
/// the one found from the address (the IMAP host's `smtp.` on 465, then
/// 587), as `find_server` finds it.
#[tokio::test]
async fn a_plain_account_keeps_its_submission_server_and_its_user() {
    let bench = Bench::new();
    let keyring = bench.sandbox.keyring().await;
    let bus = keyring.bus();
    let dovecot = bench.sandbox.dovecot();
    let dns = bench.sandbox.root().join("dns.json");
    std::fs::write(&dns, r#"{"mx": {"club.example": ["mx.club.example."]}}"#).unwrap();
    let smtp = Smtp::start(SmtpSetup {
        tls: owl_bench::SmtpTls::StartTls,
        ..SmtpSetup::default()
    });
    let certificate = bench.sandbox.root().join("smtp.der");
    std::fs::write(&certificate, smtp.certificate_der()).unwrap();
    let (imap, submission) = (dovecot.addr().to_string(), smtp.addr().to_string());
    let daemon = bench
        .start_with(&[
            ("DBUS_SESSION_BUS_ADDRESS", bus.address()),
            ("OWL_TEST_DNS", dns.to_str().unwrap()),
            ("OWL_TEST_IMAP", &imap),
            ("OWL_TEST_SMTP", &submission),
            ("OWL_TEST_SMTP_CERT", certificate.to_str().unwrap()),
        ])
        .await;
    let window = daemon.connect(Origin::Window, None).await;

    // No STARTTLS on 587, then no TLS from the first byte either: refused,
    // nothing written.
    smtp.script(
        Step::Ehlo,
        Act::Answer("250-owl-bench at your service\r\n250 AUTH PLAIN".to_owned()),
    );
    let refused = match window
        .call(plain(
            "tresorier@club.example",
            Some("smtp.club.example:587"),
        ))
        .await
    {
        Err(CallError::Answer(problem)) => problem,
        other => panic!("not refused: {other:?}\n{}", daemon.log()),
    };
    assert_eq!(refused.code, "smtp_no_tls", "{refused}");
    assert!(refused.words.contains("smtp.club.example:587"), "{refused}");
    assert_eq!(config(&bench), "");

    // Offered: kept, with its TLS and the user.
    let tried: TrySignInAnswer = window
        .typed(plain(
            "tresorier@club.example",
            Some("smtp.club.example:587"),
        ))
        .await
        .unwrap_or_else(|e| panic!("refused: {e}\n{}", daemon.log()));
    let added: AddAccountAnswer = window
        .typed(Request::Account(AccountRequest::AddAccount(
            AddAccount::Attempt {
                attempt: tried.attempt,
                name: "Club".to_owned(),
                colour: None,
                presence: Presence::Window,
            },
        )))
        .await
        .unwrap();
    assert_eq!(added.account, id("club"));
    let written = config(&bench);
    for line in [
        "provider = \"imap\"",
        "imap = \"imap.club.example:993\"",
        "smtp = \"smtp.club.example:587\"",
        "smtp-tls = \"starttls\"",
        "user = \"owl\"",
    ] {
        assert!(written.contains(line), "{line}\n{written}");
    }

    // None given: found from the address, 465 tried first.
    let tried: TrySignInAnswer = window
        .typed(plain("ada@elsewhere.example", None))
        .await
        .unwrap_or_else(|e| panic!("refused: {e}\n{}", daemon.log()));
    let _: AddAccountAnswer = window
        .typed(Request::Account(AccountRequest::AddAccount(
            AddAccount::Attempt {
                attempt: tried.attempt,
                name: "Ailleurs".to_owned(),
                colour: None,
                presence: Presence::Window,
            },
        )))
        .await
        .unwrap();
    let written = config(&bench);
    assert!(
        written.contains("smtp = \"smtp.elsewhere.example:587\"")
            && written.matches("smtp-tls = \"starttls\"").count() == 2,
        "{written}"
    );
    assert!(!smtp.lines().iter().any(|l| l.line.starts_with("AUTH")));
    assert!(!daemon.log().contains(owl_bench::PASSWORD));
    daemon.stop().await;
}
