//! SYNC-50 and S30: 2,000 messages copied under a scaled budget on a test
//! clock, the copying process killed (SIGKILL) 20 times at random moments,
//! with and without the Gmail layer. At the end: every message whole and
//! byte-identical; the bodies' bytes at most 1.05 times the mailbox's; no
//! message whose bytes were durable at a kill fetched after it; no rolling
//! 24 hours of the ledger over the budget; the server unchanged.

use std::collections::BTreeMap;
use std::process::{Command, Stdio};
use std::time::{Duration, Instant};

use owl_bench::{Helper, Sandbox};
use owl_store::{Options, Store};
use owl_sync::{Clock, Outcome, Storage, StoreThread};

use crate::bench::{
    Bench, DAY, T0, account, assert_windows_under, body_fetches, copy_until_done, count, durable,
    full_blobs, mail, sha, size_of,
};

/// The scaled budget: the mailbox needs about six of its days.
const BUDGET: u64 = 8_000_000;
const KILLS: usize = 20;

/// The child the tests below start and kill: copies until done.
#[test]
#[ignore = "started by the tests of this file"]
fn child() {
    let Some(store) = std::env::var_os("OWL_SYNC_STORE") else {
        return;
    };
    let var = |name: &str| std::env::var(name).unwrap();
    let addr = var("OWL_SYNC_PROXY").parse().unwrap();
    let clock = owl_sync::clock::TestClock::at(std::path::Path::new(&var("OWL_SYNC_CLOCK")), T0);
    let budget = var("OWL_SYNC_BUDGET").parse().unwrap();
    let runtime = tokio::runtime::Builder::new_current_thread()
        .enable_all()
        .build()
        .unwrap();
    let outcome = runtime.block_on(async {
        let store = Store::open(
            std::path::Path::new(&store),
            &account(),
            Options { reserve: 1_000_000 },
        )
        .unwrap();
        let storage = StoreThread::spawn(store);
        copy_until_done(&storage, &clock, addr, budget).await
    });
    assert_eq!(outcome, Outcome::Done);
    println!("done");
}

fn spawn(bench: &Bench<'_>) -> Helper {
    let mut command = Command::new(std::env::current_exe().unwrap());
    command
        .args(["copy_kills::child", "--exact", "--ignored", "--nocapture"])
        .env_clear()
        .envs(bench.sandbox.vars())
        .env("OWL_SYNC_STORE", &bench.store)
        .env("OWL_SYNC_PROXY", bench.proxy.addr().to_string())
        .env("OWL_SYNC_CLOCK", &bench.clock)
        .env("OWL_SYNC_BUDGET", BUDGET.to_string())
        .stdout(Stdio::piped())
        // Kept in the sandbox, each child's over the last: a child that
        // fails says why (#125: the last copy once exited 101, its panic
        // lost with its stderr).
        .stderr(std::fs::File::create(stderr_of(bench)).unwrap());
    Helper::spawn("copy", command)
}

fn stderr_of(bench: &Bench<'_>) -> std::path::PathBuf {
    bench.clock.with_extension("stderr")
}

/// A seeded xorshift: the seed is printed, and `OWL_TEST_SEED` replays it.
struct Random(u64);

impl Random {
    fn new() -> Random {
        let seed = std::env::var("OWL_TEST_SEED")
            .ok()
            .and_then(|s| s.parse().ok())
            .unwrap_or_else(|| {
                std::time::SystemTime::now()
                    .duration_since(std::time::UNIX_EPOCH)
                    .unwrap()
                    .as_nanos() as u64
                    | 1
            });
        println!("OWL_TEST_SEED={seed}");
        Random(seed)
    }

    fn below(&mut self, n: u64) -> u64 {
        self.0 ^= self.0 << 13;
        self.0 ^= self.0 >> 7;
        self.0 ^= self.0 << 17;
        self.0 % n
    }
}

/// 2,000 messages over 400 days, a tenth in the last 30, from 2 to 48 KB;
/// Junk's 100 copied by their headers only. The others, as seeded.
fn seed_two_thousand(bench: &Bench<'_>) -> Vec<(Vec<u8>, i64)> {
    let mut n = 0;
    let mut whole: Vec<(Vec<u8>, i64)> = Vec::new();
    for (mailbox, count) in [
        ("INBOX", 1_100),
        ("Archive", 650),
        ("Trash", 150),
        ("Junk", 100),
    ] {
        let mails: Vec<(Vec<u8>, i64)> = (0..count)
            .map(|_| {
                n += 1;
                let date = T0 - (i64::from(n) * 400 * DAY) / 2_000 - 60;
                (mail(9, n, size_of(n), None), date)
            })
            .collect();
        bench.seed(mailbox, &mails);
        if mailbox != "Junk" {
            whole.extend(mails);
        }
    }
    whole
}

