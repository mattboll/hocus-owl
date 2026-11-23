//! What the copy's tests share: a Dovecot with or without the proxy's
//! Gmail layer, the fault proxy, a store and a test clock in the sandbox,
//! mail of our own, and readings of what went over the wire.

use std::collections::{BTreeMap, BTreeSet};
use std::path::{Path, PathBuf};
use std::time::{Duration, Instant};

use owl_bench::{Command, Dovecot, Gmail, Locale, PASSWORD, Proxy, Sandbox, Snapshot, USER};
use owl_imap::{Credentials, ReadSession, Server, Wire};
use owl_store::{CopyPhase, Options, Store};
use owl_sync::clock::TestClock;
use owl_sync::{Copy, Outcome, Settings, StoreThread};
use owl_types::AccountId;
use sha2::{Digest, Sha256};

/// The test clock's start: 2026-11-21, 12:00 UTC.
pub const T0: i64 = 1_795_262_400;
pub const DAY: i64 = 24 * 60 * 60;
/// Long enough under load.
pub const PATIENCE: Duration = Duration::from_secs(30);

/// The copy's settings for the tests: `budget`, and mail received by the
/// bench's user on its server.
pub fn settings(budget: u64) -> Settings {
    Settings {
        budget,
        account: facts_account(),
    }
}

/// Who the bench's mail is for, as its facts need it.
pub fn facts_account() -> owl_facts::Account {
    owl_facts::Account {
        address: "owl@owl.example".to_owned(),
        server: owl_facts::Server::Imap {
            host: "127.0.0.1".to_owned(),
        },
    }
}

pub fn account() -> AccountId {
    AccountId::try_from("travail".to_owned()).unwrap()
}

/// Mail `n` of `seed`: CRLF throughout, as IMAP gives it back, about
/// `size` bytes, its own Message-ID unless `message_id` says otherwise.
pub fn mail(seed: u32, n: u32, size: usize, message_id: Option<&str>) -> Vec<u8> {
    let id = message_id.map_or_else(|| format!("m{n}.s{seed}@example.com"), str::to_owned);
    let mut raw = format!(
        "From: Person {p} <person{p}@example.com>\r\n\
         To: Ada Lovelace <ada@example.com>\r\n\
         Subject: Message {n} of {seed}\r\n\
         Message-ID: <{id}>\r\n\
         Content-Type: text/plain; charset=utf-8\r\n\
         \r\n\
         Word{n} in the body of message {n}.\r\n",
        p = n % 37
    )
    .into_bytes();
    let mut line = 0u32;
    while raw.len() < size {
        line += 1;
        raw.extend_from_slice(
            format!("line {line} of message {n}: lorem ipsum dolor sit amet\r\n").as_bytes(),
        );
    }
    raw
}

/// A budget the tests that do not test it never reach.
pub const BUDGET: u64 = 2_000_000_000;

/// `n` invented mails of `seed`, message `i` of `size(i)` bytes, a day
/// apart going back from [`T0`].
pub fn mails(seed: u32, n: u32, size: impl Fn(u32) -> usize) -> Vec<(Vec<u8>, i64)> {
    (1..=n)
        .map(|i| (mail(seed, i, size(i), None), T0 - i64::from(i) * DAY))
        .collect()
}

/// Polls `check` every 20 ms until it holds; fails after `within`. How
/// long it took.
pub async fn eventually(within: Duration, what: &str, mut check: impl FnMut() -> bool) -> Duration {
    let start = Instant::now();
    while !check() {
        assert!(start.elapsed() < within, "not within {within:?}: {what}");
        tokio::time::sleep(Duration::from_millis(20)).await;
    }
    start.elapsed()
}

/// A size between 2 and 48 KB, the same for the same `n`.
pub fn size_of(n: u32) -> usize {
    let x = n.wrapping_mul(2_654_435_761) >> 7;
    2_000 + (x % 46_000) as usize
}

pub fn sha(raw: &[u8]) -> String {
    Sha256::digest(raw)
        .iter()
        .map(|b| format!("{b:02x}"))
        .collect()
}

