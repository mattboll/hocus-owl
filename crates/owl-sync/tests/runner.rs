//! One account's sync kept running (copy.md section 7; ticket 3.8), on the
//! bench's Dovecot through the fault proxy, with and without its Gmail
//! layer and the fake GNOME accounts, on a schedule shrunk so that minutes
//! pass in a second: new mail stored within 5 s of its arrival in IDLE; an
//! hour of keeping up that changes nothing on the server; a frozen link
//! found and a session ended with its token shown as nothing (SYNC-60);
//! Trash's sweep (SYNC-61); an account on demand (S3); suspends and the
//! connection limit (SYNC-51), a resume while signing in and a stop while
//! the copy runs (#169); `[UNAVAILABLE]` three times while another
//! account goes on (SYNC-52, S2); a refused token (SYNC-70); offline and
//! back (S23). Each checks the server is as it was.

use std::collections::{BTreeMap, BTreeSet};
use std::net::SocketAddr;
use std::sync::{Arc, Mutex};
use std::time::{Duration, Instant};

use owl_bench::{
    Command, Event, FakeGoa, Gmail, GoaAccount, Locale, PASSWORD, Proxy, Sandbox, USER,
};
use owl_config::{Account, Presence};
use owl_imap::{Server, Wire};
use owl_secrets::{Credentials, GoaSignIn, ScriptedSignIn, Secret, SignIn, SignInOutcome, Who};
use owl_sync::{Backoff, Control, Opener, RunSettings, Runner, Schedule, State, StoreThread};
use tokio::sync::{mpsc, watch};
use tokio::task::JoinHandle;

use crate::bench::{BUDGET, Bench, T0, account, count, eventually, found, mail, mails, search};

const ADDRESS: &str = "_adalovelace@gmail.com";
/// As the user typed it at Google's sign-in: the dots rule finds it.
const IDENTITY: &str = "_Ada.Lovelace@gmail.com";
const GOA_ID: &str = "account_1763000000_0";

/// Minutes in tenths of seconds.
pub(crate) fn fast() -> Schedule {
    let ms = Duration::from_millis;
    Schedule {
        idle_renew: ms(2_500),
        gather: ms(200),
        regular: ms(300),
        sweep: ms(500),
        others: ms(1_000),
        on_demand: ms(2_000),
        heartbeat: ms(400),
        backoff_first: ms(200),
        backoff_max: ms(3_000),
        crowded_poll: ms(200),
        crowded_for: ms(6_000),
        limited_first: ms(6_000),
        limited_max: ms(24_000),
        suspend_check: ms(100),
        retry_error: ms(3_000),
        disk_retry: ms(1_000),
        later_check: ms(200),
        hold: ms(500),
        deferred_for: ms(6_000),
        check_every: ms(300),
        check_for: ms(2_000),
        drafts_every: ms(600),
    }
}

fn the_account(presence: Presence) -> Account {
    let mut account = Account::new(account(), "Travail", ADDRESS);
    account.presence = presence;
    account
}

fn server(addr: SocketAddr) -> Server {
    let mut server = Server::loopback(addr).expect("a loopback address");
    server.timeouts.connect = Duration::from_secs(10);
    server.timeouts.answer = Duration::from_secs(5);
    server.timeouts.done = Duration::from_secs(2);
    server
}

/// Signs in to the bench's Dovecot with its password.
pub(crate) fn password(
    addr: SocketAddr,
    presence: Presence,
    wire: &Wire,
) -> Opener<ScriptedSignIn> {
    Opener::new(
        the_account(presence),
        server(addr),
        scripted_password(),
        wire.clone(),
    )
}

/// A running account.
struct Running {
    controls: mpsc::UnboundedSender<Control>,
    state: watch::Receiver<State>,
    /// Every state it went through, in order.
    states: Arc<Mutex<Vec<State>>>,
    task: JoinHandle<()>,
}

fn run<I: SignIn + Send + Sync + 'static>(
    bench: &Bench<'_>,
    opener: Opener<I>,
    schedule: Schedule,
) -> Running {
    let _ = tracing_subscriber::fmt()
        .with_max_level(tracing::Level::DEBUG)
        .with_test_writer()
        .try_init();
    let storage = StoreThread::spawn(bench.open());
    let runner = Runner::new(
        opener,
        storage,
        bench.clock(),
        RunSettings {
            budget: BUDGET,
            schedule,
            account: crate::bench::facts_account(),
        },
    );
    let (controls, receiver) = mpsc::unbounded_channel();
    let (sender, state) = watch::channel(State::Connecting);
    let states = Arc::new(Mutex::new(Vec::new()));
    {
        let mut state = state.clone();
        let states = Arc::clone(&states);
        tokio::spawn(async move {
            while state.changed().await.is_ok() {
                let now = state.borrow_and_update().clone();
                states.lock().unwrap().push(now);
            }
        });
    }
    let task = tokio::spawn(async move { runner.run(receiver, &sender).await });
    Running {
        controls,
        state,
        states,
        task,
    }
}

impl Running {
    async fn until(&mut self, what: &str, within: Duration, done: impl Fn(&State) -> bool) {
        let waited = tokio::time::timeout(within, self.state.wait_for(|s| done(s))).await;
        assert!(
            matches!(waited, Ok(Ok(_))),
            "not {what} within {within:?}: {:?}",
            self.states.lock().unwrap()
        );
    }

