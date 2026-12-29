//! The background process syncs, and says so (copy.md section 10; ticket
//! 3.9): an account added through the link, then copied by its sync over
//! the account's writer, against Dovecot behind the proxy's Gmail layer and
//! the fake GNOME accounts. `status` follows the copy through each state
//! with its words; a subscriber gets `sync` events, at most once a second;
//! `hocus-owl status --wire` shows no refused command; a new id of GNOME's
//! for the account is written to the configuration.

use std::process::Stdio;
use std::time::{Duration, Instant, SystemTime, UNIX_EPOCH};

use owl_bench::{Direction, FakeGoa, Gmail, GoaAccount, Locale, Proxy};
use owl_config::{Presence, SignInMethod};
use owl_link::{Client, CopyAction, Event, Phase, SyncState, SyncStatus};
use owl_sync::{Clock, SystemClock};
use owl_types::Origin;
use owl_words::Lang;
use owl_words::copy_days;
use owl_words::when::Day;
use rustix::process::Signal;

use crate::common::{Bench, Daemon, WAIT, id};

const ADDRESS: &str = "_adalovelace@gmail.com";
const IDENTITY: &str = "_Ada.Lovelace@gmail.com";
const GOA_ID: &str = "account_1763000000_0";
const DAY: i64 = 24 * 60 * 60;
/// Long enough under load for a copy of a few hundred kilobytes, slowed.
const PATIENCE: Duration = Duration::from_secs(90);
/// The machine slept once its boot-time clock gained this much on its
/// monotonic one: well over the gap between the two readings, and under what
/// the runner itself takes for a resume.
const SLEPT: Duration = Duration::from_millis(100);

fn now() -> i64 {
    SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .unwrap()
        .as_secs() as i64
}

/// Invented message `n`, of about `size` bytes, addresses in example.com.
fn mail(n: u32, size: usize) -> Vec<u8> {
    let mut raw = format!(
        "From: Person {p} <person{p}@example.com>\r\nTo: Ada Lovelace <ada@example.com>\r\n\
         Subject: Message {n}\r\nMessage-ID: <m{n}.sync@example.com>\r\n\
         Content-Type: text/plain; charset=utf-8\r\n\r\nWord{n} in message {n}.\r\n",
        p = n % 7
    )
    .into_bytes();
    let mut line = 0;
    while raw.len() < size {
        line += 1;
        raw.extend_from_slice(format!("line {line} of message {n}: lorem ipsum\r\n").as_bytes());
    }
    raw
}

/// `recent` messages of the last 30 days and `old` ones before, in INBOX.
fn seed(dovecot: &owl_bench::Dovecot<'_>, recent: u32, old: u32, size: usize) {
    let t = now();
    let mails: Vec<(Vec<u8>, i64)> = (1..=recent)
        .map(|n| (mail(n, size), t - i64::from(n) * 3_600))
        .chain((1..=old).map(|n| (mail(1_000 + n, size), t - 40 * DAY - i64::from(n) * DAY)))
        .collect();
    let refs: Vec<(&[u8], i64)> = mails.iter().map(|(m, d)| (m.as_slice(), *d)).collect();
    dovecot.append("INBOX", &refs);
}

async fn sync_of(client: &Client) -> SyncStatus {
    let status = client.status().await.expect("a status");
    status.accounts[0].sync.clone().expect("a sync object")
}

/// Polls `status` until `done`; every state seen on the way, in order.
async fn until(
    client: &Client,
    daemon: &Daemon,
    seen: &mut Vec<SyncStatus>,
    done: impl Fn(&SyncStatus) -> bool,
) -> SyncStatus {
    let deadline = Instant::now() + PATIENCE;
    loop {
        let sync = sync_of(client).await;
        if seen
            .last()
            .is_none_or(|last| (last.state, last.copy.phase) != (sync.state, sync.copy.phase))
        {
            seen.push(sync.clone());
        }
        if done(&sync) {
            return sync;
        }
        assert!(
            Instant::now() < deadline,
            "the sync never came to what the test waits for: {:#?}\n{}",
            seen.iter()
                .map(|s| (s.state, s.copy.phase, s.words.as_str()))
                .collect::<Vec<_>>(),
            daemon.log()
        );
        tokio::time::sleep(Duration::from_millis(20)).await;
    }
}

fn is(state: SyncState) -> impl Fn(&SyncStatus) -> bool {
    move |s| s.state == state
}