/// A Dovecot, its proxy, and where the store and the clock live.
pub struct Bench<'s> {
    pub sandbox: &'s Sandbox,
    pub dovecot: Dovecot<'s>,
    pub proxy: Proxy,
    pub store: PathBuf,
    pub clock: PathBuf,
}

impl<'s> Bench<'s> {
    /// With the Gmail layer (French names) or a plain Dovecot.
    pub fn new(sandbox: &'s Sandbox, gmail: bool) -> Bench<'s> {
        let (dovecot, proxy) = if gmail {
            let dovecot = sandbox.gmail_dovecot();
            let proxy = Proxy::gmail(dovecot.addr(), Gmail::new(Locale::French));
            (dovecot, proxy)
        } else {
            let dovecot = sandbox.dovecot();
            let proxy = Proxy::start(dovecot.addr());
            (dovecot, proxy)
        };
        Bench::with(sandbox, dovecot, proxy)
    }

    /// Over a Dovecot and a proxy the test started its own way.
    pub fn with(sandbox: &'s Sandbox, dovecot: Dovecot<'s>, proxy: Proxy) -> Bench<'s> {
        let store = sandbox.root().join("store");
        let clock = sandbox.root().join("clock");
        TestClock::at(&clock, T0);
        Bench {
            sandbox,
            dovecot,
            proxy,
            store,
            clock,
        }
    }

    pub fn open(&self) -> Store {
        Store::open(&self.store, &account(), Options { reserve: 1_000_000 })
            .expect("the store opens")
    }

    /// The user's go, as `start_copy` gives it.
    pub fn start(&self) {
        let mut store = self.open();
        let mut state = store.sync_state().unwrap();
        state.phase = CopyPhase::Headers;
        store.set_sync_state(&state).unwrap();
    }

    pub fn clock(&self) -> TestClock {
        TestClock::at(&self.clock, T0)
    }

    pub fn snapshot(&self) -> Snapshot {
        self.dovecot.snapshot()
    }

    /// Appends `mails` (bytes, INTERNALDATE) to `mailbox`.
    pub fn seed(&self, mailbox: &str, mails: &[(Vec<u8>, i64)]) -> Vec<u32> {
        let refs: Vec<(&[u8], i64)> = mails.iter().map(|(m, d)| (m.as_slice(), *d)).collect();
        self.dovecot.append(mailbox, &refs)
    }

    /// The copy, run in this process until it ends with something else
    /// than the budget: the clock jumps where it waits.
    pub async fn copy(&self, budget: u64) -> Outcome {
        let storage = StoreThread::spawn(self.open());
        copy_until_done(&storage, &self.clock(), self.proxy.addr(), budget).await
    }
}

/// Runs the copy over new sessions until it ends otherwise than limited.
pub async fn copy_until_done(
    storage: &StoreThread,
    clock: &TestClock,
    addr: std::net::SocketAddr,
    budget: u64,
) -> Outcome {
    let copy = Copy::new(storage, clock, settings(budget));
    loop {
        let mut session = connect(addr).await;
        let outcome = copy.run(&mut session).await.expect("the copy runs");
        let _ = session.logout().await;
        match outcome {
            Outcome::Limited { resumes_at } => {
                use owl_sync::Clock;
                clock.sleep_until(resumes_at).await;
            }
            outcome => return outcome,
        }
    }
}

pub async fn connect(addr: std::net::SocketAddr) -> ReadSession {
    let mut server = Server::loopback(addr).expect("a loopback address");
    server.timeouts.connect = PATIENCE;
    server.timeouts.answer = PATIENCE;
    owl_imap::connect(
        &server,
        &Credentials::Password {
            user: USER,
            password: PASSWORD,
        },
        &Wire::default(),
    )
    .await
    .expect("signed in")
}

/// The store's database, read-only, past the store's code.
pub fn db(store: &Path) -> rusqlite::Connection {
    rusqlite::Connection::open_with_flags(
        store.join(owl_store::DATABASE),
        rusqlite::OpenFlags::SQLITE_OPEN_READ_ONLY,
    )
    .expect("the store's database")
}