    async fn up_to_date(&mut self) {
        self.until("up to date", Duration::from_secs(30), |s| {
            *s == State::UpToDate
        })
        .await;
    }

    /// The states since the first `UpToDate`.
    fn since_up_to_date(&self) -> Vec<State> {
        let states = self.states.lock().unwrap();
        let first = states.iter().position(|s| *s == State::UpToDate);
        first.map_or_else(Vec::new, |i| states[i..].to_vec())
    }

    async fn stop(self) {
        let _ = self.controls.send(Control::Stop);
        tokio::time::timeout(Duration::from_secs(30), self.task)
            .await
            .expect("the runner stops")
            .expect("the runner's task");
    }
}

/// Whole messages whose subject is `subject`.
fn stored(bench: &Bench<'_>, subject: &str) -> u64 {
    count(
        &bench.store,
        &format!(
            "SELECT count(*) FROM messages WHERE content = 'full' AND subject = '{}'",
            subject.replace('\'', "''")
        ),
    )
}

fn full(bench: &Bench<'_>) -> u64 {
    count(
        &bench.store,
        "SELECT count(*) FROM messages WHERE content = 'full'",
    )
}

/// The mailbox each command's connection had examined when it was sent.
fn examined(commands: &[Command]) -> Vec<String> {
    let mut at: BTreeMap<u64, String> = BTreeMap::new();
    commands
        .iter()
        .map(|c| {
            if c.verb == "EXAMINE" {
                let name = c.line.split_once("EXAMINE ").map_or("", |(_, r)| r);
                at.insert(
                    c.conn,
                    name.trim_end_matches(" (CONDSTORE)")
                        .trim_matches('"')
                        .to_owned(),
                );
            }
            at.get(&c.conn).cloned().unwrap_or_default()
        })
        .collect()
}

/// Every flag read again in `mailbox`: a flags fetch without
/// `CHANGEDSINCE`.
fn full_rereads(commands: &[Command], mailbox: &str) -> usize {
    commands
        .iter()
        .zip(examined(commands))
        .filter(|(c, m)| {
            m == mailbox
                && c.verb == "UID FETCH"
                && c.line.contains("(UID FLAGS")
                && !c.line.contains("BODY")
                && !c.line.contains("CHANGEDSINCE")
                && !c.line.contains(":*")
        })
        .count()
}

fn accepted(proxy: &Proxy) -> usize {
    proxy
        .record()
        .iter()
        .filter(|e| matches!(e, Event::Accepted { .. }))
        .count()
}

/// A new mail on Dovecot is stored within 5 s of its arrival, by IDLE: the
/// regular catch-up is far, the wake gathers 2 s as in the product.
async fn new_mail_within_five_seconds(gmail: bool) {
    let sandbox = Sandbox::new();
    let bench = Bench::new(&sandbox, gmail);
    bench.seed("INBOX", &mails(1, 20, |_| 2_000));
    bench.start();
    let schedule = Schedule {
        gather: Schedule::default().gather,
        regular: Duration::from_secs(600),
        sweep: Duration::from_secs(600),
        others: Duration::from_secs(600),
        heartbeat: Duration::from_secs(60),
        ..fast()
    };
    let wire = Wire::default();
    let mut running = run(
        &bench,
        password(bench.proxy.addr(), Presence::Notify, &wire),
        schedule,
    );
    running.up_to_date().await;
    eventually(Duration::from_secs(10), "IDLE", || {
        bench.proxy.commands().iter().any(|c| c.verb == "IDLE")
    })
    .await;
    let mut slowest = Duration::ZERO;
    for n in 1..=3 {
        bench.seed("INBOX", &[(mail(9, n, 3_000, None), T0)]);
        let subject = format!("Message {n} of 9");
        let took = eventually(Duration::from_secs(5), &subject, || {
            stored(&bench, &subject) == 1
        })
        .await;
        slowest = slowest.max(took);
        println!("new mail {n} stored {} ms after it came", took.as_millis());
    }
    let before = bench.snapshot();
    running.stop().await;
    assert_eq!(bench.snapshot(), before);
    assert!(wire.counts().refused.is_empty());
    println!("the slowest: {} ms", slowest.as_millis());
}

#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn new_mail_is_stored_within_five_seconds() {
    new_mail_within_five_seconds(false).await;
}

#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn new_mail_is_stored_within_five_seconds_on_gmail() {
    new_mail_within_five_seconds(true).await;
}