/// What `hocus-owl` printed, and whether it succeeded.
fn hocus_owl(bench: &Bench, args: &[&str]) -> (bool, String) {
    let out = bench
        .sandbox
        .ours("hocus-owl")
        .args(args)
        .stdin(Stdio::null())
        .output()
        .expect("hocus-owl runs");
    (
        out.status.success(),
        String::from_utf8_lossy(&out.stdout).into_owned(),
    )
}

/// What `hocus-owl status` says of the accounts: after its first line,
/// the background process's (daily-use.md, section 3.8).
fn accounts_said(said: &str) -> &str {
    match said.split_once('\n') {
        Some((first, rest)) if first.starts_with("Background process ") => rest,
        _ => said,
    }
}

async fn add(client: &Client, daemon: &Daemon) {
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
}

#[tokio::test]
async fn status_follows_a_copy_through_its_phases() {
    let bench = Bench::new();
    let bus = bench.sandbox.bus();
    let dovecot = bench.sandbox.gmail_dovecot();
    seed(&dovecot, 12, 24, 12_000);
    let before = dovecot.snapshot();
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
    add(&client, &daemon).await;
    let mut seen = Vec::new();
    let waiting = until(&client, &daemon, &mut seen, is(SyncState::WaitingToStart)).await;
    assert_eq!(
        waiting.words,
        "Travail's copy waits for your go: nothing is copied before it."
    );
    assert_eq!(waiting.copy.phase, Phase::NotStarted);
    assert_eq!(waiting.copy.headers, [0, 36], "the survey's count");
    assert_eq!(waiting.copy.recent, [0, 12]);
    assert_eq!(waiting.copy.rest, [0, 24]);
    assert_eq!(waiting.budget.of, 2_000_000_000);

    let subscriber = daemon.connect(Origin::Window, None).await;
    subscriber.subscribe(id("travail"), 0).await.unwrap();
    // Slowed, so that each phase lasts long enough to be seen.
    proxy.delay(Direction::ToClient, Duration::from_millis(60));
    let started = Instant::now();
    let asleep = SystemClock.suspended();
    client.start_copy(id("travail")).await.unwrap();

    // Mid-copy, as people read it.
    until(&client, &daemon, &mut seen, |s| {
        (s.state, s.copy.phase) == (SyncState::Copying, Phase::Rest)
    })
    .await;
    let (ok, said) = hocus_owl(&bench, &["status"]);
    println!("$ hocus-owl status\n{said}");
    assert!(ok, "{said}");
    assert!(
        accounts_said(&said)
            .starts_with("Travail, _adalovelace@gmail.com: copying the rest, newest first, "),
        "{said}"
    );
    assert!(said.contains(" of today's 2 GB; "), "{said}");
    let (ok, said) = hocus_owl(&bench, &["status", "--json"]);
    assert!(ok, "{said}");
    let json: serde_json::Value = serde_json::from_str(&said).unwrap();
    assert_eq!(
        json["accounts"][0]["sync"]["copy"]["phase"], "rest",
        "{said}"
    );

    let done = until(&client, &daemon, &mut seen, is(SyncState::UpToDate)).await;
    let took = started.elapsed();
    let path: Vec<(SyncState, Phase)> = seen.iter().map(|s| (s.state, s.copy.phase)).collect();
    let copying = |phase| path.contains(&(SyncState::Copying, phase));
    assert!(
        copying(Phase::Headers) && copying(Phase::Recent) && copying(Phase::Rest),
        "{path:?}"
    );
    for s in &seen {
        if s.state != SyncState::Copying {
            continue;
        }
        let what = match s.copy.phase {
            Phase::Headers => "Copying the headers: ",
            Phase::Recent => "Copying the last 30 days: ",
            _ => "Copying the rest, newest first: ",
        };
        assert!(s.words.starts_with(what), "{s:?}");
    }
    let order: Vec<SyncState> = {
        let mut order: Vec<SyncState> = path.iter().map(|(s, _)| *s).collect();
        order.dedup();
        order
    };
    assert_eq!(order.first(), Some(&SyncState::WaitingToStart), "{path:?}");
    assert_eq!(order.last(), Some(&SyncState::UpToDate), "{path:?}");
    assert_eq!(done.words, "Travail is up to date: every message is here.");
    assert_eq!(done.copy.phase, Phase::Done);
    assert_eq!(done.copy.headers, [36, 36]);
    assert_eq!(done.copy.recent, [12, 12]);
    assert_eq!(done.copy.rest, [24, 24]);
    assert_eq!(done.copy.bytes[0], done.copy.bytes[1]);
    assert!(done.budget.used >= done.copy.bytes[0], "{done:?}");
    assert_eq!(done.copy.days_left, None);

    // The subscriber was told, no more than once a second.
    let mut events = Vec::new();
    let deadline = Instant::now() + Duration::from_secs(5);
    loop {
        match tokio::time::timeout(Duration::from_millis(200), subscriber.next_event()).await {
            Ok(Some(Event::Sync { account, sync })) => {
                assert_eq!(account, id("travail"));
                let last = sync.state == SyncState::UpToDate;
                events.push(*sync);
                if last {
                    break;
                }
            }
            Ok(Some(_)) => {}
            Ok(None) => panic!("the subscriber's link ended"),
            Err(_) => assert!(
                Instant::now() < deadline,
                "no up_to_date event: {events:#?}\n{}",
                daemon.log()
            ),
        }
    }
    assert!(
        events.iter().any(|s| s.state == SyncState::Copying),
        "{events:#?}"
    );
    // Up to date from the copy's end on: keeping up's first connection, a
    // planned one, is not told as "connecting" (#76). Nor is anything else
    // here, where nothing breaks the link, unless the machine itself slept
    // under the copy: a resume closes every socket and the account connects
    // again (copy.md section 7, SYNC-51), which is then right to tell
    // (#282: a laptop that slept in the middle of this test).
    let slept = SystemClock.suspended().saturating_sub(asleep) > SLEPT;
    assert!(
        slept
            || events
                .iter()
                .skip_while(|s| s.state != SyncState::Copying)
                .all(|s| s.state != SyncState::Connecting),
        "{:?}\n{}",
        events
            .iter()
            .map(|s| (s.state, s.copy.phase, s.since.as_deref()))
            .collect::<Vec<_>>(),
        daemon.log()
    );
    assert!(
        events.len() as u64 <= took.as_secs() + 3,
        "{} events in {took:?}",
        events.len()
    );

    // Nothing refused; and nothing changed on the server.
    let (ok, said) = hocus_owl(&bench, &["status", "--wire"]);
    println!("$ hocus-owl status --wire\n{said}");
    assert!(ok, "{said}");
    assert!(
        accounts_said(&said).starts_with(
            "Travail, _adalovelace@gmail.com: Travail is up to date: every message is here.\n"
        ),
        "{said}"
    );
    assert!(said.contains("  Refused: none.\n"), "{said}");
    assert!(said.contains("UID FETCH "), "{said}");
    assert_eq!(dovecot.snapshot(), before, "the server changed");
    assert!(!daemon.log().contains(ADDRESS), "{}", daemon.log());
}