/// Every whole message's blob hash.
pub fn full_blobs(store: &Path) -> BTreeMap<String, u64> {
    let db = db(store);
    let mut out = BTreeMap::new();
    let mut statement = db
        .prepare("SELECT blob FROM messages WHERE content = 'full'")
        .unwrap();
    for hash in statement.query_map([], |r| r.get::<_, String>(0)).unwrap() {
        *out.entry(hash.unwrap()).or_default() += 1;
    }
    out
}

pub fn count(store: &Path, sql: &str) -> u64 {
    db(store)
        .query_row(sql, [], |r| r.get::<_, i64>(0))
        .unwrap() as u64
}

/// The places whose bytes are durable here: a whole message's, or a blob
/// the fetch log names (adopted at the next start).
pub fn durable(store: &Path) -> BTreeSet<(String, u32)> {
    let db = db(store);
    let mut out = BTreeSet::new();
    for sql in [
        "SELECT b.name, l.uid FROM locations l JOIN mailboxes b ON b.id = l.mailbox
         JOIN messages m ON m.id = l.message WHERE m.content = 'full'",
        "SELECT mailbox, uid FROM fetches",
    ] {
        let mut statement = db.prepare(sql).unwrap();
        for row in statement
            .query_map([], |r| Ok((r.get::<_, String>(0)?, r.get::<_, u32>(1)?)))
            .unwrap()
        {
            out.insert(row.unwrap());
        }
    }
    out
}

/// A body fetch the client sent: the mailbox it was in, its UIDs, and what
/// came back.
#[derive(Debug, Clone)]
pub struct BodyFetch {
    /// Its index in the proxy's commands.
    pub index: usize,
    pub mailbox: String,
    pub uids: Vec<u32>,
    pub bytes: u64,
}

/// The body fetches in `commands`, each with the mailbox its connection
/// had examined.
pub fn body_fetches(commands: &[Command]) -> Vec<BodyFetch> {
    let mut examined: BTreeMap<u64, String> = BTreeMap::new();
    let mut out = Vec::new();
    for (index, c) in commands.iter().enumerate() {
        let rest = c.line.split_once(' ').map_or("", |(_, r)| r);
        if c.verb == "EXAMINE" {
            let name = rest["EXAMINE ".len()..]
                .trim_end_matches(" (CONDSTORE)")
                .trim_matches('"')
                .to_owned();
            examined.insert(c.conn, name);
        } else if c.verb == "UID FETCH" && c.line.contains("BODY.PEEK[]") {
            let set = rest.split_whitespace().nth(2).unwrap_or_default();
            out.push(BodyFetch {
                index,
                mailbox: examined.get(&c.conn).cloned().unwrap_or_default(),
                uids: uids(set),
                bytes: c.to_client,
            });
        }
    }
    out
}

fn uids(set: &str) -> Vec<u32> {
    let mut out = Vec::new();
    for part in set.split(',') {
        match part.split_once(':') {
            Some((a, b)) => {
                let (a, b): (u32, u32) = (a.parse().unwrap(), b.parse().unwrap());
                out.extend(a.min(b)..=a.max(b));
            }
            None => out.push(part.parse().unwrap()),
        }
    }
    out
}

/// No rolling 24 hours of the ledger holds more than `budget`.
pub fn assert_windows_under(store: &Path, budget: u64) {
    let db = db(store);
    let mut statement = db
        .prepare("SELECT at, coalesce(received, reserved) FROM transfers ORDER BY at")
        .unwrap();
    let rows: Vec<(i64, i64)> = statement
        .query_map([], |r| Ok((r.get(0)?, r.get(1)?)))
        .unwrap()
        .map(Result::unwrap)
        .collect();
    assert!(!rows.is_empty(), "nothing in the ledger");
    for (at, _) in &rows {
        let window: i64 = rows
            .iter()
            .filter(|(t, _)| *t > at - DAY && t <= at)
            .map(|(_, b)| *b)
            .sum();
        assert!(
            window as u64 <= budget,
            "the 24 hours to {at} hold {window} bytes, over {budget}"
        );
    }
}