/// An hour of keeping up, on a schedule a 600th of the real one (6 s):
/// IDLE renewed, catch-ups every 3 minutes and 10, heartbeats, and the
/// token renewed at its half (it lasts the hour). Every HIGHESTMODSEQ and
/// flag unchanged; only allowed verbs; every flag read once only, at
/// start; no error shown.
#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn an_hour_of_keeping_up_changes_nothing() {
    let sandbox = Sandbox::new();
    let bus = sandbox.bus();
    let mut hour = GoaAccount::google(GOA_ID, IDENTITY);
    hour.token_lifetime = Duration::from_secs(6);
    let goa = FakeGoa::start(&bus, [hour]);
    let dovecot = sandbox.gmail_dovecot();
    let proxy = Proxy::gmail(
        dovecot.addr(),
        Gmail::new(Locale::French).tokens(goa.tokens()),
    );
    let bench = Bench::with(&sandbox, dovecot, proxy);
    let inbox = bench.seed("INBOX", &mails(1, 30, |_| 2_000));
    bench.seed("Archive", &mails(2, 10, |_| 2_000));
    bench.seed("Trash", &mails(3, 5, |_| 2_000));
    for uid in &inbox[..6] {
        bench
            .dovecot
            .phone()
            .flag("INBOX", *uid, "Projets/&AMk-t&AOk-");
    }
    bench.start();
    let before = bench.snapshot();
    let wire = Wire::default();
    let opener = Opener::new(
        the_account(Presence::Notify),
        server(bench.proxy.addr()),
        GoaSignIn::on(bus.connection().await),
        wire.clone(),
    );
    let schedule = Schedule {
        idle_renew: Duration::from_millis(2_500),
        gather: Duration::from_millis(200),
        regular: Duration::from_millis(300),
        others: Duration::from_millis(1_000),
        heartbeat: Duration::from_millis(400),
        ..fast()
    };
    let mut running = run(&bench, opener, schedule);
    running.up_to_date().await;
    let started = Instant::now();
    let logins = accepted(&bench.proxy);
    // The hour is its events, not a span of the wall clock: IDLE taken
    // again and the token renewed at its half (after IDLE's renewal), new
    // sessions for both.
    let count = |verb: &str| {
        let commands = bench.proxy.commands();
        commands.iter().filter(|c| c.verb == verb).count()
    };
    eventually(
        Duration::from_secs(30),
        "IDLE and the token renewed",
        || count("IDLE") >= 3 && accepted(&bench.proxy) - logins >= 2,
    )
    .await;
    let shown = running.since_up_to_date();
    running.stop().await;
    assert!(shown.iter().all(|s| *s == State::UpToDate), "{shown:?}");

    assert_eq!(bench.snapshot(), before, "the server changed");
    let counts = wire.counts();
    assert!(counts.refused.is_empty(), "{counts:?}");
    let allowed: BTreeSet<&str> = [
        "CAPABILITY",
        "ID",
        "ENABLE",
        "AUTHENTICATE",
        "LOGIN",
        "LIST",
        "STATUS",
        "EXAMINE",
        "UNSELECT",
        "NOOP",
        "IDLE",
        "GETQUOTAROOT",
        "LOGOUT",
        "UID FETCH",
        "UID SEARCH",
        "DONE",
    ]
    .into();
    let commands = bench.proxy.commands();
    for c in &commands {
        assert!(allowed.contains(c.verb.as_str()), "{} sent", c.verb);
    }
    let all_mail = Locale::French.all_mail();
    assert_eq!(
        full_rereads(&commands, all_mail),
        1,
        "every flag read again"
    );
    let idles = commands.iter().filter(|c| c.verb == "IDLE").count();
    let renewed = accepted(&bench.proxy) - logins;
    println!(
        "an hour in {} ms: {} commands, {idles} IDLE, {renewed} sessions renewed",
        started.elapsed().as_millis(),
        commands.len()
    );
    drop(goa);
}

/// SYNC-60: every connection frozen, passing nothing either way without
/// closing. The dead links are found (IDLE's `DONE` unanswered, the
/// heartbeat's `NOOP`), new connections made, and the new mail shown.
#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn a_frozen_link_is_found_and_the_new_mail_shown() {
    let sandbox = Sandbox::new();
    let bench = Bench::new(&sandbox, false);
    bench.seed("INBOX", &mails(1, 10, |_| 2_000));
    bench.start();
    let schedule = Schedule {
        idle_renew: Duration::from_millis(1_500),
        regular: Duration::from_secs(600),
        sweep: Duration::from_secs(600),
        heartbeat: Duration::from_millis(1_000),
        ..fast()
    };
    let mut server = server(bench.proxy.addr());
    server.timeouts.answer = Duration::from_secs(2);
    server.timeouts.done = Duration::from_secs(1);
    let opener = Opener::new(
        the_account(Presence::Notify),
        server,
        scripted_password(),
        Wire::default(),
    );
    let mut running = run(&bench, opener, schedule);
    running.up_to_date().await;
    eventually(Duration::from_secs(10), "IDLE", || {
        bench.proxy.commands().iter().any(|c| c.verb == "IDLE")
    })
    .await;
    let before = accepted(&bench.proxy);

    bench.proxy.freeze();
    bench.seed("INBOX", &[(mail(9, 1, 3_000, None), T0)]);
    let took = eventually(Duration::from_secs(15), "the new mail", || {
        stored(&bench, "Message 1 of 9") == 1
    })
    .await;
    println!("frozen: the new mail shown after {} ms", took.as_millis());
    assert!(accepted(&bench.proxy) > before, "no new connection");
    bench.proxy.thaw();
    let snapshot = bench.snapshot();
    running.stop().await;
    assert_eq!(bench.snapshot(), snapshot);
}