/// Invented mail `n` of the speed's corpus (smoothness.md, section 1.1):
/// 2 to 42 KB, in conversations of four, one in ten with a text
/// attachment.
fn corpus_mail(n: u32) -> Vec<u8> {
    let first = n - n % 4;
    let refs = if n == first {
        String::new()
    } else {
        format!("In-Reply-To: <c{first}@example.com>\r\nReferences: <c{first}@example.com>\r\n")
    };
    let size = 2_000 + (n as usize * 7_919) % 40_000;
    let mut body = String::new();
    let mut line = 0;
    while body.len() < size {
        line += 1;
        body.push_str(&format!(
            "Line {line} of mail {n}: the shop's quarterly figures.\r\n"
        ));
    }
    let head = format!(
        "From: Person {p} <person{p}@example.com>\r\nTo: Ada <ada@example.com>\r\n\
         Subject: {re}Conversation {first}\r\nMessage-ID: <c{n}@example.com>\r\n{refs}\
         MIME-Version: 1.0\r\n",
        p = n % 37,
        re = if n == first { "" } else { "Re: " },
    );
    let raw = if n.is_multiple_of(10) {
        format!(
            "{head}Content-Type: multipart/mixed; boundary=\"b\"\r\n\r\n--b\r\n\
             Content-Type: text/plain; charset=utf-8\r\n\r\n{body}--b\r\n\
             Content-Type: text/plain; name=\"notes.txt\"\r\n\
             Content-Disposition: attachment; filename=\"notes.txt\"\r\n\r\n\
             Notes for mail {n}.\r\n--b--\r\n"
        )
    } else {
        format!("{head}Content-Type: text/plain; charset=utf-8\r\n\r\n{body}")
    };
    raw.into_bytes()
}

/// How fast a whole copy goes on the bench, without kills nor a budget's
/// waits (smoothness.md, section 2.5): `OWL_COPY_MESSAGES` (8,000) of the
/// corpus in the inbox, an hour apart. Run on purpose, release built, it
/// prints each phase's time and the rate:
///
///   cargo nextest run --release -p owl-sync copy_kills::copy_speed \
///       --run-ignored only --no-capture
#[tokio::test]
#[ignore = "a measure, run on purpose"]
async fn copy_speed() {
    use owl_store::CopyPhase;
    let n: u32 = std::env::var("OWL_COPY_MESSAGES")
        .ok()
        .and_then(|n| n.parse().ok())
        .unwrap_or(8_000);
    for gmail in [false, true] {
        let sandbox = Sandbox::new();
        let bench = Bench::new(&sandbox, gmail);
        let whole: Vec<(Vec<u8>, i64)> = (1..=n)
            .map(|i| (corpus_mail(i), T0 - i64::from(i) * 3_600))
            .collect();
        bench.seed("INBOX", &whole);
        let bytes: u64 = whole.iter().map(|(m, _)| m.len() as u64).sum();
        bench.start();
        let storage = StoreThread::spawn(bench.open());
        let started = Instant::now();
        let clock = bench.clock();
        let copy = copy_until_done(&storage, &clock, bench.proxy.addr(), 2_000_000_000);
        tokio::pin!(copy);
        // Each phase's seconds, as the store tells them every 50 ms.
        let mut phases: Vec<(CopyPhase, Duration)> = Vec::new();
        let mut since = Instant::now();
        let mut ticks = tokio::time::interval(Duration::from_millis(50));
        let outcome = loop {
            tokio::select! {
                outcome = &mut copy => break outcome,
                _ = ticks.tick() => {
                    let phase = storage.run(|s| s.sync_state().map(|s| s.phase)).await;
                    let Ok(Ok(phase)) = phase else { continue };
                    let now = Instant::now();
                    match phases.last_mut() {
                        Some((last, took)) if *last == phase => *took += now - since,
                        _ => phases.push((phase, now - since)),
                    }
                    since = now;
                }
            }
        };
        assert_eq!(outcome, Outcome::Done);
        let took = started.elapsed();
        for (phase, spent) in &phases {
            println!("gmail {gmail}: {phase:?} {:.1} s", spent.as_secs_f64());
        }
        println!(
            "gmail {gmail}: {} messages, {bytes} bytes in {took:?}: {:.1} MB/s, {:.0} messages/s",
            whole.len(),
            bytes as f64 / took.as_secs_f64() / 1e6,
            whole.len() as f64 / took.as_secs_f64()
        );
    }
}

