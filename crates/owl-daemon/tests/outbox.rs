//! The background process sends its accounts' outboxes (writing.md
//! sections 6 and 12; ticket 7.7): a Gmail account, copied through the
//! proxy's Gmail layer, submits to the tests' responder (`OWL_TEST_SMTP`,
//! trusted by `OWL_TEST_SMTP_CERT` alone), which files the message into
//! Sent as Gmail does. An entry written while the daemon was stopped is
//! held again for the whole delay once it runs, given once, found in All
//! Mail, and its SMTP verbs are counted by `hocus-owl status --wire`.
//!
//! A send stuck while the window is closed (daily-use.md, section 5.4;
//! #142), with the notification server faked on the bench's bus: refused,
//! or not found in All Mail after a cut, told once, whatever the account's
//! mode; queued, deferred or found, never; held back by a window on its
//! account; closed when the entry moves on; its click opens Boîte d'envoi
//! on it.

use std::fs;
use std::os::unix::fs::PermissionsExt;
use std::process::Stdio;
use std::time::{Duration, Instant};

use owl_bench::{
    Act, FakeGoa, Gmail, GoaAccount, Locale, PrivateBus, Proxy, Smtp, SmtpSetup, Step,
};
use owl_config::{Presence, SignInMethod};
use owl_link::{Client, DraftFieldsLine, Event, OutboxAction, ShowPlace, SyncState};
use owl_store::{
    Audience, DraftFields, NewDraft, NewSend, Options, Pace, Person, Rights, Store, Who,
};
use owl_types::{AgentsDo, DraftId, DraftMode, Origin, OutboxId, OutboxState, SentCopy};

use crate::common::{Bench, Daemon, id};
use crate::notifications::{Call, Notified, Server};

const ADDRESS: &str = "_adalovelace@gmail.com";
const IDENTITY: &str = "_Ada.Lovelace@gmail.com";
const GOA_ID: &str = "account_1763000000_0";
const BOB: &str = "bob@example.org";
/// Envoyer's undo delay, which the background process does not shorten.
const HOLD: Duration = Duration::from_secs(10);
const PATIENCE: Duration = Duration::from_secs(90);

fn message(message_id: &str) -> Vec<u8> {
    format!(
        "From: Ada Lovelace <{ADDRESS}>\r\nTo: {BOB}\r\nSubject: Compte rendu\r\n\
         Message-ID: <{message_id}>\r\nDate: Mon, 23 Nov 2026 09:00:00 +0100\r\n\
         MIME-Version: 1.0\r\nContent-Type: text/plain; charset=utf-8\r\n\r\nLe point.\r\n"
    )
    .into_bytes()
}

/// Envoyer, written into the stopped daemon's store as the window's
/// `send` writes it: the draft, its bytes, the entry held.
fn envoyer(bench: &Bench, message_id: &str) -> owl_types::OutboxId {
    let mut store = Store::open(
        &bench.store_dir("travail"),
        &id("travail"),
        Options::default(),
    )
    .expect("the store opens");
    let person = |address: &str| Person {
        name: None,
        address: address.to_owned(),
    };
    let fields = DraftFields {
        to: vec![person(BOB)],
        subject: "Compte rendu".to_owned(),
        text: "Le point.".to_owned(),
        ..DraftFields::default()
    };
    let draft = store
        .create_draft(
            &Who::user(),
            &NewDraft {
                mode: DraftMode::New,
                conversation: None,
                answered: None,
                from: person(ADDRESS),
                fields: fields.clone(),
                in_reply_to: None,
                references: Vec::new(),
            },
            &Rights {
                account: "Travail",
                agents_on: false,
                agents_do: AgentsDo::Read,
                agents_read: &Audience::User,
            },
            &mut Pace::new(),
            Instant::now(),
        )
        .unwrap()
        .draft;
    let bytes = message(message_id);
    store
        .enqueue(
            draft,
            &NewSend {
                fields: &fields,
                message_id,
                bytes: &bytes,
                with_bcc: None,
                from: ADDRESS,
                recipients: &[BOB.to_owned()],
                sent_copy: SentCopy::ServerSaves,
            },
        )
        .unwrap()
        .0
}