/// #84: up to date and idling when the network goes. Nothing else is due
/// for ten minutes: only IDLE's check of the link can tell.
async fn idling_then_cut_off(frozen: bool) {
    let sandbox = Sandbox::new();
    let bench = Bench::new(&sandbox, false);
    bench.seed("INBOX", &mails(1, 10, |_| 2_000));
    bench.start();
    let renew = Duration::from_millis(1_000);
    let schedule = Schedule {
        idle_renew: renew,
        regular: Duration::from_secs(600),
        sweep: Duration::from_secs(600),
        others: Duration::from_secs(600),
        heartbeat: Duration::from_secs(600),
        ..fast()
    };
    let server = server(bench.proxy.addr());
    let done = server.timeouts.done;
    let opener = Opener::new(
        the_account(Presence::Notify),
        server,
        scripted_password(),
        Wire::default(),
    );
    let mut running = run(&bench, opener, schedule);
    running.up_to_date().await;
    // *Work* at rest: the catch-up IDLE's start woke done, nothing sent
    // on its connection for half a second.
    eventually(Duration::from_secs(10), "work at rest", || {
        let commands = bench.proxy.commands();
        let Some(watch) = commands.iter().find(|c| c.verb == "IDLE").map(|c| c.conn) else {
            return false;
        };
        commands
            .iter()
            .rfind(|c| c.conn != watch)
            .is_some_and(|c| c.at.elapsed() > Duration::from_millis(500))
    })
    .await;
    let snapshot = bench.snapshot();

    // New connections refused, as without a network; the open ones cut,
    // or silent (a black hole: no reset, nothing either way).
    bench.proxy.refuse(true);
    let cut_at = Instant::now();
    let bound = if frozen {
        bench.proxy.freeze();
        // copy.md section 7: IDLE's check, then `DONE`'s timeout; then
        // the first reconnection, refused.
        renew + done + fast().backoff_first + Duration::from_secs(1)
    } else {
        bench.proxy.cut();
        fast().backoff_first + Duration::from_secs(1)
    };
    running
        .until("offline", bound, |s| matches!(s, State::Offline { .. }))
        .await;
    println!(
        "{}: offline after {} ms (bound {} ms)",
        if frozen { "frozen" } else { "cut" },
        cut_at.elapsed().as_millis(),
        bound.as_millis()
    );

    bench.proxy.thaw();
    bench.proxy.refuse(false);
    running.up_to_date().await;
    running.stop().await;
    assert_eq!(bench.snapshot(), snapshot);
}

/// #84: the connections cut while idling: offline at once, not at the
/// next catch-up.
#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn an_idle_account_cut_off_turns_offline_at_once() {
    idling_then_cut_off(false).await;
}

/// #84: the connections silent while idling (SYNC-60's black hole):
/// offline within IDLE's check and `DONE`'s timeout.
#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn an_idle_account_frozen_turns_offline_within_the_check() {
    idling_then_cut_off(true).await;
}

fn scripted_password() -> ScriptedSignIn {
    let sign_in = ScriptedSignIn::default();
    sign_in.set(
        &account(),
        SignInOutcome::Credentials(Credentials::AppPassword {
            user: USER.to_owned(),
            password: Secret::new(PASSWORD),
        }),
    );
    sign_in
}

/// GNOME's accounts, whose tokens the sync thinks good for an hour more
/// than they are: Gmail ends the sessions first.
struct LateRenewal(GoaSignIn);

impl SignIn for LateRenewal {
    async fn credentials(&self, who: &Who<'_>) -> SignInOutcome {
        match self.0.credentials(who).await {
            SignInOutcome::Credentials(Credentials::OAuth2 {
                user,
                token,
                expires,
                goa_account,
                ..
            }) => SignInOutcome::Credentials(Credentials::OAuth2 {
                user,
                token,
                expires,
                renew_at: expires + Duration::from_secs(3600),
                goa_account,
            }),
            other => other,
        }
    }
}

/// SYNC-60: Gmail closes each session when its token ends. It is planned:
/// no state but up to date, no flag read again, new mail still comes.
#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn a_session_closed_at_its_token_s_end_shows_nothing() {
    let sandbox = Sandbox::new();
    let bus = sandbox.bus();
    let mut short = GoaAccount::google(GOA_ID, IDENTITY);
    short.token_lifetime = Duration::from_secs(3);
    let goa = FakeGoa::start(&bus, [short]);
    let dovecot = sandbox.gmail_dovecot();
    let proxy = Proxy::gmail(
        dovecot.addr(),
        Gmail::new(Locale::French).tokens(goa.tokens()),
    );
    let bench = Bench::with(&sandbox, dovecot, proxy);
    bench.seed("INBOX", &mails(1, 10, |_| 2_000));
    bench.start();
    let opener = Opener::new(
        the_account(Presence::Notify),
        server(bench.proxy.addr()),
        LateRenewal(GoaSignIn::on(bus.connection().await)),
        Wire::default(),
    );
    let mut running = run(&bench, opener, fast());
    running.up_to_date().await;

    let mut closed = 0;
    let until = Instant::now() + Duration::from_secs(8);
    let mut seeded = false;
    while Instant::now() < until {
        closed += bench.proxy.gmail_layer().close_expired();
        if !seeded && closed >= 2 {
            bench.seed("INBOX", &[(mail(9, 1, 3_000, None), T0)]);
            seeded = true;
        }
        tokio::time::sleep(Duration::from_millis(50)).await;
    }
    assert!(closed >= 3, "Gmail closed {closed} sessions");
    eventually(Duration::from_secs(5), "the new mail", || {
        stored(&bench, "Message 1 of 9") == 1
    })
    .await;
    let shown = running.since_up_to_date();
    let snapshot = bench.snapshot();
    running.stop().await;
    assert!(shown.iter().all(|s| *s == State::UpToDate), "{shown:?}");
    let commands = bench.proxy.commands();
    assert_eq!(full_rereads(&commands, Locale::French.all_mail()), 1);
    assert_eq!(bench.snapshot(), snapshot);
    drop(goa);
}