#[tokio::test]
async fn a_paused_copy_stays_paused_then_resumes_and_goes_offline() {
    let bench = Bench::new();
    let bus = bench.sandbox.bus();
    let dovecot = bench.sandbox.gmail_dovecot();
    seed(&dovecot, 10, 30, 12_000);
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
    let mut daemon = bench.start_with(&vars).await;
    let client = daemon.connect(Origin::Cli, None).await;
    add(&client, &daemon).await;
    proxy.delay(Direction::ToClient, Duration::from_millis(60));
    client.start_copy(id("travail")).await.unwrap();
    let mut seen = Vec::new();
    until(&client, &daemon, &mut seen, is(SyncState::Copying)).await;

    // The copy panel's "Pause", as the window asks it.
    let said = client
        .copy(id("travail"), CopyAction::Pause)
        .await
        .unwrap()
        .words;
    assert_eq!(
        said,
        "Travail's copy is paused: nothing more is fetched until you resume it, even after a \
         restart."
    );
    let paused = until(&client, &daemon, &mut seen, is(SyncState::Paused)).await;
    assert_eq!(
        paused.words,
        "Travail's copy is paused: nothing more is fetched until you resume it."
    );
    let (ok, said) = hocus_owl(&bench, &["status"]);
    assert!(ok, "{said}");
    assert!(
        accounts_said(&said).starts_with(
            "Travail, _adalovelace@gmail.com: Travail's copy is paused: nothing more is fetched \
             until you resume it. ("
        ),
        "{said}"
    );

    // Across a restart.
    drop(client);
    daemon.signal(Signal::TERM);
    assert!(daemon.ended().await.success(), "{}", daemon.log());
    let restarted = proxy.commands().len();
    let daemon = bench.start_with(&vars).await;
    let client = daemon.connect(Origin::Cli, None).await;
    until(&client, &daemon, &mut seen, is(SyncState::Paused)).await;
    // Its catch-up done, its one connection idles: the copy's turn passed.
    idle_after_fetch(&proxy, restarted, &daemon).await;
    assert_eq!(sync_of(&client).await.state, SyncState::Paused);

    // Resumed, then the network goes.
    client
        .copy(id("travail"), CopyAction::Resume)
        .await
        .unwrap();
    until(&client, &daemon, &mut seen, is(SyncState::Copying)).await;
    proxy.refuse(true);
    proxy.cut();
    let offline = until(&client, &daemon, &mut seen, is(SyncState::Offline)).await;
    assert_eq!(
        offline.words,
        "Offline: Travail's copy is readable and searchable here."
    );
    proxy.refuse(false);
    proxy.delay(Direction::ToClient, Duration::ZERO);
    let done = until(&client, &daemon, &mut seen, is(SyncState::UpToDate)).await;
    assert_eq!(done.copy.headers, [40, 40]);
    assert_eq!(done.copy.rest, [30, 30]);
}