pub(crate) fn state_of(bench: &Bench, entry: owl_types::OutboxId) -> OutboxState {
    let db = rusqlite::Connection::open_with_flags(
        bench.store_dir("travail").join(owl_store::DATABASE),
        rusqlite::OpenFlags::SQLITE_OPEN_READ_ONLY,
    )
    .unwrap();
    let state: String = db
        .query_row("SELECT state FROM outbox WHERE id = ?1", [entry.0], |r| {
            r.get(0)
        })
        .unwrap();
    OutboxState::parse(&state).unwrap()
}

#[tokio::test]
async fn a_send_left_held_goes_once_after_the_whole_hold_and_status_counts_its_verbs() {
    let bench = Bench::new();
    let bus = bench.sandbox.bus();
    let dovecot = bench.sandbox.gmail_dovecot();
    let goa = FakeGoa::start(&bus, [GoaAccount::google(GOA_ID, IDENTITY)]);
    let proxy = Proxy::gmail(
        dovecot.addr(),
        Gmail::new(Locale::French).tokens(goa.tokens()),
    );
    let smtp = Smtp::gmail(
        SmtpSetup {
            tokens: goa.tokens().clone(),
            ..SmtpSetup::default()
        },
        &proxy,
        &dovecot,
    );
    let certificate = bench.sandbox.root().join("smtp.der");
    std::fs::write(&certificate, smtp.certificate_der()).unwrap();
    let (imap, submission) = (proxy.addr().to_string(), smtp.addr().to_string());
    let certificate = certificate.to_string_lossy().into_owned();
    let vars = [
        ("DBUS_SESSION_BUS_ADDRESS", bus.address()),
        ("OWL_TEST_IMAP", imap.as_str()),
        ("OWL_TEST_SMTP", submission.as_str()),
        ("OWL_TEST_SMTP_CERT", certificate.as_str()),
    ];
    let daemon = bench.start_with(&vars).await;
    let client = daemon.connect(Origin::Cli, None).await;
    client
        .add_account(
            "Travail",
            ADDRESS,
            SignInMethod::Goa,
            Presence::Notify,
            None,
        )
        .await
        .unwrap_or_else(|e| panic!("not added: {e}\n{}", daemon.log()));
    client.start_copy(id("travail")).await.unwrap();
    let deadline = Instant::now() + PATIENCE;
    loop {
        let status = client.status().await.unwrap();
        let sync = status.accounts[0].sync.clone().unwrap();
        if sync.state == SyncState::UpToDate {
            break;
        }
        assert!(
            Instant::now() < deadline,
            "never up to date\n{}",
            daemon.log()
        );
        tokio::time::sleep(Duration::from_millis(50)).await;
    }
    drop(client);
    daemon.stop().await;

    let message_id = "4f1c2a@mail.gmail.example";
    let entry = envoyer(&bench, message_id);
    let started = Instant::now();
    let daemon = bench.start_with(&vars).await;
    let deadline = Instant::now() + PATIENCE;
    while state_of(&bench, entry) != OutboxState::Sent {
        assert!(
            Instant::now() < deadline,
            "not sent: {}\n{}",
            state_of(&bench, entry),
            daemon.log()
        );
        tokio::time::sleep(Duration::from_millis(100)).await;
    }
    let received = smtp.messages();
    assert_eq!(received.len(), 1, "{received:#?}");
    assert_eq!(received[0].bytes, message(message_id));
    assert!(
        received[0].at >= started + HOLD,
        "not held again for the whole delay"
    );
    assert!(
        !proxy.commands().iter().any(|c| c.verb == "APPEND"),
        "an APPEND on Gmail"
    );

    let out = bench
        .sandbox
        .ours("hocus-owl")
        .args(["status", "--wire"])
        .stdin(Stdio::null())
        .output()
        .unwrap();
    let said = String::from_utf8_lossy(&out.stdout);
    println!("$ hocus-owl status --wire\n{said}");
    assert!(out.status.success(), "{said}");
    for verb in [
        "SMTP MAIL 1",
        "SMTP RCPT 1",
        "SMTP DATA 1",
        "SMTP MESSAGE 1",
    ] {
        assert!(said.contains(verb), "{verb}: {said}");
    }
    assert!(said.contains("  Refused: none.\n"), "{said}");
    assert!(!daemon.log().contains(BOB), "{}", daemon.log());
    daemon.stop().await;
}

