//! After an upgrade the background process replaces itself (daily-use.md,
//! sections 3.4, 3.5 and 3.11): the bench copies its program into the
//! sandbox's `bin/`, starts it saying an old version (`OWL_TEST_VERSION`),
//! and replaces the file as dpkg does (a new file renamed over it). The
//! same PID then answers the new version, its records as before; a
//! reinstall or a file that does not run changes nothing; the program
//! removed, it stops; no other process gets the lock meanwhile.

use std::fs;
use std::os::unix::fs::PermissionsExt;
use std::process::Stdio;
use std::time::{Duration, Instant, SystemTime, UNIX_EPOCH};

use owl_bench::{Act, FakeGoa, Fate, Gmail, GoaAccount, Locale, Proxy, Smtp, SmtpSetup, Step};
use owl_config::{Presence, SignInMethod};
use owl_link::{
    Client, DraftFieldsLine, Event, GestureRequest, Person, Request, ShowAnswer, SyncState,
    WindowRequest,
};
use owl_types::{DraftId, DraftMode, Gesture, GestureKind, LocalId, Origin, OutboxState};

use crate::common::{Bench, Daemon, WAIT, account, crlf, id};

/// The version the old program says.
pub const OLD: &str = "0.0.1+old";
/// The old program, its checks shrunk to the tests' time.
pub const OLD_VARS: [(&str, &str); 2] = [("OWL_TEST_VERSION", OLD), ("OWL_TEST_UPGRADE_FAST", "1")];

/// The rows of the account's journal and outbox.
fn rows(bench: &Bench, account: &str) -> (i64, i64) {
    let db = rusqlite::Connection::open_with_flags(
        bench.store_dir(account).join(owl_store::DATABASE),
        rusqlite::OpenFlags::SQLITE_OPEN_READ_ONLY,
    )
    .unwrap();
    let count = |table: &str| {
        db.query_row(&format!("SELECT count(*) FROM {table}"), [], |r| r.get(0))
            .unwrap()
    };
    (count("journal"), count("outbox"))
}

/// [`rows`], the uploads of `draft` left out of the journal's: read in one
/// statement, so that an upload recorded meanwhile is not half counted.
fn rows_but_uploads(bench: &Bench, draft: DraftId) -> (i64, i64) {
    store(bench)
        .query_row(
            "SELECT (SELECT count(*) FROM journal
                     WHERE NOT (kind = 'save_draft' AND json_extract(args, '$.draft') = ?1)),
                    (SELECT count(*) FROM outbox)",
            [draft.0],
            |r| Ok((r.get(0)?, r.get(1)?)),
        )
        .unwrap()
}

/// The `upgrading` event, once `client` is told it.
pub async fn upgrading(daemon: &Daemon, client: &Client) -> String {
    let deadline = Instant::now() + 3 * WAIT;
    loop {
        let left = deadline.saturating_duration_since(Instant::now());
        match tokio::time::timeout(left, client.next_event()).await {
            Ok(Some(Event::Upgrading { version })) => return version,
            Ok(Some(_)) => continue,
            other => panic!("no upgrading: {other:?}\n{}", daemon.log()),
        }
    }
}

/// The old program, installed in the sandbox and started there.
async fn old(bench: &Bench, vars: &[(&str, &str)]) -> Daemon {
    let program = bench.sandbox.install("hocus-owl-daemon");
    bench.start_program(&program, vars).await
}

/// The program in `bin/` replaced by the build's own, as dpkg does.
fn upgrade(bench: &Bench) {
    bench
        .sandbox
        .replace("hocus-owl-daemon", &owl_bench::ours("hocus-owl-daemon"));
}