/// A message's flags and labels, sorted: what keeping up must match.
pub type Marks = (Vec<String>, Vec<String>);

/// What the server shows of `mailbox` through the proxy, by UID: flags and,
/// on Gmail, labels. Read-only (EXAMINE, FETCH of flags).
pub async fn server_view(addr: std::net::SocketAddr, mailbox: &str) -> BTreeMap<u32, Marks> {
    use owl_imap::Item;
    let mut session = connect(addr).await;
    let gmail = session.is_gmail();
    session.examine(mailbox).await.expect("examined");
    let mut items = vec![Item::Flags];
    if gmail {
        items.push(Item::GmLabels);
    }
    let fetched = session.uid_fetch("1:*", &items, None).await.unwrap();
    let _ = session.logout().await;
    fetched
        .into_iter()
        .map(|f| {
            let mut flags = f.flags.unwrap_or_default();
            flags.sort();
            let mut labels = f.gm_labels.unwrap_or_default();
            labels.sort();
            (f.uid, (flags, labels))
        })
        .collect()
}

/// What the store holds at `mailbox`'s places, by UID, as
/// [`server_view`] reads the server.
pub fn store_view(store: &Path, mailbox: &str) -> BTreeMap<u32, Marks> {
    let db = db(store);
    let mut statement = db
        .prepare(
            "SELECT l.uid, m.flags,
                    coalesce((SELECT group_concat(label, char(31)) FROM
                        (SELECT label FROM labels WHERE message = m.id ORDER BY label)), '')
             FROM locations l JOIN mailboxes b ON b.id = l.mailbox
             JOIN messages m ON m.id = l.message
             WHERE b.name = ?1",
        )
        .unwrap();
    statement
        .query_map([mailbox], |r| {
            let flags: String = r.get(1)?;
            let labels: String = r.get(2)?;
            let mut flags: Vec<String> = flags.split_whitespace().map(str::to_owned).collect();
            flags.sort();
            let labels: Vec<String> = labels
                .split('\u{1f}')
                .filter(|l| !l.is_empty())
                .map(str::to_owned)
                .collect();
            Ok((r.get::<_, u32>(0)?, (flags, labels)))
        })
        .unwrap()
        .map(Result::unwrap)
        .collect()
}

/// The store's view of `mailbox` matches the server's, or the test fails
/// saying how.
pub async fn assert_matches(bench: &Bench<'_>, mailbox: &str) {
    let server = server_view(bench.proxy.addr(), mailbox).await;
    let store = store_view(&bench.store, mailbox);
    assert_eq!(store, server, "{mailbox}: the store, then the server");
}

/// Messages whose Subject has `words`, as a reader of the store finds
/// them.
pub fn found(store: &Path, words: &str) -> u64 {
    let reader = owl_store::Reader::open(store, &account()).expect("a reader");
    search(&reader, words, 100).messages
}

/// `input` searched as the user, a page of at most `limit`.
pub fn search(reader: &owl_store::Reader, input: &str, limit: u32) -> owl_store::Results {
    let clock = owl_query::Clock::new(owl_query::Day::new(2026, 11, 21).unwrap());
    let query = owl_query::parse(input, clock).unwrap_or_else(|e| panic!("{input:?}: {e}"));
    reader
        .query(&query, &owl_store::Audience::User, limit, None)
        .expect("a search")
}

/// The store has a message at exactly the server's UIDs of `mailbox`.
pub async fn assert_places(bench: &Bench<'_>, mailbox: &str) {
    let server: Vec<u32> = server_view(bench.proxy.addr(), mailbox)
        .await
        .into_keys()
        .collect();
    let store: Vec<u32> = store_view(&bench.store, mailbox).into_keys().collect();
    assert_eq!(
        store, server,
        "{mailbox}'s places: the store, then the server"
    );
}