/// Pause stops the copy only (copy.md section 7): an account paused
/// between two batches of its copy still stores a new mail within seconds,
/// and its copy fetches nothing more. The mail lands between the paused
/// account's last catch-up and its IDLE, which tells only of what comes
/// after its EXAMINE (#61): the commands are held a second on their way,
/// and the mail appended while they are.
#[tokio::test]
async fn a_copy_paused_midway_still_takes_new_mail() {
    let bench = Bench::new();
    let bus = bench.sandbox.bus();
    let dovecot = bench.sandbox.gmail_dovecot();
    // The rest's 400 come in two batches of 200 (copy.md section 6).
    seed(&dovecot, 10, 400, 2_000);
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
    let daemon = bench.start_with(&vars).await;
    let client = daemon.connect(Origin::Cli, None).await;
    add(&client, &daemon).await;
    // A batch of 200 takes seconds: the pause lands in the first.
    proxy.delay(Direction::ToClient, Duration::from_millis(10));
    client.start_copy(id("travail")).await.unwrap();
    let mut seen = Vec::new();
    until(&client, &daemon, &mut seen, |s| {
        s.state == SyncState::Copying && s.copy.phase == Phase::Rest
    })
    .await;
    client.copy(id("travail"), CopyAction::Pause).await.unwrap();
    proxy.delay(Direction::ToServer, Duration::from_secs(1));
    let paused = until(&client, &daemon, &mut seen, is(SyncState::Paused)).await;
    // Shown paused, the account's EXAMINE INBOX is on its way, held: the
    // mail reaches the server before it.
    let mail = mail(9_999, 2_000);
    let arrived = Instant::now();
    let before_mail = proxy.commands().len();
    dovecot.append("INBOX", &[(mail.as_slice(), now())]);
    proxy.delay(Direction::ToServer, Duration::ZERO);
    proxy.delay(Direction::ToClient, Duration::ZERO);
    let copied = paused.copy.rest[0];
    assert!(copied < 400, "{paused:?}");
    assert_eq!(paused.copy.headers, [410, 410], "{paused:?}");
    assert_eq!(paused.copy.recent, [10, 10], "{paused:?}");

    let taken = until(&client, &daemon, &mut seen, |s| s.copy.recent[0] == 11).await;
    let took = arrived.elapsed();
    assert!(
        took < Duration::from_secs(10),
        "the new mail took {took:?}\n{}",
        daemon.log()
    );
    assert_eq!(taken.state, SyncState::Paused, "{taken:?}");
    assert_eq!(taken.copy.headers, [411, 411], "{taken:?}");

    // The copy itself fetches nothing more: the new mail's fetch is the
    // last before the account idles.
    idle_after_fetch(&proxy, before_mail, &daemon).await;
    let later = sync_of(&client).await;
    assert_eq!(later.state, SyncState::Paused, "{later:?}");
    assert_eq!(later.copy.recent[0], 11, "{later:?}");
    assert_eq!(later.copy.rest[0], copied, "{later:?}");
}

/// Once the account idles after its last `UID FETCH` since command `from`.
/// Paused, it holds one connection (copy.md section 7), which the copy
/// would fetch on before it idles: that IDLE is the copy's turn passed.
async fn idle_after_fetch(proxy: &Proxy, from: usize, daemon: &Daemon) {
    let deadline = Instant::now() + WAIT;
    loop {
        let commands = proxy.commands();
        let after = &commands[from..];
        let fetched = after.iter().rposition(|c| c.verb == "UID FETCH");
        if fetched.is_some_and(|f| after[f..].iter().any(|c| c.verb == "IDLE")) {
            return;
        }
        assert!(
            Instant::now() < deadline,
            "never idle again\n{}",
            daemon.log()
        );
        tokio::time::sleep(Duration::from_millis(20)).await;
    }
}