#[tokio::test(flavor = "current_thread")]
async fn the_same_pid_runs_the_new_version_and_finds_its_records() {
    let bench = Bench::new();
    bench.configure(&[account("travail", "Travail")]);
    bench.seed("travail", 3);
    let mut daemon = old(&bench, &OLD_VARS).await;
    let pid = daemon.pid();
    let window = daemon.connect(Origin::Window, None).await;
    assert_eq!(window.welcome().version, OLD);
    window.subscribe(id("travail"), 0).await.unwrap();
    // A gesture that waits: the account has no server to send it to.
    window
        .call(Request::Gesture(GestureRequest::Gesture {
            account: id("travail"),
            gesture: Gesture::on_messages(GestureKind::Archive, vec![LocalId(1)]),
        }))
        .await
        .unwrap();
    let status = window.status().await.unwrap();
    assert_eq!(status.version.as_deref(), Some(OLD));
    assert_eq!(
        status.program,
        Some(bench.sandbox.bin().join("hocus-owl-daemon"))
    );
    assert_eq!(status.service, None);
    assert_eq!(status.restarting, None);
    let before = rows(&bench, "travail");
    assert_eq!(before.0, 1, "the gesture's record");

    upgrade(&bench);
    assert_eq!(upgrading(&daemon, &window).await, owl_link::VERSION);
    // The window leaves, as a window saves and relaunches.
    drop(window);
    let status = daemon.upgraded().await;
    assert_eq!(daemon.pid(), pid);
    assert_eq!(
        fs::read_to_string(bench.paths.lock_file()).unwrap().trim(),
        pid.to_string()
    );
    assert_eq!(status.version.as_deref(), Some(owl_link::VERSION));
    assert_eq!(status.accounts[0].messages, 3);
    assert_eq!(rows(&bench, "travail"), before, "{}", daemon.log());
    // The record kept is still the last to undo.
    let user = daemon.connect(Origin::Cli, None).await;
    let undone = user.undo(id("travail")).await.unwrap();
    assert_eq!(undone.words, "Undone: 1 conversation read and archived");
    let log = daemon.log();
    for said in [
        "restarting into the new version",
        "running the new program",
        "the lock handed over by the program replaced",
    ] {
        assert!(log.contains(said), "never said \"{said}\":\n{log}");
    }
    daemon.stop().await;
}

/// A window the old program started outlives the upgrade: the program
/// run in its place waits for it once it ends, none left a zombie (#232).
#[tokio::test(flavor = "current_thread")]
async fn a_window_the_old_program_started_is_waited_for_by_the_new_one() {
    let bench = Bench::new();
    bench.configure(&[account("travail", "Travail")]);
    // The test's window: says its PID, and ends once told by a file.
    let home = bench.sandbox.home();
    let (said, end) = (home.join("window.pid"), home.join("window.end"));
    let program = bench.sandbox.root().join("window");
    fs::write(
        &program,
        format!(
            "#!/bin/sh\necho $$ > '{}'\nwhile [ ! -e '{}' ]; do sleep 0.02; done\n",
            said.display(),
            end.display()
        ),
    )
    .unwrap();
    fs::set_permissions(&program, fs::Permissions::from_mode(0o700)).unwrap();
    let mut vars = OLD_VARS.to_vec();
    vars.push(("OWL_TEST_WINDOW", program.to_str().unwrap()));
    let mut daemon = old(&bench, &vars).await;
    let user = daemon.connect(Origin::Cli, None).await;
    let shown: ShowAnswer = user
        .typed(Request::Window(WindowRequest::ShowWindow {
            account: None,
            mailto: None,
        }))
        .await
        .unwrap();
    assert_eq!(shown, ShowAnswer::Started);
    drop(user);
    let deadline = Instant::now() + WAIT;
    let window: u32 = loop {
        if let Some(pid) = fs::read_to_string(&said)
            .ok()
            .and_then(|s| s.trim().parse().ok())
        {
            break pid;
        }
        assert!(Instant::now() < deadline, "the window was not started");
        tokio::time::sleep(Duration::from_millis(20)).await;
    };

    upgrade(&bench);
    daemon.upgraded().await;
    assert!(owl_bench::alive(window), "the window outlives the upgrade");
    fs::write(&end, "").unwrap();
    assert!(
        owl_bench::reaped(window).await,
        "the window stays a zombie of the new program:\n{}",
        daemon.log()
    );
    assert!(
        daemon.log().contains("a child of the program before ended"),
        "{}",
        daemon.log()
    );
    daemon.stop().await;
}