/// SYNC-61: a flag "the phone" sets in Trash is seen within its sweep
/// (10 minutes: a second here), while the regular catch-up is far.
#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn a_change_in_trash_is_seen_within_its_sweep() {
    let sandbox = Sandbox::new();
    let bench = Bench::new(&sandbox, true);
    bench.seed("INBOX", &mails(1, 5, |_| 2_000));
    let trash = bench.seed("Trash", &mails(2, 3, |_| 2_000));
    bench.start();
    let schedule = Schedule {
        regular: Duration::from_secs(600),
        others: Duration::from_millis(1_000),
        ..fast()
    };
    let mut running = run(
        &bench,
        password(bench.proxy.addr(), Presence::Notify, &Wire::default()),
        schedule,
    );
    let copied = bench.proxy.commands().len();
    running.up_to_date().await;
    // The first sweep reads Trash's checkpoint after the copy.
    eventually(Duration::from_secs(5), "the first sweep of Trash", || {
        bench.proxy.commands()[copied..]
            .iter()
            .any(|c| c.line.contains(Locale::French.name_utf7("Trash").unwrap()))
    })
    .await;
    bench.dovecot.phone().flag("Trash", trash[1], "\\Flagged");
    let snapshot = bench.snapshot();
    let took = eventually(Duration::from_secs(4), "the flag", || {
        count(
            &bench.store,
            "SELECT count(*) FROM messages WHERE flags LIKE '%\\Flagged%'",
        ) == 1
    })
    .await;
    println!("Trash's flag seen after {} ms", took.as_millis());
    running.stop().await;
    assert_eq!(bench.snapshot(), snapshot);
}

/// S3: an account on demand is copied whole, never opens IDLE, holds one
/// connection at most, and catches up on its own schedule (30 minutes:
/// two seconds here).
#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn an_account_on_demand_opens_no_idle_and_ends_complete() {
    let sandbox = Sandbox::new();
    let bench = Bench::new(&sandbox, false);
    bench.seed("INBOX", &mails(1, 30, |_| 2_000));
    bench.seed("Archive", &mails(2, 10, |_| 2_000));
    bench.start();
    let wire = Wire::default();
    let mut running = run(
        &bench,
        password(bench.proxy.addr(), Presence::OnDemand, &wire),
        fast(),
    );
    running.up_to_date().await;
    eventually(Duration::from_secs(10), "the whole copy", || {
        full(&bench) == 40
    })
    .await;
    assert_eq!(
        bench.open().sync_state().unwrap().phase,
        owl_store::CopyPhase::Done
    );
    bench.seed("INBOX", &[(mail(9, 1, 3_000, None), T0)]);
    eventually(Duration::from_secs(6), "the new mail", || {
        stored(&bench, "Message 1 of 9") == 1
    })
    .await;
    let snapshot = bench.snapshot();
    running.stop().await;
    let commands = bench.proxy.commands();
    assert!(!commands.iter().any(|c| c.verb == "IDLE"), "IDLE sent");
    assert_eq!(wire.counts().most_open, 1, "one connection at most");
    assert_eq!(bench.snapshot(), snapshot);
}

/// A stop while the copy runs ends the runner after the batch in flight,
/// never at the copy's end: its turns between batches never rest, and the
/// stop waited there for the whole copy (#169).
#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn a_stop_while_the_copy_runs_ends_it_after_the_batch_in_flight() {
    const MAILS: u64 = 600;
    let sandbox = Sandbox::new();
    let bench = Bench::new(&sandbox, false);
    bench.seed("INBOX", &mails(1, MAILS as u32, |_| 30_000));
    bench.start();
    // Slow enough that the copy is far from done when the stop comes.
    bench
        .proxy
        .delay(owl_bench::Direction::ToClient, Duration::from_millis(1));
    let wire = Wire::default();
    let running = run(
        &bench,
        password(bench.proxy.addr(), Presence::Notify, &wire),
        fast(),
    );
    eventually(Duration::from_secs(30), "the first bodies", || {
        full(&bench) > 0
    })
    .await;
    let asked = Instant::now();
    running.stop().await;
    let stored = full(&bench);
    eprintln!(
        "stopped {:?} after it was asked, {stored} of {MAILS} whole",
        asked.elapsed()
    );
    assert!(stored < MAILS, "the stop waited for the whole copy");
}