const TRAVAIL: &str = "_ada.travail@gmail.com";
const PERSO: &str = "_ada.perso@gmail.com";
/// Longer than a look (once a second) after a move.
const SETTLE: Duration = Duration::from_millis(2_500);
/// A send perhaps sent is looked for in All Mail this many seconds.
const CHECK_FOR: &str = "3";

/// Gmail's accounts through the Gmail layer, its submission server the
/// responder, the notification server faked.
struct Post<'s, 'b> {
    bus: &'b PrivateBus<'s>,
    proxy: &'b Proxy,
    smtp: Smtp<'b>,
    certificate: String,
}

/// GNOME's accounts for `addresses`, and the Gmail layer taking their
/// tokens.
fn gnome<'b>(
    bus: &'b PrivateBus<'_>,
    dovecot: &owl_bench::Dovecot<'_>,
    addresses: &[&str],
) -> (FakeGoa<'b>, Proxy) {
    let goa = FakeGoa::start(
        bus,
        addresses
            .iter()
            .enumerate()
            .map(|(n, a)| GoaAccount::google(&format!("account_1763000000_{n}"), a)),
    );
    let proxy = Proxy::gmail(
        dovecot.addr(),
        Gmail::new(Locale::French).tokens(goa.tokens()),
    );
    (goa, proxy)
}

fn post<'s, 'b>(
    bench: &'s Bench,
    bus: &'b PrivateBus<'s>,
    dovecot: &'b owl_bench::Dovecot<'s>,
    goa: &FakeGoa<'_>,
    proxy: &'b Proxy,
) -> Post<'s, 'b> {
    let smtp = Smtp::gmail(
        SmtpSetup {
            tokens: goa.tokens().clone(),
            ..SmtpSetup::default()
        },
        proxy,
        dovecot,
    );
    let certificate = bench.sandbox.root().join("smtp.der");
    fs::write(&certificate, smtp.certificate_der()).unwrap();
    Post {
        bus,
        proxy,
        smtp,
        certificate: certificate.to_string_lossy().into_owned(),
    }
}

impl Post<'_, '_> {
    /// The daemon, speaking French, its sends looked for 3 s, with `vars`.
    async fn daemon(&self, bench: &Bench, vars: &[(&str, &str)]) -> Daemon {
        let (imap, submission) = (self.proxy.addr().to_string(), self.smtp.addr().to_string());
        let mut all = vec![
            ("DBUS_SESSION_BUS_ADDRESS", self.bus.address()),
            ("OWL_TEST_IMAP", imap.as_str()),
            ("OWL_TEST_SMTP", submission.as_str()),
            ("OWL_TEST_SMTP_CERT", self.certificate.as_str()),
            ("OWL_TEST_CHECK_FOR", CHECK_FOR),
            ("LANG", "fr_FR.UTF-8"),
        ];
        all.extend_from_slice(vars);
        bench.start_with(&all).await
    }
}

/// Each account added and copied, up to date.
async fn copied_all(daemon: &Daemon, accounts: &[(&str, &str, Presence)]) {
    let user = daemon.connect(Origin::Cli, None).await;
    for (name, address, presence) in accounts {
        let added = user
            .add_account(name, address, SignInMethod::Goa, *presence, None)
            .await
            .unwrap_or_else(|e| panic!("{name} not added: {e}\n{}", daemon.log()));
        user.start_copy(added.account).await.unwrap();
    }
    let deadline = Instant::now() + PATIENCE;
    loop {
        let status = user.status().await.unwrap();
        let done = status.accounts.len() == accounts.len()
            && status
                .accounts
                .iter()
                .all(|a| a.sync.as_ref().map(|s| s.state) == Some(SyncState::UpToDate));
        if done {
            return;
        }
        assert!(
            Instant::now() < deadline,
            "never up to date\n{}",
            daemon.log()
        );
        tokio::time::sleep(Duration::from_millis(50)).await;
    }
}