#[tokio::test(flavor = "current_thread")]
async fn a_reinstall_or_a_file_that_does_not_run_changes_nothing() {
    let bench = Bench::new();
    bench.configure(&[account("travail", "Travail")]);
    // Its own version: the same as the file put in its place.
    let daemon = old(&bench, &[("OWL_TEST_UPGRADE_FAST", "1")]).await;
    let pid = daemon.pid();
    upgrade(&bench);
    daemon
        .logged("the program was replaced by the same version: nothing to do")
        .await;

    let broken = bench.sandbox.root().join("broken");
    fs::write(&broken, "not a program").unwrap();
    bench.sandbox.replace("hocus-owl-daemon", &broken);
    daemon
        .logged("the program was replaced by one that does not answer: serving on")
        .await;
    let client = daemon.connect(Origin::Cli, None).await;
    let status = client.status().await.unwrap();
    assert_eq!(status.version.as_deref(), Some(owl_link::VERSION));
    assert_eq!(status.accounts.len(), 1);
    assert_eq!(daemon.pid(), pid);
    daemon.stop().await;
}

#[tokio::test(flavor = "current_thread")]
async fn the_program_removed_it_stops() {
    let bench = Bench::new();
    bench.configure(&[account("travail", "Travail")]);
    let mut daemon = old(&bench, &OLD_VARS).await;
    fs::remove_file(bench.sandbox.bin().join("hocus-owl-daemon")).unwrap();
    let ended = daemon.ended().await;
    assert!(ended.success(), "{ended}\n{}", daemon.log());
    assert!(daemon.log().contains("the program was removed: stopping"));
    assert!(!bench.paths.socket().exists(), "its socket is left");
}

#[tokio::test(flavor = "current_thread")]
async fn no_other_process_takes_the_lock_while_it_replaces_itself() {
    let bench = Bench::new();
    bench.configure(&[account("travail", "Travail")]);
    let mut daemon = old(&bench, &OLD_VARS).await;
    let pid = daemon.pid();
    upgrade(&bench);
    // Others started one after the other until the new version answers:
    // each finds the lock taken.
    let mut tries = 0;
    let deadline = Instant::now() + 3 * WAIT;
    loop {
        let other = bench
            .sandbox
            .ours("hocus-owl-daemon")
            .stdin(Stdio::null())
            .stdout(Stdio::null())
            .stderr(Stdio::piped())
            .output()
            .unwrap();
        tries += 1;
        assert_eq!(
            other.status.code(),
            Some(3),
            "another got in: {}\n{}",
            String::from_utf8_lossy(&other.stderr),
            daemon.log()
        );
        let said = String::from_utf8_lossy(&other.stderr);
        assert!(said.contains("another hocus-owl-daemon"), "{said}");
        if let Ok(client) =
            Client::connect(daemon.socket(), owl_harness::hello(Origin::Cli, None)).await
            && client.welcome().version == owl_link::VERSION
        {
            break;
        }
        assert!(
            Instant::now() < deadline,
            "never upgraded:\n{}",
            daemon.log()
        );
    }
    assert!(tries > 1, "the exec was not raced");
    daemon.upgraded().await;
    assert_eq!(daemon.pid(), pid);
    daemon.stop().await;
}

#[tokio::test(flavor = "current_thread")]
async fn a_status_says_the_process_its_program_and_the_drain() {
    let bench = Bench::new();
    bench.configure(&[account("travail", "Travail")]);
    let daemon = old(&bench, &OLD_VARS).await;
    let out = bench
        .sandbox
        .ours("hocus-owl")
        .arg("status")
        .stdin(Stdio::null())
        .output()
        .unwrap();
    let said = String::from_utf8_lossy(&out.stdout);
    let first = said.lines().next().unwrap_or_default();
    assert_eq!(
        first,
        format!(
            "Background process {OLD}, PID {}, {}",
            daemon.pid(),
            bench.sandbox.bin().join("hocus-owl-daemon").display()
        ),
        "{said}"
    );
    daemon.stop().await;
}

// --- Nothing lost (section 3.5), on the bench's Dovecot behind the Gmail
// layer, its sends to the tests' responder.

const ADDRESS: &str = "_adalovelace@gmail.com";
const IDENTITY: &str = "_Ada.Lovelace@gmail.com";
const GOA_ID: &str = "account_1763000000_0";
const BOB: &str = "bob@example.org";
const PATIENCE: Duration = Duration::from_secs(90);

fn now() -> i64 {
    SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .unwrap()
        .as_secs() as i64
}