/// SYNC-51: the proxy takes 3 connections at most; three resumes from
/// suspend each close both connections without `LOGOUT` and open new ones:
/// never more than 2 of ours at once, none left open.
#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn three_suspends_never_hold_more_than_two_connections() {
    let sandbox = Sandbox::new();
    let bench = Bench::new(&sandbox, false);
    bench.seed("INBOX", &mails(1, 10, |_| 2_000));
    bench.start();
    bench.proxy.limit(Some(3));
    let wire = Wire::default();
    let mut running = run(
        &bench,
        password(bench.proxy.addr(), Presence::Notify, &wire),
        fast(),
    );
    running.up_to_date().await;
    let idles = |conns: &[u64]| {
        bench
            .proxy
            .commands()
            .iter()
            .any(|c| c.verb == "IDLE" && conns.contains(&c.conn))
    };
    eventually(Duration::from_secs(10), "IDLE", || {
        idles(&open_conns(&bench.proxy.record()))
    })
    .await;
    for n in 1..=3 {
        // The proxy hears a close on its own threads: a moment later.
        eventually(Duration::from_secs(5), "two connections open", || {
            open_conns(&bench.proxy.record()).len() == 2
        })
        .await;
        let before = accepted(&bench.proxy);
        let open: Vec<u64> = open_conns(&bench.proxy.record());
        bench.clock().suspend(3_600);
        // Two connections opened since, one of them watching. (IDLEs
        // counted over the whole run let the next suspend land while the
        // watch was still signing in: a connection opened once the resume
        // was heard rightly stays, and the count never came.)
        eventually(Duration::from_secs(15), "both connections again", || {
            let since = accepted_since(&bench.proxy, before);
            since.len() >= 2 && idles(&since)
        })
        .await;
        // The old ones were closed, never logged out. (Whether the proxy
        // hears our side's close first or its own write fail first is
        // the threads' race; our side's count is below.)
        let closed = |record: &[Event]| {
            open.iter().all(|conn| {
                record
                    .iter()
                    .any(|e| matches!(e, Event::ClientClosed { conn: c } | Event::Closed { conn: c } if c == conn))
            })
        };
        let deadline = Instant::now() + Duration::from_secs(5);
        while !closed(&bench.proxy.record()) {
            assert!(
                Instant::now() < deadline,
                "suspend {n}: {open:?} not all closed: {:?}",
                bench.proxy.record()
            );
            tokio::time::sleep(Duration::from_millis(20)).await;
        }
        let commands = bench.proxy.commands();
        assert!(
            !commands
                .iter()
                .any(|c| c.verb == "LOGOUT" && open.contains(&c.conn)),
            "a LOGOUT on a connection a suspend left"
        );
    }
    running.up_to_date().await;
    let snapshot = bench.snapshot();
    running.stop().await;
    // Counted on our side: the proxy hears a close a moment after it.
    let counts = wire.counts();
    assert_eq!(counts.most_open, 2, "{counts:?}");
    assert_eq!(counts.open, 0);
    eventually(Duration::from_secs(5), "every connection closed", || {
        open_conns(&bench.proxy.record()).is_empty()
    })
    .await;
    assert_eq!(bench.snapshot(), snapshot);
}

/// A resume heard while a connection signs in: begun before the sleep, it
/// is closed too, never logged out, and opened again; it stayed, and the
/// count of connections opened after the resume never came (#169).
#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn a_resume_while_signing_in_opens_that_connection_again() {
    let sandbox = Sandbox::new();
    let bench = Bench::new(&sandbox, false);
    bench.seed("INBOX", &mails(1, 10, |_| 2_000));
    bench.start();
    let wire = Wire::default();
    let mut running = run(
        &bench,
        password(bench.proxy.addr(), Presence::Notify, &wire),
        fast(),
    );
    running.up_to_date().await;
    let idles = |conns: &[u64]| {
        bench
            .proxy
            .commands()
            .iter()
            .any(|c| c.verb == "IDLE" && conns.contains(&c.conn))
    };
    eventually(Duration::from_secs(10), "IDLE", || {
        idles(&open_conns(&bench.proxy.record()))
    })
    .await;
    // The first sign-in after a resume waits, and the machine sleeps again
    // meanwhile: heard within a few `suspend_check`s (else nothing is
    // tested, and nothing fails).
    bench.proxy.hold("LOGIN", "");
    bench.clock().suspend(3_600);
    let held = tokio::task::block_in_place(|| bench.proxy.held());
    let before = accepted(&bench.proxy);
    bench.clock().suspend(3_600);
    tokio::time::sleep(Duration::from_secs(1)).await;
    bench.proxy.release();
    eventually(
        Duration::from_secs(15),
        "the held connection closed",
        || !open_conns(&bench.proxy.record()).contains(&held.conn),
    )
    .await;
    eventually(Duration::from_secs(15), "both connections again", || {
        let since = accepted_since(&bench.proxy, before);
        since.len() >= 2 && idles(&since)
    })
    .await;
    assert!(
        !bench
            .proxy
            .commands()
            .iter()
            .any(|c| c.verb == "LOGOUT" && c.conn == held.conn),
        "a LOGOUT on a connection begun before the resume"
    );
    running.up_to_date().await;
    running.stop().await;
    assert_eq!(wire.counts().most_open, 2, "{:?}", wire.counts());
}

/// The connections the proxy accepted after its first `before`.
fn accepted_since(proxy: &Proxy, before: usize) -> Vec<u64> {
    proxy
        .record()
        .iter()
        .filter_map(|e| match e {
            Event::Accepted { conn } => Some(*conn),
            _ => None,
        })
        .skip(before)
        .collect()
}

/// Connections of ours still open, by the proxy's record.
fn open_conns(record: &[Event]) -> Vec<u64> {
    let mut open = BTreeSet::new();
    for e in record {
        match e {
            Event::Accepted { conn } => {
                open.insert(*conn);
            }
            Event::ClientClosed { conn } | Event::Closed { conn } | Event::Cut { conn } => {
                open.remove(conn);
            }
            _ => {}
        }
    }
    open.into_iter().collect()
}