/// Envoyer from `window`: a new message to `name <address>`.
async fn envoyer_to(window: &Client, account: &str, name: &str, address: &str) -> OutboxId {
    let opened = window
        .draft_open(id(account), DraftMode::New, None, None, None, None)
        .await
        .unwrap();
    let draft = DraftId(opened.draft);
    let fields = DraftFieldsLine {
        to: vec![owl_link::Person {
            name: Some(name.to_owned()),
            address: address.to_owned(),
        }],
        subject: "Compte rendu".to_owned(),
        text: "Le point de la semaine.".to_owned(),
        ..DraftFieldsLine::default()
    };
    window.draft_save(id(account), draft, fields).await.unwrap();
    OutboxId(window.send(id(account), draft).await.unwrap().entry)
}

fn entry_state(bench: &Bench, account: &str, entry: OutboxId) -> OutboxState {
    let db = rusqlite::Connection::open_with_flags(
        bench.store_dir(account).join(owl_store::DATABASE),
        rusqlite::OpenFlags::SQLITE_OPEN_READ_ONLY,
    )
    .unwrap();
    let state: String = db
        .query_row("SELECT state FROM outbox WHERE id = ?1", [entry.0], |r| {
            r.get(0)
        })
        .unwrap();
    OutboxState::parse(&state).unwrap()
}

async fn until_state(
    daemon: &Daemon,
    bench: &Bench,
    account: &str,
    entry: OutboxId,
    state: OutboxState,
) {
    let deadline = Instant::now() + PATIENCE;
    while entry_state(bench, account, entry) != state {
        assert!(
            Instant::now() < deadline,
            "entry {} never {state}: {}\n{}",
            entry.0,
            entry_state(bench, account, entry),
            daemon.log()
        );
        tokio::time::sleep(Duration::from_millis(100)).await;
    }
}

/// No notification within [`SETTLE`] beyond the `n` sent.
async fn no_more(server: &Server, daemon: &Daemon, n: usize) {
    tokio::time::sleep(SETTLE).await;
    assert_eq!(
        server.notified().len(),
        n,
        "{:#?}\n{}",
        server.calls(),
        daemon.log()
    );
}

/// Never an address, nor the server's own words, in a notification or in
/// the daemon's log.
fn private(daemon: &Daemon, notes: &[Notified]) {
    for note in notes {
        for said in [&note.summary, &note.body] {
            for word in ["@", "5.1.1", "Recipient", "4.3.0"] {
                assert!(!said.contains(word), "\"{word}\" in {note:#?}");
            }
        }
    }
    let log = daemon.log();
    for word in [
        "example.org",
        "gmail.com",
        "Lenoir",
        "Garnier",
        "Compte rendu",
    ] {
        assert!(!log.contains(word), "the log holds \"{word}\":\n{log}");
    }
}

/// The test's window: a script that says how it was started.
fn window_program(bench: &Bench) -> (std::path::PathBuf, std::path::PathBuf) {
    let program = bench.sandbox.root().join("window");
    fs::write(
        &program,
        "#!/bin/sh\necho \"started $* token=$XDG_ACTIVATION_TOKEN\" >> \"$HOME/window.log\"\n",
    )
    .unwrap();
    fs::set_permissions(&program, fs::Permissions::from_mode(0o700)).unwrap();
    (program, bench.sandbox.home().join("window.log"))
}