#[tokio::test]
async fn needs_sign_in_then_limited_by_the_budget() {
    let bench = Bench::new();
    let bus = bench.sandbox.bus();
    let dovecot = bench.sandbox.gmail_dovecot();
    // About 1.8 MB, over a budget of 1 MB.
    seed(&dovecot, 50, 100, 12_000);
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
    let mut daemon = bench.start_with(&vars).await;
    let client = daemon.connect(Origin::Cli, None).await;
    add(&client, &daemon).await;

    // The budget lowered by hand, as a person editing the file would.
    let config = bench.paths.config_file();
    let text = std::fs::read_to_string(&config).unwrap();
    assert!(text.contains("daily-budget-mb = 2000\n"), "{text}");
    std::fs::write(
        &config,
        text.replace("daily-budget-mb = 2000\n", "daily-budget-mb = 1\n"),
    )
    .unwrap();
    daemon.signal(Signal::HUP);
    daemon.logged("configuration read again").await;

    // Google wants the user again: told once, nothing more sent.
    goa.set_attention_needed(GOA_ID, true);
    client.start_copy(id("travail")).await.unwrap();
    let mut seen = Vec::new();
    let needs = until(&client, &daemon, &mut seen, is(SyncState::NeedsSignIn)).await;
    assert_eq!(
        needs.words,
        "Google asks you to sign in to _adalovelace@gmail.com again, in GNOME's online accounts."
    );
    let logins = proxy.commands().len();
    tokio::time::sleep(Duration::from_secs(3)).await;
    assert_eq!(proxy.commands().len(), logins, "tried again");
    assert_eq!(sync_of(&client).await.state, SyncState::NeedsSignIn);

    // Signed in again, and the account added again: the copy goes, to the
    // budget.
    goa.sign_in_again(GOA_ID);
    add(&client, &daemon).await;
    let limited = until(&client, &daemon, &mut seen, is(SyncState::Limited)).await;
    assert_eq!(limited.budget.of, 1_000_000);
    assert!(limited.budget.used <= 1_000_000, "{limited:?}");
    let resumes_at = limited.budget.resumes_at.clone().expect("when it resumes");
    let at = chrono::DateTime::parse_from_rfc3339(&resumes_at).unwrap();
    assert!(at.timestamp() > now() + 20 * 60 * 60, "{resumes_at}");
    assert!(at.timestamp() <= now() + DAY + 60, "{resumes_at}");
    let words = format!(
        "Travail's copy fetched its 1 MB of the last 24 hours: it resumes at about {}.",
        at.format("%H:%M")
    );
    assert_eq!(limited.words, words);
    assert!(limited.copy.bytes[0] < limited.copy.bytes[1], "{limited:?}");
    assert!(
        limited.copy.days_left.is_some_and(|d| d >= 1),
        "{limited:?}"
    );
    let path: Vec<SyncState> = seen.iter().map(|s| s.state).collect();
    assert!(path.contains(&SyncState::Copying), "{path:?}");
    daemon.signal(Signal::TERM);
    assert!(daemon.ended().await.success(), "{}", daemon.log());
}

/// The days the budget makes the copy last, from "Avant de copier" on
/// (smoothness.md, sections 2.3 and 2.5): the background process's
/// estimate, under the budget the configuration says, in the copy panel's
/// words; the day it should end counted from a day given, not the clock.
#[tokio::test]
async fn the_panel_says_the_days_the_budget_makes_the_copy_last() {
    let bench = Bench::new();
    let bus = bench.sandbox.bus();
    let dovecot = bench.sandbox.gmail_dovecot();
    // About 5.5 MB: five budgets of 1 MB, and half of one.
    seed(&dovecot, 0, 220, 25_000);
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
    let mut daemon = bench.start_with(&vars).await;
    let client = daemon.connect(Origin::Cli, None).await;
    add(&client, &daemon).await;
    let mut seen = Vec::new();
    let waiting = until(&client, &daemon, &mut seen, is(SyncState::WaitingToStart)).await;
    let seconds = waiting.copy.seconds_left.expect("an estimate");
    assert!(seconds < DAY as u64, "under the 2 GB of a day: {waiting:?}");
    assert_eq!(
        copy_days::total(Lang::French, seconds, waiting.budget.of, true),
        "moins d\u{2019}une heure"
    );

    // The budget lowered by hand, as a person editing the file would.
    let config = bench.paths.config_file();
    let text = std::fs::read_to_string(&config).unwrap();
    std::fs::write(
        &config,
        text.replace("daily-budget-mb = 2000\n", "daily-budget-mb = 1\n"),
    )
    .unwrap();
    daemon.signal(Signal::HUP);
    daemon.logged("configuration read again").await;
    let lowered = until(&client, &daemon, &mut seen, |s| s.budget.of == 1_000_000).await;
    assert_eq!(lowered.copy.phase, Phase::NotStarted);
    let seconds = lowered.copy.seconds_left.expect("an estimate");
    let budget = lowered.budget.of;
    assert_eq!(
        copy_days::total(Lang::French, seconds, budget, true),
        "environ 5 jours, 1 Mo par jour\u{202F}: la limite de Gmail"
    );
    assert_eq!(
        copy_days::total(Lang::English, seconds, budget, true),
        "about 5 days, 1 MB a day: Gmail\u{2019}s limit"
    );
    let today = Day::new(2026, 12, 4).unwrap();
    let end = Day::from_days(today.to_days() + (seconds / DAY as u64) as i64);
    assert_eq!(
        copy_days::left(Lang::French, seconds, budget, true, Some(end), today),
        "environ 5 jours encore, 1 Mo par jour\u{202F}: la limite de Gmail\u{202F}; \
         fin vers le mer. 9 d\u{e9}c."
    );
    assert_eq!(
        copy_days::left(Lang::English, seconds, budget, true, None, today),
        "about 5 days left, 1 MB a day: Gmail\u{2019}s limit"
    );
    daemon.signal(Signal::TERM);
    assert!(daemon.ended().await.success(), "{}", daemon.log());
}