/// The reconnection's delays (copy.md section 7): from the first, doubling
/// to the ceiling, each within ±20%, so each longer than the one before
/// until the ceiling; never shorter than a server's own wait; a reset
/// starts from the first again. Bounds, so whatever the jitter's seed.
#[test]
fn backoff_doubles_within_its_jitter_up_to_its_ceiling() {
    let sched = Schedule {
        backoff_first: Duration::from_millis(400),
        backoff_max: Duration::from_millis(3_000),
        ..fast()
    };
    for _ in 0..100 {
        let mut backoff = Backoff::new(&sched);
        let mut before = Duration::ZERO;
        for k in 0..8 {
            let nominal = (sched.backoff_first * 2u32.pow(k)).min(sched.backoff_max);
            let delay = backoff.next(Duration::ZERO);
            assert!(
                delay >= nominal.mul_f64(0.8) && delay <= nominal.mul_f64(1.2),
                "try {k}: {delay:?} outside ±20% of {nominal:?}"
            );
            if nominal < sched.backoff_max {
                assert!(delay > before, "try {k}: {delay:?} after {before:?}");
            }
            before = delay;
        }
        let server = Duration::from_secs(10);
        assert!(backoff.next(server) >= server);
        backoff.reset();
        let delay = backoff.next(Duration::ZERO);
        assert!(
            delay <= sched.backoff_first.mul_f64(1.2),
            "after a reset: {delay:?}"
        );
    }
}

/// SYNC-52, S2: `NO [UNAVAILABLE]` three times in a row: each try comes
/// later than the one before, then the account is up to date; a second
/// account copies meanwhile, never waiting on the first.
///
/// Load only lengthens what the wall clock measures here (#288): the
/// tries' gaps are held to the backoff's floors, not to each other (the
/// jitter's bounds are `backoff_doubles_within_its_jitter_up_to_its_ceiling`'s),
/// and the second account copies while the first's LIST is held, not
/// within the first's delays.
#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
async fn unavailable_three_times_waits_longer_each_time_while_another_account_goes_on() {
    let first = Sandbox::new();
    let second = Sandbox::new();
    let one = Bench::new(&first, false);
    let two = Bench::new(&second, false);
    one.seed("INBOX", &mails(1, 10, |_| 2_000));
    one.start();
    two.seed("INBOX", &mails(2, 60, |_| 2_000));
    two.start();
    let schedule = Schedule {
        backoff_first: Duration::from_millis(400),
        regular: Duration::from_secs(600),
        sweep: Duration::from_secs(600),
        ..fast()
    };
    let mut running = run(
        &one,
        password(one.proxy.addr(), Presence::Notify, &Wire::default()),
        schedule,
    );
    running.up_to_date().await;
    let snapshot = one.snapshot();

    one.proxy
        .answer_no("LIST", "[UNAVAILABLE] Try again later (Failure)", 3);
    one.proxy.hold("LIST", "");
    one.proxy.cut();
    let mut other = run(
        &two,
        password(two.proxy.addr(), Presence::Notify, &Wire::default()),
        fast(),
    );
    other.up_to_date().await;
    eventually(Duration::from_secs(5), "the second account's copy", || {
        full(&two) == 60
    })
    .await;
    // The first account's server has not answered its LIST yet: the
    // second copied whole without it.
    one.proxy.held();
    assert!(
        refused_lists(&one.proxy).is_empty(),
        "the first account's LIST was answered before the second's copy ended"
    );
    one.proxy.release();
    eventually(
        Duration::from_secs(20),
        "three refusals, then a LIST",
        || {
            let refused = refused_lists(&one.proxy).len();
            refused == 3 && lists(&one.proxy).len() > 4
        },
    )
    .await;
    running.up_to_date().await;
    let refused = refused_lists(&one.proxy);
    let tries: Vec<Instant> = lists(&one.proxy)
        .into_iter()
        .filter(|at| *at >= refused[0])
        .take(4)
        .collect();
    let gaps: Vec<Duration> = tries.windows(2).map(|w| w[1] - w[0]).collect();
    println!("tries {gaps:?} apart");
    assert_eq!(gaps.len(), 3, "tries {tries:?}");
    // A try comes once the delay after the refusal before it is over: at
    // least the delay's floor, doubling (the first gap holds the hold too).
    for (k, gap) in gaps.iter().enumerate() {
        let floor = schedule.backoff_first.mul_f64(0.8) * 2u32.pow(k as u32);
        assert!(
            *gap >= floor,
            "try {k}: {gap:?} apart, under {floor:?}: {gaps:?}"
        );
    }
    running.stop().await;
    other.stop().await;
    assert_eq!(one.snapshot(), snapshot);
}

/// When each LIST was sent.
fn lists(proxy: &Proxy) -> Vec<Instant> {
    proxy
        .commands()
        .iter()
        .filter(|c| c.verb == "LIST")
        .map(|c| c.at)
        .collect()
}

/// When each LIST the proxy answered `NO` was sent.
fn refused_lists(proxy: &Proxy) -> Vec<Instant> {
    let record = proxy.record();
    let commands = proxy.commands();
    record
        .iter()
        .filter_map(|e| match e {
            Event::AnsweredNo { conn, tag, .. } => commands
                .iter()
                .find(|c| c.conn == *conn && c.tag == *tag)
                .map(|c| c.at),
            _ => None,
        })
        .collect()
}