/// Section 5.4, no window connected, on an account "Dans la fenêtre
/// seulement" (a send is never on demand): a 550 at `RCPT` and a cut
/// after the dot not found in All Mail each told once, in plain words;
/// a cut after the dot found, and a 451, never. Renvoyer closes its
/// notification, and one not found again is told again; a click with no
/// window starts it on Boîte d'envoi, the entry first; a restart tells
/// nothing twice.
#[tokio::test(flavor = "current_thread")]
async fn a_send_refused_or_not_found_is_told_once_with_no_window() {
    let bench = Bench::new();
    let bus = bench.sandbox.bus();
    let dovecot = bench.sandbox.gmail_dovecot();
    let (goa, proxy) = gnome(&bus, &dovecot, &[TRAVAIL]);
    let post = post(&bench, &bus, &dovecot, &goa, &proxy);
    let server = Server::start(&bus, true).await;
    let (program, log) = window_program(&bench);
    let program = program.to_string_lossy().into_owned();
    let vars = [("OWL_TEST_WINDOW", program.as_str())];
    let daemon = post.daemon(&bench, &vars).await;
    copied_all(&daemon, &[("Travail", TRAVAIL, Presence::Window)]).await;

    let smtp = &post.smtp;
    smtp.script_where(
        Step::Rcpt,
        "refuse@example.org",
        Act::Answer("550 5.1.1 <refuse@example.org>: Recipient address rejected".to_owned()),
    );
    smtp.script_where(Step::Dot, "lost@example.org", Act::Cut);
    smtp.script_where(Step::Dot, "kept@example.org", Act::CutKept);
    smtp.script_where(
        Step::Rcpt,
        "later@example.org",
        Act::Answer("451 4.3.0 Try again later".to_owned()),
    );
    let window = daemon.connect(Origin::Window, None).await;
    let refused = envoyer_to(&window, "travail", "Gérard Lenoir", "refuse@example.org").await;
    let lost = envoyer_to(&window, "travail", "Sophie Garnier", "lost@example.org").await;
    let kept = envoyer_to(&window, "travail", "Hélène Vauquois", "kept@example.org").await;
    let later = envoyer_to(&window, "travail", "Malik Benali", "later@example.org").await;
    drop(window);

    until_state(&daemon, &bench, "travail", refused, OutboxState::Rejected).await;
    until_state(&daemon, &bench, "travail", lost, OutboxState::NotFound).await;
    until_state(&daemon, &bench, "travail", kept, OutboxState::Sent).await;
    // Deferred once, then sent after its backoff.
    until_state(&daemon, &bench, "travail", later, OutboxState::Sent).await;
    assert!(
        smtp.lines()
            .iter()
            .any(|l| l.line.contains("later@example.org")
                && l.answer.as_deref().is_some_and(|a| a.starts_with("451"))),
        "{:#?}",
        smtp.lines()
    );
    no_more(&server, &daemon, 2).await;
    let notes = server.notified();
    let by = |who: &str| {
        notes
            .iter()
            .find(|n| n.summary.contains(who))
            .unwrap_or_else(|| panic!("none for {who}: {notes:#?}"))
            .clone()
    };
    let (r, n) = (by("Lenoir"), by("Garnier"));
    assert_eq!(
        (r.summary.as_str(), r.body.as_str()),
        (
            "Pas parti\u{202F}: ton message à Gérard Lenoir",
            "Compte rendu · Gmail l’a refusé."
        )
    );
    assert_eq!(
        n.body,
        "Compte rendu · Pas trouvé dans Envoyés\u{202F}: sans doute pas parti."
    );
    assert_eq!(r.actions, ["default".to_owned(), String::new()]);
    assert_eq!(
        (r.category.as_deref(), r.transient),
        (Some("email"), Some(false))
    );

    // Renvoyer: its notification goes; not found again, told again.
    smtp.script_where(Step::Dot, "lost@example.org", Act::Cut);
    let window = daemon.connect(Origin::Window, None).await;
    window
        .outbox(id("travail"), lost, OutboxAction::Resend)
        .await
        .unwrap();
    drop(window);
    server.closes(&daemon, n.id).await;
    until_state(&daemon, &bench, "travail", lost, OutboxState::NotFound).await;
    let again = server.nth(&daemon, 2).await;
    assert_eq!(again.body, n.body);
    no_more(&server, &daemon, 3).await;

    // Its click, no window: started on Boîte d'envoi, the entry first;
    // the account's notifications go.
    server.click(again.id, "token-7").await;
    let deadline = Instant::now() + PATIENCE;
    let started = loop {
        let said = fs::read_to_string(&log).unwrap_or_default();
        if !said.is_empty() {
            break said;
        }
        assert!(Instant::now() < deadline, "the window was not started");
        tokio::time::sleep(Duration::from_millis(20)).await;
    };
    assert_eq!(
        started,
        format!(
            "started --account travail --place outbox --outbox {} token=token-7\n",
            lost.0
        )
    );
    server.closes(&daemon, again.id).await;
    server.closes(&daemon, r.id).await;
    private(&daemon, &server.notified());

    // Started again with both still stuck: nothing told twice.
    daemon.stop().await;
    let daemon = post.daemon(&bench, &vars).await;
    daemon.logged("store open").await;
    no_more(&server, &daemon, 3).await;
    private(&daemon, &server.notified());
    daemon.stop().await;
}