/// GNOME's accounts gave the account a new id (removed and added again in
/// GNOME's Settings): its sync finds it by its address and signs in, and
/// the background process writes the new id to the configuration (copy.md
/// section 5), the copy going on to its end.
#[tokio::test]
async fn a_new_gnome_id_found_signing_in_is_written_to_the_configuration() {
    const NEW_ID: &str = "account_1764000000_0";
    let bench = Bench::new();
    let bus = bench.sandbox.bus();
    let dovecot = bench.sandbox.gmail_dovecot();
    seed(&dovecot, 3, 2, 2_000);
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
    add(&client, &daemon).await;
    let config = || std::fs::read_to_string(bench.paths.config_file()).unwrap();
    assert!(config().contains(&format!("goa-account = \"{GOA_ID}\"")));

    goa.remove(GOA_ID);
    goa.add(GoaAccount::google(NEW_ID, IDENTITY));
    // The removal reaches the bus on the fake's own thread.
    let gnome = owl_secrets::GoaSignIn::on(bus.connection().await);
    let deadline = Instant::now() + PATIENCE;
    loop {
        let ids: Vec<String> = gnome
            .google_accounts()
            .await
            .expect("GNOME's accounts answer")
            .into_iter()
            .map(|a| a.id)
            .collect();
        if ids == [NEW_ID] {
            break;
        }
        assert!(Instant::now() < deadline, "{ids:?}");
        tokio::time::sleep(Duration::from_millis(20)).await;
    }

    client.start_copy(id("travail")).await.unwrap();
    let mut seen = Vec::new();
    until(&client, &daemon, &mut seen, is(SyncState::UpToDate)).await;
    daemon
        .logged("GNOME's account id written to the configuration")
        .await;
    let written = config();
    assert!(
        written.contains(&format!("goa-account = \"{NEW_ID}\"")) && !written.contains(GOA_ID),
        "{written}"
    );
    assert_eq!(sync_of(&client).await.state, SyncState::UpToDate);
}