/// SYNC-70: the token refused: one new token, then *needs sign-in*, no
/// more logins, and the copy still searchable; signed in again, the copy
/// resumes and ends.
#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn a_refused_token_stops_the_account_until_it_is_signed_in_again() {
    let sandbox = Sandbox::new();
    let bus = sandbox.bus();
    let goa = FakeGoa::start(&bus, [GoaAccount::google(GOA_ID, IDENTITY)]);
    let dovecot = sandbox.gmail_dovecot();
    let proxy = Proxy::gmail(
        dovecot.addr(),
        Gmail::new(Locale::French).tokens(goa.tokens()),
    );
    let bench = Bench::with(&sandbox, dovecot, proxy);
    bench.seed("INBOX", &mails(1, 40, |_| 2_000));
    bench.start();
    // Mid-copy: the headers, and a few bodies, under a tiny budget.
    {
        let storage = StoreThread::spawn(bench.open());
        let clock = bench.clock();
        let copy = owl_sync::Copy::new(&storage, &clock, crate::bench::settings(90_000));
        let mut session = crate::bench::connect(bench.proxy.addr()).await;
        let outcome = copy.run(&mut session).await.unwrap();
        assert!(
            matches!(outcome, owl_sync::Outcome::Limited { .. }),
            "{outcome:?}"
        );
        let _ = session.logout().await;
    }
    let whole = full(&bench);
    assert!(whole < 40, "{whole} whole already");
    let snapshot = bench.snapshot();

    // GNOME's accounts hold a token, which Google then revokes: GNOME
    // cannot know, and gives it again.
    let mut first = Opener::new(
        the_account(Presence::Notify),
        server(bench.proxy.addr()),
        GoaSignIn::on(bus.connection().await),
        Wire::default(),
    );
    first.open().await.unwrap().session.logout().await.unwrap();
    goa.revoke(GOA_ID);
    let before = accepted(&bench.proxy);
    let opener = Opener::new(
        the_account(Presence::Notify),
        server(bench.proxy.addr()),
        GoaSignIn::on(bus.connection().await),
        Wire::default(),
    );
    let mut running = run(&bench, opener, fast());
    running
        .until("needs sign-in", Duration::from_secs(15), |s| {
            matches!(s, State::NeedsSignIn { .. })
        })
        .await;
    assert_eq!(accepted(&bench.proxy) - before, 2, "one try, one new token");
    tokio::time::sleep(Duration::from_secs(2)).await;
    assert_eq!(accepted(&bench.proxy) - before, 2, "no login after");
    assert_eq!(found(&bench.store, "\"message 30 of 1\""), 1);

    goa.sign_in_again(GOA_ID);
    running.controls.send(Control::SignedInAgain).unwrap();
    running.up_to_date().await;
    eventually(Duration::from_secs(10), "the whole copy", || {
        full(&bench) == 40
    })
    .await;
    running.stop().await;
    assert_eq!(bench.snapshot(), snapshot);
}

/// S23: the server out of reach: offline, each try later than the one
/// before, and the copy searched and read meanwhile; back, one catch-up
/// reads every flag again, once.
#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn offline_then_back_with_one_catch_up() {
    let sandbox = Sandbox::new();
    let bench = Bench::new(&sandbox, false);
    bench.seed("INBOX", &mails(1, 10, |_| 2_000));
    bench.start();
    let schedule = Schedule {
        regular: Duration::from_secs(600),
        sweep: Duration::from_secs(600),
        ..fast()
    };
    let mut running = run(
        &bench,
        password(bench.proxy.addr(), Presence::Notify, &Wire::default()),
        schedule,
    );
    running.up_to_date().await;
    let snapshot = bench.snapshot();

    bench.proxy.refuse(true);
    bench.proxy.cut();
    running
        .until("offline", Duration::from_secs(10), |s| {
            matches!(s, State::Offline { .. })
        })
        .await;
    let mut times: Vec<Instant> = Vec::new();
    let mut seen = 0;
    while times.len() < 4 {
        let refused = bench
            .proxy
            .record()
            .iter()
            .filter(|e| matches!(e, Event::Refused { .. }))
            .count();
        if refused > seen {
            times.extend((seen..refused).map(|_| Instant::now()));
            seen = refused;
        }
        tokio::time::sleep(Duration::from_millis(5)).await;
    }
    let gaps: Vec<Duration> = times.windows(2).map(|w| w[1] - w[0]).collect();
    println!("offline: tries {gaps:?} apart");
    assert!(gaps.windows(2).all(|g| g[1] > g[0]), "{gaps:?}");
    // The copy, meanwhile: searched and read.
    assert_eq!(found(&bench.store, "word4 \"message 4 of 1\""), 1);
    let reader = owl_store::Reader::open(&bench.store, &account()).unwrap();
    let hit = search(&reader, "\"message 4 of 1\"", 1).page[0].newest;
    assert!(!reader.read_raw(hit).unwrap().is_empty());

    let cut_at = bench.proxy.commands().len();
    bench.proxy.refuse(false);
    running.up_to_date().await;
    // Its catch-up's turn ends in IDLE: a second reread would come before.
    eventually(Duration::from_secs(5), "IDLE after the catch-up", || {
        bench.proxy.commands()[cut_at..]
            .iter()
            .any(|c| c.verb == "IDLE")
    })
    .await;
    let commands = bench.proxy.commands();
    assert_eq!(full_rereads(&commands[cut_at..], "INBOX"), 1);
    running.stop().await;
    assert_eq!(bench.snapshot(), snapshot);
}