/// A window focused on the account holds its sends' notifications back;
/// focused on another, one goes, naming the account when two send; the
/// account shown, it closes. A connected window is told `show` on Boîte
/// d'envoi with the entry and the compositor's token.
#[tokio::test(flavor = "current_thread")]
async fn a_window_on_the_account_holds_it_back_and_a_click_shows_the_entry() {
    let bench = Bench::new();
    let bus = bench.sandbox.bus();
    let dovecot = bench.sandbox.gmail_dovecot();
    let (goa, proxy) = gnome(&bus, &dovecot, &[TRAVAIL, PERSO]);
    let post = post(&bench, &bus, &dovecot, &goa, &proxy);
    let server = Server::start(&bus, true).await;
    let daemon = post.daemon(&bench, &[]).await;
    copied_all(
        &daemon,
        &[
            ("Travail", TRAVAIL, Presence::Notify),
            ("Perso", PERSO, Presence::Notify),
        ],
    )
    .await;
    for n in 0..3 {
        post.smtp.script_where(
            Step::Rcpt,
            &format!("refuse{n}@example.org"),
            Act::Answer("550 5.1.1 Recipient address rejected".to_owned()),
        );
    }
    let window = daemon.connect(Origin::Window, None).await;
    window
        .window_state(true, Some(id("travail")))
        .await
        .unwrap();
    let first = envoyer_to(&window, "travail", "Gérard Lenoir", "refuse0@example.org").await;
    until_state(&daemon, &bench, "travail", first, OutboxState::Rejected).await;
    no_more(&server, &daemon, 0).await;

    window.window_state(true, Some(id("perso"))).await.unwrap();
    let second = envoyer_to(&window, "travail", "Gérard Lenoir", "refuse1@example.org").await;
    until_state(&daemon, &bench, "travail", second, OutboxState::Rejected).await;
    let told = server.nth(&daemon, 0).await;
    assert_eq!(
        told.summary,
        "Pas parti\u{202F}: ton message à Gérard Lenoir · Travail"
    );
    no_more(&server, &daemon, 1).await;
    window
        .window_state(true, Some(id("travail")))
        .await
        .unwrap();
    server.closes(&daemon, told.id).await;

    // Behind other windows: told; its click shows the entry.
    window
        .window_state(false, Some(id("travail")))
        .await
        .unwrap();
    let third = envoyer_to(&window, "travail", "Gérard Lenoir", "refuse2@example.org").await;
    until_state(&daemon, &bench, "travail", third, OutboxState::Rejected).await;
    let last = server.nth(&daemon, 1).await;
    server.click(last.id, "token-3").await;
    let deadline = Instant::now() + PATIENCE;
    let shown = loop {
        let left = deadline.saturating_duration_since(Instant::now());
        match tokio::time::timeout(left, window.next_event()).await {
            Ok(Some(event @ Event::Show { .. })) => break event,
            Ok(Some(_)) => continue,
            other => panic!("no show: {other:?}\n{}", daemon.log()),
        }
    };
    assert_eq!(
        shown,
        Event::Show {
            account: Some(id("travail")),
            conversation: None,
            activation_token: Some("token-3".to_owned()),
            sheet: None,
            place: Some(ShowPlace::Outbox),
            outbox: Some(third),
            mailto: None,
        }
    );
    server.closes(&daemon, last.id).await;
    assert!(server.calls().iter().all(|c| match c {
        Call::Notify(n) => n.summary.contains("Travail"),
        Call::Close(_) => true,
    }));
    private(&daemon, &server.notified());
    daemon.stop().await;
}