fn devis() -> Vec<u8> {
    crlf(
        "From: Gérard Lenoir <gerard@lenoir.example>\nTo: _adalovelace@gmail.com\n\
         Subject: Le devis\nMessage-ID: <devis@lenoir.example>\n\
         Date: Wed, 25 Nov 2026 08:00:00 +0000\n\
         Content-Type: text/plain; charset=utf-8\n\nBonjour.\n",
    )
}

fn fields(subject: &str, text: &str) -> DraftFieldsLine {
    DraftFieldsLine {
        to: vec![Person {
            name: None,
            address: BOB.to_owned(),
        }],
        subject: subject.to_owned(),
        text: text.to_owned(),
        ..DraftFieldsLine::default()
    }
}

fn store(bench: &Bench) -> rusqlite::Connection {
    rusqlite::Connection::open_with_flags(
        bench.store_dir("travail").join(owl_store::DATABASE),
        rusqlite::OpenFlags::SQLITE_OPEN_READ_ONLY,
    )
    .unwrap()
}

/// The devis' local id in the store.
fn the_devis(bench: &Bench) -> LocalId {
    LocalId(
        store(bench)
            .query_row(
                "SELECT id FROM messages WHERE message_id LIKE '%devis@lenoir.example%'",
                [],
                |r| r.get(0),
            )
            .unwrap(),
    )
}

fn entry_state(bench: &Bench, entry: i64) -> OutboxState {
    let state: String = store(bench)
        .query_row("SELECT state FROM outbox WHERE id = ?1", [entry], |r| {
            r.get(0)
        })
        .unwrap();
    OutboxState::parse(&state).unwrap()
}

fn records(bench: &Bench) -> Vec<(String, String)> {
    store(bench)
        .prepare("SELECT kind, state FROM journal ORDER BY id")
        .unwrap()
        .query_map([], |r| Ok((r.get(0)?, r.get(1)?)))
        .unwrap()
        .collect::<Result<_, _>>()
        .unwrap()
}

/// Once the process says it drains before replacing itself.
async fn draining(daemon: &Daemon, client: &Client) {
    let deadline = Instant::now() + PATIENCE;
    while client.status().await.unwrap().restarting.is_none() {
        assert!(Instant::now() < deadline, "never drained\n{}", daemon.log());
        tokio::time::sleep(Duration::from_millis(50)).await;
    }
}

async fn until(daemon: &Daemon, what: &str, done: impl Fn() -> bool) {
    let deadline = Instant::now() + PATIENCE;
    while !done() {
        assert!(Instant::now() < deadline, "never {what}\n{}", daemon.log());
        tokio::time::sleep(Duration::from_millis(50)).await;
    }
}

/// The old program, the Gmail account added and copied, up to date.
async fn copied(bench: &Bench, vars: &[(&str, &str)]) -> Daemon {
    let mut all = OLD_VARS.to_vec();
    all.extend_from_slice(vars);
    let daemon = old(bench, &all).await;
    let user = daemon.connect(Origin::Cli, None).await;
    user.add_account(
        "Travail",
        ADDRESS,
        SignInMethod::Goa,
        Presence::Notify,
        None,
    )
    .await
    .unwrap_or_else(|e| panic!("not added: {e}\n{}", daemon.log()));
    user.start_copy(id("travail")).await.unwrap();
    up_to_date(&daemon).await;
    daemon
}