/// Triage's budget (section 3): while the copy runs, a gesture the window
/// asks for reaches the server within 3 s, on the watch connection beside
/// the copy, and the copy goes on. What the test holds to is the order:
/// at the server while the copy still runs. The delay is printed, not
/// asserted: a bound on the wall clock fails by chance under load.
#[tokio::test]
async fn a_gesture_reaches_the_server_while_the_copy_runs() {
    let bench = Bench::new();
    let bus = bench.sandbox.bus();
    let dovecot = bench.sandbox.gmail_dovecot();
    // Enough of the rest that the copy still runs when the gesture is done.
    seed(&dovecot, 10, 100, 2_000);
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
    let daemon = bench.start_with(&vars).await;
    let client = daemon.connect(Origin::Cli, None).await;
    add(&client, &daemon).await;
    // The rest's bodies take a while.
    proxy.delay(Direction::ToClient, Duration::from_millis(10));
    client.start_copy(id("travail")).await.unwrap();
    let mut seen = Vec::new();
    until(&client, &daemon, &mut seen, |s| {
        s.state == SyncState::Copying && s.copy.phase == Phase::Rest
    })
    .await;
    let message: i64 = rusqlite::Connection::open_with_flags(
        bench.store_dir("travail").join(owl_store::DATABASE),
        rusqlite::OpenFlags::SQLITE_OPEN_READ_ONLY,
    )
    .unwrap()
    .query_row(
        "SELECT id FROM messages WHERE message_id LIKE '%m1.sync@%'",
        [],
        |r| r.get(0),
    )
    .unwrap();
    let window = daemon.connect(Origin::Window, None).await;
    let from = proxy.commands().len();
    let asked = Instant::now();
    window
        .gesture(
            id("travail"),
            owl_types::Gesture::on_messages(
                owl_types::GestureKind::MarkRead,
                vec![owl_types::LocalId(message)],
            ),
        )
        .await
        .unwrap();
    loop {
        let reached = proxy.commands()[from..]
            .iter()
            .any(|c| c.verb == "UID STORE" && c.line.ends_with("+FLAGS (\\Seen)"));
        if reached {
            break;
        }
        assert!(
            asked.elapsed() < WAIT,
            "not at the server\n{}",
            daemon.log()
        );
        tokio::time::sleep(Duration::from_millis(20)).await;
    }
    println!("at the server {:?} after the request", asked.elapsed());
    let sync = sync_of(&client).await;
    assert_eq!(sync.state, SyncState::Copying, "{sync:?}");
    proxy.delay(Direction::ToClient, Duration::ZERO);
}

/// Triage's section 9: on a mail the phone marked important, the user's
/// "Pas important" takes hocus-owl's label off on the server, and the
/// link's `undo` (the window's `z`) puts it back; readers follow each.
#[tokio::test]
async fn pas_important_takes_the_mark_off_the_server_and_undo_puts_it_back() {
    const MARK: &str = "Marqué important";
    let bench = Bench::new();
    let bus = bench.sandbox.bus();
    let dovecot = bench.sandbox.gmail_dovecot();
    seed(&dovecot, 2, 0, 2_000);
    let uid = dovecot.uids("INBOX")[0];
    dovecot.phone().label("INBOX", uid, MARK);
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
    add(&client, &daemon).await;
    client.start_copy(id("travail")).await.unwrap();
    let mut seen = Vec::new();
    until(&client, &daemon, &mut seen, is(SyncState::UpToDate)).await;

    let reader = owl_store::Reader::open(&bench.store_dir("travail"), &id("travail")).unwrap();
    let key: i64 = rusqlite::Connection::open_with_flags(
        bench.store_dir("travail").join(owl_store::DATABASE),
        rusqlite::OpenFlags::SQLITE_OPEN_READ_ONLY,
    )
    .unwrap()
    .query_row(
        "SELECT coalesce(thread, -id) FROM messages WHERE gm_msgid = ?1",
        [dovecot.msgid("INBOX", uid) as i64],
        |r| r.get(0),
    )
    .unwrap();
    let conversation = owl_types::ConversationId::from_key(key);
    let phone_s = Some(owl_store::Important::Marked {
        by: None,
        label: MARK.to_owned(),
    });
    assert_eq!(reader.important(conversation).unwrap(), phone_s);
    let window = daemon.connect(Origin::Window, None).await;
    let from = proxy.commands().len();
    window
        .gesture(
            id("travail"),
            owl_types::Gesture::on(owl_types::GestureKind::UnmarkImportant, vec![conversation]),
        )
        .await
        .unwrap();
    assert_eq!(reader.important(conversation).unwrap(), None, "at once");
    marked_on_the_server(&dovecot, uid, MARK, false, &daemon).await;
    assert!(
        proxy.commands()[from..]
            .iter()
            .any(|c| c.verb == "UID STORE"
                && c.line.ends_with("-X-GM-LABELS (\"Marqué important\")")),
        "{:?}",
        proxy.commands()[from..]
            .iter()
            .map(|c| &c.line)
            .collect::<Vec<_>>()
    );

    let undone = window.undo(id("travail")).await.unwrap();
    assert_eq!(
        undone.words,
        "Undone: 1 conversation marked as not important"
    );
    marked_on_the_server(&dovecot, uid, MARK, true, &daemon).await;
    assert_eq!(reader.important(conversation).unwrap(), phone_s);
}

/// Waits until the server's `uid` in INBOX carries the label `mark`, or not.
async fn marked_on_the_server(
    dovecot: &owl_bench::Dovecot<'_>,
    uid: u32,
    mark: &str,
    want: bool,
    daemon: &Daemon,
) {
    let keyword = owl_bench::label_keyword(mark);
    let deadline = Instant::now() + PATIENCE;
    while dovecot.flags("INBOX", uid).unwrap().contains(&keyword) != want {
        assert!(
            Instant::now() < deadline,
            "the mark is not {want} on the server\n{}",
            daemon.log()
        );
        tokio::time::sleep(Duration::from_millis(20)).await;
    }
}