fn killed_twenty_times(gmail: bool) {
    let sandbox = Sandbox::new();
    let bench = Bench::new(&sandbox, gmail);
    let whole = seed_two_thousand(&bench);
    let mailbox_bytes: u64 = whole.iter().map(|(m, _)| m.len() as u64).sum();
    let mut expected = BTreeMap::new();
    for (raw, _) in &whole {
        *expected.entry(sha(raw)).or_insert(0u64) += 1;
    }
    let before = bench.snapshot();
    bench.start();

    let mut random = Random::new();
    // At each kill: where the proxy's commands were, and what was durable.
    let mut kills = Vec::new();
    for _ in 0..KILLS {
        let mut child = spawn(&bench);
        std::thread::sleep(Duration::from_millis(50 + random.below(400)));
        if child.ended().is_some() {
            break;
        }
        child.child().kill().unwrap();
        child.child().wait().unwrap();
        kills.push((bench.proxy.commands().len(), durable(&bench.store)));
    }
    let last_started = Instant::now();
    let mut last = spawn(&bench);
    let deadline = Instant::now() + Duration::from_secs(240);
    let status = loop {
        if let Some(status) = last.ended() {
            break status;
        }
        assert!(Instant::now() < deadline, "the copy did not end");
        std::thread::sleep(Duration::from_millis(50));
    };
    assert!(
        status.success(),
        "the last copy failed: {status}\n{}",
        std::fs::read_to_string(stderr_of(&bench)).unwrap_or_default()
    );
    println!("the last run took {:?}", last_started.elapsed());
    assert_eq!(kills.len(), KILLS, "the copy ended before its kills");

    // Every message whole, byte-identical; Junk's headers only.
    assert_eq!(full_blobs(&bench.store), expected);
    assert_eq!(
        count(
            &bench.store,
            "SELECT count(*) FROM messages WHERE content = 'headers'"
        ),
        100
    );
    let checked = bench.open().check().unwrap();
    assert_eq!(checked.altered_blobs, 0);
    assert!(checked.damaged.is_empty());

    // No durable message fetched after the kill it was durable at.
    let commands = bench.proxy.commands();
    let fetches = body_fetches(&commands);
    for (k, (at, durable)) in kills.iter().enumerate() {
        for f in fetches.iter().filter(|f| f.index >= *at) {
            for uid in &f.uids {
                assert!(
                    !durable.contains(&(f.mailbox.clone(), *uid)),
                    "{}:{uid} durable at kill {k}, fetched again",
                    f.mailbox
                );
            }
        }
    }
    let body_bytes: u64 = fetches.iter().map(|f| f.bytes).sum();
    println!(
        "kills {}, bodies {body_bytes} bytes for {mailbox_bytes} ({:.4}), clock {} days on",
        kills.len(),
        body_bytes as f64 / mailbox_bytes as f64,
        (bench.clock().now() - T0) / DAY
    );
    assert!(
        body_bytes * 100 <= mailbox_bytes * 105,
        "{body_bytes} bytes of bodies for a mailbox of {mailbox_bytes}"
    );
    assert_windows_under(&bench.store, BUDGET);
    assert!(
        (bench.clock().now() - T0) / DAY >= (mailbox_bytes / BUDGET) as i64,
        "the copy took fewer days than its budget allows"
    );
    assert_eq!(bench.snapshot(), before);
}

#[test]
fn killed_twenty_times_plain() {
    killed_twenty_times(false);
}

#[test]
fn killed_twenty_times_gmail() {
    killed_twenty_times(true);
}

/// The budget alone, in this process: the copy waits for the window, and
/// a restart reads the ledger, not a counter.
#[tokio::test]
async fn the_budget_holds_across_a_restart() {
    let sandbox = Sandbox::new();
    let bench = Bench::new(&sandbox, false);
    let mails: Vec<(Vec<u8>, i64)> = (1..=100)
        .map(|i| (mail(4, i, 20_000, None), T0 - i64::from(i) * DAY / 10))
        .collect();
    bench.seed("INBOX", &mails);
    bench.start();
    // 2 MB under 0.5 MB a window: four windows, as 6 MB under 1.5 MB.
    let budget = 500_000;
    let clock = bench.clock();
    {
        let storage = StoreThread::spawn(bench.open());
        let copy = owl_sync::Copy::new(&storage, &clock, crate::bench::settings(budget));
        let mut session = crate::bench::connect(bench.proxy.addr()).await;
        let outcome = copy.run(&mut session).await.unwrap();
        assert!(matches!(outcome, Outcome::Limited { .. }), "{outcome:?}");
    }
    // Restarted at the same instant: still limited, nothing fetched.
    let fetched = body_fetches(&bench.proxy.commands()).len();
    {
        let storage = StoreThread::spawn(bench.open());
        let copy = owl_sync::Copy::new(&storage, &clock, crate::bench::settings(budget));
        let mut session = crate::bench::connect(bench.proxy.addr()).await;
        let outcome = copy.run(&mut session).await.unwrap();
        assert!(matches!(outcome, Outcome::Limited { .. }), "{outcome:?}");
    }
    assert_eq!(body_fetches(&bench.proxy.commands()).len(), fetched);
    let storage = StoreThread::spawn(bench.open());
    assert_eq!(
        copy_until_done(&storage, &clock, bench.proxy.addr(), budget).await,
        Outcome::Done
    );
    drop(storage);
    assert_windows_under(&bench.store, budget);
    let mut expected = BTreeMap::new();
    for (raw, _) in &mails {
        *expected.entry(sha(raw)).or_insert(0u64) += 1;
    }
    assert_eq!(full_blobs(&bench.store), expected);
}