/// Once the first account is up to date.
async fn up_to_date(daemon: &Daemon) {
    let user = daemon.connect(Origin::Cli, None).await;
    let deadline = Instant::now() + PATIENCE;
    loop {
        let status = user.status().await.unwrap();
        if status.accounts[0].sync.as_ref().map(|s| s.state) == Some(SyncState::UpToDate) {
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

/// The UID STOREs that took the devis out of the inbox.
fn archived(proxy: &Proxy) -> usize {
    proxy
        .commands()
        .iter()
        .filter(|c| c.verb == "UID STORE" && c.line.contains("-X-GM-LABELS"))
        .count()
}

#[tokio::test(flavor = "current_thread")]
async fn a_draft_a_send_held_one_in_flight_and_a_gesture_waiting_all_come_through_once() {
    let bench = Bench::new();
    let bus = bench.sandbox.bus();
    let dovecot = bench.sandbox.gmail_dovecot();
    dovecot.append("INBOX", &[(devis().as_slice(), now() - 600)]);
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
        // Held through the drain and the exec: longer than the bench's 2 s.
        ("OWL_TEST_HOLD_MS", "4000"),
    ];
    let mut daemon = copied(&bench, &vars).await;
    let account = id("travail");
    let window = daemon.connect(Origin::Window, None).await;
    window.subscribe(account.clone(), 0).await.unwrap();

    // A draft saved, kept as a draft.
    let kept = DraftId(
        window
            .draft_open(account.clone(), DraftMode::New, None, None, None, None)
            .await
            .unwrap()
            .draft,
    );
    window
        .draft_save(account.clone(), kept, fields("Brouillon", "À finir."))
        .await
        .unwrap();
    // A send accepted, looked for in All Mail over a link frozen while its
    // final dot waited: a lookup in flight, which only reads (#205).
    smtp.script(Step::Dot, Act::Hold);
    let sought = DraftId(
        window
            .draft_open(account.clone(), DraftMode::New, None, None, None, None)
            .await
            .unwrap()
            .draft,
    );
    window
        .draft_save(account.clone(), sought, fields("Cherché", "Où est-il ?"))
        .await
        .unwrap();
    let looked_for = window.send(account.clone(), sought).await.unwrap().entry;
    until(&daemon, "submitting", || {
        entry_state(&bench, looked_for) == OutboxState::Submitting
    })
    .await;
    // From now on the server does not answer.
    proxy.freeze();
    smtp.release();
    until(&daemon, "accepted", || {
        entry_state(&bench, looked_for) == OutboxState::Accepted
    })
    .await;
    // A submission in flight: its final dot answered once the drain began,
    // whatever the machine's speed.
    smtp.script(Step::Dot, Act::Hold);
    let flying = DraftId(
        window
            .draft_open(account.clone(), DraftMode::New, None, None, None, None)
            .await
            .unwrap()
            .draft,
    );
    window
        .draft_save(account.clone(), flying, fields("En vol", "Parti."))
        .await
        .unwrap();
    let in_flight = window.send(account.clone(), flying).await.unwrap().entry;
    // Signed in and on its way: what a stop lets finish.
    until(&daemon, "submitting", || {
        entry_state(&bench, in_flight) == OutboxState::Submitting
    })
    .await;
    // A send held: its hold just begun.
    let waiting = DraftId(
        window
            .draft_open(account.clone(), DraftMode::New, None, None, None, None)
            .await
            .unwrap()
            .draft,
    );
    window
        .draft_save(account.clone(), waiting, fields("Tenu", "Bientôt."))
        .await
        .unwrap();
    let held = window.send(account.clone(), waiting).await.unwrap().entry;
    // A gesture waiting: the server does not answer.
    window
        .call(Request::Gesture(GestureRequest::Gesture {
            account: account.clone(),
            gesture: Gesture::on_messages(GestureKind::Archive, vec![the_devis(&bench)]),
        }))
        .await
        .unwrap();
    // The kept draft's upload is counted apart, at the end: its composer's
    // connection ends with the old process, and the draft is closed then,
    // or as the new one's store opens (writing.md section 4, #238). Its
    // `save_draft` is due at once, and the first upload pass after that
    // records it: before or after the count the exec is held to, as the
    // machine goes (#277).
    let before = rows_but_uploads(&bench, kept);

    upgrade(&bench);
    draining(&daemon, &window).await;
    smtp.release();
    // The drain cut the lookup: the link's 60 s would else hold it.
    assert_eq!(upgrading(&daemon, &window).await, owl_link::VERSION);
    assert_eq!(entry_state(&bench, looked_for), OutboxState::Accepted);
    // The exec waited for the submission in flight's answer.
    assert!(
        matches!(
            entry_state(&bench, in_flight),
            OutboxState::Accepted | OutboxState::Sent
        ),
        "{}",
        entry_state(&bench, in_flight)
    );
    assert_eq!(entry_state(&bench, held), OutboxState::Held);
    drop(window);
    daemon.upgraded().await;
    assert_eq!(
        rows_but_uploads(&bench, kept),
        before,
        "{:?}\n{}",
        records(&bench),
        daemon.log()
    );
    proxy.thaw();

    // After: each sent once (the one looked for found by the new
    // process), the gesture on the server once, the draft as saved.
    until(&daemon, "all sent", || {
        [looked_for, in_flight, held]
            .iter()
            .all(|&entry| entry_state(&bench, entry) == OutboxState::Sent)
    })
    .await;
    until(&daemon, "the gesture sent", || {
        records(&bench)
            .iter()
            .any(|(kind, state)| kind == "archive" && state == "done")
    })
    .await;
    let received = smtp.messages();
    assert_eq!(received.len(), 3, "{received:#?}");
    assert!(
        received.iter().all(|m| matches!(m.fate, Fate::Accepted)),
        "{received:#?}"
    );
    assert_eq!(archived(&proxy), 1);
    // The kept draft, closed with its composer's connection: on the server
    // once, whichever process recorded its upload.
    until(&daemon, "the draft uploaded", || {
        records(&bench)
            .iter()
            .any(|(kind, state)| kind == "save_draft" && state == "done")
    })
    .await;
    let user = daemon.connect(Origin::Window, None).await;
    let reopened = user
        .draft_open(
            account.clone(),
            DraftMode::New,
            None,
            None,
            Some(kept),
            None,
        )
        .await
        .unwrap();
    assert_eq!(reopened.fields.subject, "Brouillon");
    assert_eq!(reopened.fields.text, "À finir.");
    let uploads: Vec<_> = records(&bench)
        .into_iter()
        .filter(|(kind, _)| kind == "save_draft")
        .collect();
    assert_eq!(uploads.len(), 1, "{uploads:?}");
    let appends: Vec<_> = proxy
        .commands()
        .into_iter()
        .filter(|c| c.verb == "APPEND")
        .collect();
    assert_eq!(appends.len(), 1, "{appends:#?}");
    assert!(!daemon.log().contains(BOB), "{}", daemon.log());
    daemon.stop().await;
}

#[tokio::test(flavor = "current_thread")]
async fn a_gesture_step_in_flight_finishes_before_the_exec_and_goes_once() {
    let bench = Bench::new();
    let bus = bench.sandbox.bus();
    let dovecot = bench.sandbox.gmail_dovecot();
    dovecot.append("INBOX", &[(devis().as_slice(), now() - 600)]);
    let goa = FakeGoa::start(&bus, [GoaAccount::google(GOA_ID, IDENTITY)]);
    let proxy = Proxy::gmail(
        dovecot.addr(),
        Gmail::new(Locale::French).tokens(goa.tokens()),
    );
    let imap = proxy.addr().to_string();
    let vars = [
        ("DBUS_SESSION_BUS_ADDRESS", bus.address()),
        ("OWL_TEST_IMAP", imap.as_str()),
    ];
    let mut daemon = copied(&bench, &vars).await;
    let account = id("travail");
    let window = daemon.connect(Origin::Window, None).await;
    window.subscribe(account.clone(), 0).await.unwrap();
    proxy.hold("UID STORE", "X-GM-LABELS");
    window
        .call(Request::Gesture(GestureRequest::Gesture {
            account: account.clone(),
            gesture: Gesture::on_messages(GestureKind::Archive, vec![the_devis(&bench)]),
        }))
        .await
        .unwrap();
    // Its step on its way to the server.
    let step = proxy.held();
    assert!(step.line.contains("-X-GM-LABELS"), "{}", step.line);

    upgrade(&bench);
    // The new program found, the drain waits on the step held: nothing
    // upgrades. Its exec before the step's end would show below, as the
    // step sent twice.
    daemon
        .logged("restarting into the new version: finishing what is in flight")
        .await;
    while let Ok(event) = tokio::time::timeout(Duration::ZERO, window.next_event()).await {
        assert!(
            !matches!(event, Some(Event::Upgrading { .. }) | None),
            "upgraded with a step in flight\n{}",
            daemon.log()
        );
    }
    proxy.release();
    assert_eq!(upgrading(&daemon, &window).await, owl_link::VERSION);
    assert!(
        records(&bench)
            .iter()
            .any(|(kind, state)| kind == "archive" && state == "done"),
        "{:?}",
        records(&bench)
    );
    drop(window);
    daemon.upgraded().await;
    // The new program's journal looked at, and its account caught up.
    up_to_date(&daemon).await;
    assert_eq!(archived(&proxy), 1, "sent twice");
    daemon.stop().await;
}