/// While the copy lists headers, its `changed` come once a second at
/// most; while it brings bodies, those for them alone do, each saying what
/// moved; a mail appended meanwhile is `rows`, told without waiting for
/// the pace (smoothness.md, section 1.3).
#[tokio::test]
async fn changed_is_paced_while_a_copy_runs() {
    let bench = Bench::new();
    let bus = bench.sandbox.bus();
    let dovecot = bench.sandbox.gmail_dovecot();
    seed(&dovecot, 300, 2_700, 2_000);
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
    add(&client, &daemon).await;
    let mut seen = Vec::new();
    until(&client, &daemon, &mut seen, is(SyncState::WaitingToStart)).await;
    let subscriber = daemon.connect(Origin::Window, None).await;
    subscriber.subscribe(id("travail"), 0).await.unwrap();
    client.start_copy(id("travail")).await.unwrap();

    // The events in their order: each `changed` under the phase the last
    // `sync` said.
    let mut phase = Phase::NotStarted;
    let mut headers = Timed::default();
    let mut bodies = Timed::default();
    let mut headers_changed = 0u64;
    let mut paced = 0u64;
    let mut changed = Vec::new();
    let mut appended = false;
    let mut new_mail_told = false;
    let deadline = Instant::now() + PATIENCE;
    loop {
        // No bound between two events: the daemon tells only what moved
        // (copy.md section 10), and nothing moves while the copy fetches
        // and stores a range of 2,000 headers (section 6): under load,
        // over 10 s. The copy as a whole has its deadline.
        let event = tokio::time::timeout_at(deadline.into(), subscriber.next_event())
            .await
            .unwrap_or_else(|_| panic!("the copy did not end: {phase:?}\n{}", daemon.log()))
            .expect("the subscriber's link ended");
        match event {
            Event::Sync { sync, .. } => {
                phase = sync.copy.phase;
                headers.during(phase == Phase::Headers);
                bodies.during(matches!(phase, Phase::Recent | Phase::Rest));
                // Mid-rest, a new mail.
                if phase == Phase::Rest && sync.copy.rest[0] > 500 && !appended {
                    let mail = mail(9_999, 2_000);
                    dovecot.append("INBOX", &[(mail.as_slice(), now())]);
                    appended = true;
                }
                if sync.state == SyncState::UpToDate && new_mail_told {
                    break;
                }
            }
            Event::Changed { kinds, .. } => {
                assert!(
                    kinds.rows || kinds.flags || kinds.content,
                    "a changed naming nothing"
                );
                if phase == Phase::Headers {
                    headers_changed += 1;
                }
                if matches!(phase, Phase::Recent | Phase::Rest) && kinds.content_only() {
                    paced += 1;
                }
                if appended && kinds.rows {
                    new_mail_told = true;
                }
                changed.push((phase, kinds));
            }
            _ => {}
        }
        assert!(
            Instant::now() < deadline,
            "the copy did not end: {phase:?}\n{}",
            daemon.log()
        );
    }
    let others = changed
        .iter()
        .filter(|(p, k)| matches!(p, Phase::Recent | Phase::Rest) && !k.content_only())
        .count();
    let (headers_took, bodies_took) = (headers.took, bodies.took);
    println!(
        "{} changed; {headers_changed} over {headers_took:?} of headers; {paced} content-only \
         and {others} others over {bodies_took:?} of bodies",
        changed.len()
    );
    assert!(appended && new_mail_told, "{changed:?}");
    // Once a second, and one more as each phase ends: a slower machine
    // has more seconds, never more events a second.
    assert!(
        headers_changed <= headers_took.as_secs() + 2,
        "{headers_changed} changed in {headers_took:?} of headers"
    );
    assert!(
        paced <= bodies_took.as_secs() + 2,
        "{paced} content-only changed in {bodies_took:?}"
    );
}

/// How long a phase lasted, from the first `sync` that said it to the
/// first that did not.
#[derive(Default)]
struct Timed {
    from: Option<Instant>,
    took: Duration,
}

impl Timed {
    fn during(&mut self, now: bool) {
        match (now, self.from) {
            (true, None) => self.from = Some(Instant::now()),
            (false, Some(from)) if self.took.is_zero() => self.took = from.elapsed(),
            _ => {}
        }
    }
}
