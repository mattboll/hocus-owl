//! On the Gmail test account (copy.md section 13, ticket 3.12):
//! `#[ignore]`d, left out of CI's profile, run on purpose only:
//!
//! ```sh
//! OWL_TEST_GMAIL=<the test account's address> cargo nextest run --run-ignored only gmail::
//! ```
//!
//! Each test signs in with the token GNOME's accounts give for that address
//! alone, on the developer's session bus (the bench's one exception to its
//! private buses), and refuses an account without the label
//! `hocus-owl-test-account`. The copy goes into the test's sandbox, never a
//! real store. The product only reads; "the phone", a raw IMAP client of
//! this file, writes what the spec lets it: a small mail appended to INBOX,
//! the test label set on it. Nothing here prints the address or a token.

use std::collections::{BTreeMap, BTreeSet};
use std::path::Path;
use std::process::{Command, Stdio};
use std::sync::{Arc, Mutex};
use std::time::{Duration, Instant, SystemTime, UNIX_EPOCH};

use owl_bench::{
    Helper, Locale, Sandbox, TEST_LABEL, XOAUTH2_CHALLENGE, XOAUTH2_REFUSED, base64_decode,
    base64_encode,
};
use owl_config::Account;
use owl_imap::{Item, MailboxStatus, ReadSession, Role, Server, Wire};
use owl_secrets::{Credentials, GoaLookup, GoaSignIn, Secret, SignIn, SignInOutcome, Who};
use owl_store::{CopyPhase, Options, Store};
use owl_sync::clock::TestClock;
use owl_sync::{
    Clock, Control, Copy, Opener, Outcome, RunSettings, Runner, Schedule, Settings, State,
    StoreThread,
};
use tokio::io::{AsyncBufReadExt, AsyncReadExt, AsyncWriteExt, BufReader};
use tokio::sync::{mpsc, watch};

use crate::bench::{DAY, T0, account, assert_windows_under, count, db};

const HOST: &str = "imap.gmail.com";
const PORT: u16 = 993;
/// The copy's budget here (copy.md section 13): 20 MB a day of the test
/// clock, which jumps where the copy waits for it.
const BUDGET: u64 = 20_000_000;
/// Gmail over the network, under load.
const PATIENCE: Duration = Duration::from_secs(60);
/// A mail the phone appends is stored within this (copy.md section 13).
const NEW_MAIL_WITHIN: Duration = Duration::from_secs(10);

fn address() -> String {
    owl_bench::gmail_test_account()
}

fn the_account(address: &str) -> Account {
    Account::new(account(), "Test", address)
}

/// GNOME's accounts on the developer's session bus.
fn goa() -> GoaSignIn {
    GoaSignIn::session(Some(owl_bench::developer_session_bus()))
}

fn opener(address: &str, wire: &Wire) -> Opener<GoaSignIn> {
    Opener::new(
        the_account(address),
        Server::tls(HOST, PORT),
        goa(),
        wire.clone(),
    )
}

/// A read-only session on the test account, once its label says it is the
/// test account.
async fn open(opener: &mut Opener<GoaSignIn>) -> ReadSession {
    let opened = opener
        .open()
        .await
        .unwrap_or_else(|stopped| panic!("not signed in: {stopped:?}"));
    let mut session = opened.session;
    gate(&mut session).await;
    session
}

/// The test account's label, or the test stops before anything else.
async fn gate(session: &mut ReadSession) {
    let mailboxes = session.list().await.expect("LIST");
    if let Err(refused) =
        owl_bench::labelled_test_account(mailboxes.iter().map(|m| m.name.as_str()))
    {
        panic!("{refused}");
    }
}

/// A token for the phone, from GNOME's accounts, for the test account only.
async fn token(address: &str) -> (Secret, Instant) {
    let id = account();
    let who = Who {
        account: &id,
        name: "Test",
        address,
        goa_account: None,
    };
    match goa().credentials(&who).await {
        SignInOutcome::Credentials(Credentials::OAuth2 { token, expires, .. }) => (token, expires),
        other => panic!("no token from GNOME's accounts: {:?}", other.words()),
    }
}

// --- What the server shows ---

type Marks = (Vec<String>, Vec<String>);

/// What the server shows, read-only: each mailbox's counters, and every
/// message's flags and labels by its Gmail id (All Mail, Trash, Junk).
#[derive(Debug, Clone, PartialEq, Eq)]
struct View {
    status: BTreeMap<String, MailboxStatus>,
    marks: BTreeMap<u64, Marks>,
    /// All Mail's own, Junk's.
    all: BTreeSet<u64>,
    junk: BTreeSet<u64>,
}

async fn view(session: &mut ReadSession) -> View {
    let mailboxes = session.list().await.expect("LIST");
    let mut out = View {
        status: BTreeMap::new(),
        marks: BTreeMap::new(),
        all: BTreeSet::new(),
        junk: BTreeSet::new(),
    };
    for m in mailboxes.iter().filter(|m| m.selectable) {
        let status = session.status(&m.wire).await.expect("STATUS");
        out.status.insert(m.wire.clone(), status);
    }
    for m in &mailboxes {
        if !m.selectable || !matches!(m.role, Some(Role::All | Role::Trash | Role::Junk)) {
            continue;
        }
        if session.examine(&m.wire).await.expect("EXAMINE").exists == 0 {
            continue;
        }
        let items = [Item::GmMsgId, Item::Flags, Item::GmLabels];
        for f in session.uid_fetch("1:*", &items, None).await.expect("FETCH") {
            let id = f.gm_msgid.expect("X-GM-MSGID");
            let mut flags = f.flags.unwrap_or_default();
            flags.sort();
            let mut labels = f.gm_labels.unwrap_or_default();
            labels.sort();
            out.marks.insert(id, (flags, labels));
            match m.role {
                Some(Role::All) => out.all.insert(id),
                Some(Role::Junk) => out.junk.insert(id),
                _ => false,
            };
        }
    }
    session.unselect().await.expect("UNSELECT");
    out
}

/// Every flag and label of what `before` showed is unchanged; a mailbox
/// whose mail did not move kept its counters. The mailboxes that moved.
///
/// HIGHESTMODSEQ is compared only when no mail moved anywhere: Gmail's is
/// the account's, one number every mailbox shows, so a mail arriving in
/// INBOX, or a label set, moves Drafts' too (seen on the test account).
fn assert_unchanged(before: &View, after: &View) -> Vec<String> {
    for (id, marks) in &before.marks {
        let now = after
            .marks
            .get(id)
            .unwrap_or_else(|| panic!("message {id} left the server"));
        assert_eq!(now, marks, "message {id}'s flags and labels changed");
    }
    let moved: Vec<String> = before
        .status
        .iter()
        .filter(|(wire, status)| {
            let now = after.status.get(*wire).expect("a mailbox left");
            (now.messages, now.uid_next) != (status.messages, status.uid_next)
        })
        .map(|(wire, _)| wire.clone())
        .collect();
    for (wire, status) in &before.status {
        let now = &after.status[wire];
        if moved.is_empty() {
            assert_eq!(now, status, "{wire}'s counters moved, no mail did");
        } else {
            assert_eq!(
                now.uid_validity, status.uid_validity,
                "{wire}'s UIDVALIDITY moved"
            );
        }
    }
    moved
}

/// The store's flags and labels of All Mail's messages, by Gmail id, as
/// [`view`] reads the server's.
fn stored_marks(store: &Path, ids: &BTreeSet<u64>) -> BTreeMap<u64, Marks> {
    let db = db(store);
    let mut statement = db
        .prepare(
            "SELECT m.gm_msgid, m.flags,
                    coalesce((SELECT group_concat(label, char(31)) FROM
                        (SELECT label FROM labels WHERE message = m.id ORDER BY label)), '')
             FROM messages m WHERE m.gm_msgid IS NOT NULL",
        )
        .unwrap();
    statement
        .query_map([], |r| {
            let id = r.get::<_, i64>(0)? as u64;
            let flags: String = r.get(1)?;
            let labels: String = r.get(2)?;
            let mut flags: Vec<String> = flags.split_whitespace().map(str::to_owned).collect();
            flags.sort();
            let mut labels: Vec<String> = labels
                .split('\u{1f}')
                .filter(|l| !l.is_empty())
                .map(str::to_owned)
                .collect();
            labels.sort();
            Ok((id, (flags, labels)))
        })
        .unwrap()
        .map(Result::unwrap)
        .filter(|(id, _)| ids.contains(id))
        .collect()
}

// --- A raw connection, and the phone ---

/// A raw IMAP connection to Gmail, for what the product's client cannot
/// send: the probes of Gmail's own answers, and the phone's writes.
struct Raw {
    io: BufReader<tokio_rustls::client::TlsStream<tokio::net::TcpStream>>,
    tags: u32,
}

impl Raw {
    async fn connect() -> Raw {
        let mut roots = rustls::RootCertStore::empty();
        roots.add_parsable_certificates(rustls_native_certs::load_native_certs().certs);
        let provider = Arc::new(rustls::crypto::ring::default_provider());
        let config = rustls::ClientConfig::builder_with_provider(provider)
            .with_safe_default_protocol_versions()
            .unwrap()
            .with_root_certificates(roots)
            .with_no_client_auth();
        let tcp = tokio::time::timeout(PATIENCE, tokio::net::TcpStream::connect((HOST, PORT)))
            .await
            .expect("Gmail answers in time")
            .expect("Gmail reached");
        let name = rustls::pki_types::ServerName::try_from(HOST).unwrap();
        let tls = tokio_rustls::TlsConnector::from(Arc::new(config))
            .connect(name, tcp)
            .await
            .expect("TLS with Gmail");
        let mut raw = Raw {
            io: BufReader::new(tls),
            tags: 0,
        };
        // Its words name our address on the network: not printed.
        let greeting = raw.line().await;
        assert!(greeting.starts_with("* OK"), "Gmail did not greet");
        raw
    }

    /// The next line, without its line end; a literal it announces is read
    /// into it.
    async fn line(&mut self) -> String {
        let mut out = Vec::new();
        loop {
            let mut line = Vec::new();
            let read = tokio::time::timeout(PATIENCE, self.io.read_until(b'\n', &mut line))
                .await
                .expect("an answer in time")
                .expect("reading Gmail");
            assert!(read > 0, "Gmail closed the connection");
            while line.last().is_some_and(|b| matches!(b, b'\r' | b'\n')) {
                line.pop();
            }
            let literal = std::str::from_utf8(&line)
                .ok()
                .and_then(|l| l.strip_suffix('}'))
                .and_then(|l| l.rsplit_once('{'))
                .and_then(|(_, n)| n.parse::<usize>().ok());
            out.extend_from_slice(&line);
            let Some(n) = literal else { break };
            let mut bytes = vec![0; n];
            self.io.read_exact(&mut bytes).await.expect("a literal");
            out.extend_from_slice(&bytes);
        }
        String::from_utf8_lossy(&out).into_owned()
    }

    async fn write(&mut self, bytes: &[u8]) {
        let io = self.io.get_mut();
        io.write_all(bytes).await.expect("writing to Gmail");
        io.flush().await.expect("writing to Gmail");
    }

    fn tag(&mut self) -> String {
        self.tags += 1;
        format!("p{}", self.tags)
    }

    /// `text` under a new tag: the untagged lines, then the tagged line's
    /// status and words.
    async fn command(&mut self, text: &str) -> (Vec<String>, String) {
        let tag = self.tag();
        self.write(format!("{tag} {text}\r\n").as_bytes()).await;
        self.tagged(&tag).await
    }

    async fn tagged(&mut self, tag: &str) -> (Vec<String>, String) {
        let mut untagged = Vec::new();
        loop {
            let line = self.line().await;
            match line.strip_prefix(tag).and_then(|r| r.strip_prefix(' ')) {
                Some(done) => return (untagged, done.to_owned()),
                None => untagged.push(line),
            }
        }
    }

    /// XOAUTH2's initial response for `user` and `token`.
    fn xoauth2(user: &str, token: &str) -> String {
        base64_encode(format!("user={user}\x01auth=Bearer {token}\x01\x01").as_bytes())
    }
}

/// "The phone" (copy.md section 13): the one writer to the test account,
/// as the spec lets it.
struct Phone {
    raw: Raw,
    all_mail: String,
}

impl Phone {
    async fn new(address: &str, all_mail: &str) -> Phone {
        let (token, _) = token(address).await;
        let mut raw = Raw::connect().await;
        let (_, done) = raw
            .command(&format!(
                "AUTHENTICATE XOAUTH2 {}",
                Raw::xoauth2(address, token.expose())
            ))
            .await;
        // Its words on success name the address: not printed.
        assert!(done.starts_with("OK"), "the phone was refused");
        Phone {
            raw,
            all_mail: all_mail.to_owned(),
        }
    }

    /// Appends `mail` to INBOX.
    async fn append(&mut self, mail: &[u8]) {
        let tag = self.raw.tag();
        self.raw
            .write(format!("{tag} APPEND INBOX {{{}}}\r\n", mail.len()).as_bytes())
            .await;
        let go = self.raw.line().await;
        assert!(go.starts_with('+'), "APPEND: {go}");
        let mut bytes = mail.to_vec();
        bytes.extend_from_slice(b"\r\n");
        self.raw.write(&bytes).await;
        let (_, done) = self.raw.tagged(&tag).await;
        assert!(done.starts_with("OK"), "APPEND: {done}");
    }

    /// The test label set on the message `message_id`, in All Mail.
    async fn label(&mut self, message_id: &str) {
        let (_, done) = self
            .raw
            .command(&format!("SELECT \"{}\"", self.all_mail))
            .await;
        assert!(done.starts_with("OK"), "SELECT: {done}");
        let (found, done) = self
            .raw
            .command(&format!("UID SEARCH HEADER Message-ID \"{message_id}\""))
            .await;
        assert!(done.starts_with("OK"), "SEARCH: {done}");
        let uid = found
            .iter()
            .find_map(|l| l.strip_prefix("* SEARCH "))
            .and_then(|uids| uids.split_whitespace().next())
            .unwrap_or_else(|| panic!("the appended mail is not in All Mail: {found:?}"))
            .to_owned();
        let (_, done) = self
            .raw
            .command(&format!("UID STORE {uid} +X-GM-LABELS ({TEST_LABEL})"))
            .await;
        assert!(done.starts_with("OK"), "STORE: {done}");
        let _ = self.raw.command("CLOSE").await;
    }

    async fn logout(mut self) {
        let _ = self.raw.command("LOGOUT").await;
    }
}

/// A small mail of our own, with its Message-ID and Subject.
fn small_mail(what: &str) -> (Vec<u8>, String, String) {
    let nanos = SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .unwrap()
        .as_nanos();
    let id = format!("hocus-owl-{nanos}@example.com");
    let subject = format!("hocus-owl test {what} {nanos}");
    let date = chrono::Utc::now().to_rfc2822();
    let mail = format!(
        "From: Hocus Owl test <test@example.com>\r\nTo: Hocus Owl test <test@example.com>\r\n\
         Subject: {subject}\r\nDate: {date}\r\nMessage-ID: <{id}>\r\n\
         Content-Type: text/plain; charset=utf-8\r\n\r\n\
         A mail of hocus-owl's Gmail tests (copy.md section 13).\r\n"
    );
    (mail.into_bytes(), format!("<{id}>"), subject)
}

/// Messages stored with `subject`, whole or by their headers.
fn stored(store: &Path, subject: &str) -> u64 {
    count(
        store,
        &format!(
            "SELECT count(*) FROM messages WHERE subject = '{}'",
            subject.replace('\'', "''")
        ),
    )
}

fn labelled(store: &Path, subject: &str) -> u64 {
    count(
        store,
        &format!(
            "SELECT count(*) FROM labels l JOIN messages m ON m.id = l.message
             WHERE m.subject = '{}' AND l.label = '{TEST_LABEL}'",
            subject.replace('\'', "''")
        ),
    )
}

async fn eventually(within: Duration, what: &str, mut done: impl FnMut() -> bool) -> Duration {
    let start = Instant::now();
    while !done() {
        assert!(start.elapsed() < within, "not within {within:?}: {what}");
        tokio::time::sleep(Duration::from_millis(100)).await;
    }
    start.elapsed()
}

fn open_store(store: &Path) -> Store {
    Store::open(store, &account(), Options { reserve: 1_000_000 }).expect("the store opens")
}

/// The user's go, as `start_copy` gives it.
fn start(store: &Path) {
    let mut store = open_store(store);
    let mut state = store.sync_state().unwrap();
    state.phase = CopyPhase::Headers;
    store.set_sync_state(&state).unwrap();
}

/// The wire name of the mailbox of `role`.
async fn wire_of(session: &mut ReadSession, role: Role) -> String {
    session
        .list()
        .await
        .expect("LIST")
        .into_iter()
        .find(|m| m.role == Some(role))
        .unwrap_or_else(|| panic!("no {role:?} mailbox"))
        .wire
}

// --- The tests ---

/// GNOME's accounts find the test account by the dots rule (spike 12), and
/// a session signs in with its token, whichever way the address is written.
#[tokio::test]
#[ignore = "on the Gmail test account: OWL_TEST_GMAIL=<its address>, on purpose only"]
async fn signs_in_by_the_dots_rule() {
    let address = address();
    let (local, domain) = address.split_once('@').unwrap();
    let bare = local.replace('.', "");
    let dotted: String = bare
        .chars()
        .enumerate()
        .flat_map(|(i, c)| (i > 0 && i % 3 == 0).then_some('.').into_iter().chain([c]))
        .collect();
    let goa = goa();
    let id = account();
    let mut found = BTreeSet::new();
    for written in [
        address.clone(),
        format!("{bare}@{domain}"),
        format!("{}@{}", dotted.to_uppercase(), domain.to_uppercase()),
    ] {
        let who = Who {
            account: &id,
            name: "Test",
            address: &written,
            goa_account: None,
        };
        match goa.find(&who).await {
            GoaLookup::Found(goa_id) => found.insert(goa_id),
            other => panic!("GNOME's accounts did not find a way of writing it: {other:?}"),
        };
        let wire = Wire::default();
        let session = open(&mut opener(&written, &wire)).await;
        assert!(session.is_gmail());
        session.logout().await.expect("LOGOUT");
        assert!(wire.counts().refused.is_empty());
    }
    assert_eq!(found.len(), 1, "one account of GNOME's: {found:?}");
    let who = Who {
        account: &id,
        name: "Test",
        address: &format!("{bare}x@{domain}"),
        goa_account: None,
    };
    assert_eq!(goa.find(&who).await, GoaLookup::Missing);
}

/// What the bench's Gmail layer imitates, against Gmail itself: the
/// capabilities, the special mailboxes' French names, the labels seen from
/// INBOX, a refused token's challenge and words.
#[tokio::test]
#[ignore = "on the Gmail test account: OWL_TEST_GMAIL=<its address>, on purpose only"]
async fn gmail_answers_as_the_layer_imitates() {
    let address = address();
    let wire = Wire::default();
    let mut session = open(&mut opener(&address, &wire)).await;

    // After login: X-GM-EXT-1, no QRESYNC (spike 6).
    let caps = session.capability().await.expect("CAPABILITY").clone();
    assert!(caps.contains("X-GM-EXT-1"), "{caps:?}");
    assert!(!caps.contains("QRESYNC"), "{caps:?}");
    assert!(session.condstore());

    // The special mailboxes by their flags, under the layer's French names.
    let mailboxes = session.list().await.expect("LIST");
    for (role, dovecot) in [
        (Role::All, owl_bench::ALL_MAIL),
        (Role::Drafts, "Drafts"),
        (Role::Sent, "Sent"),
        (Role::Junk, "Junk"),
        (Role::Trash, "Trash"),
    ] {
        let gmail = mailboxes
            .iter()
            .find(|m| m.role == Some(role))
            .unwrap_or_else(|| panic!("no {role:?}"));
        assert_eq!(
            Some(gmail.wire.as_str()),
            Locale::French.name(dovecot),
            "{role:?}"
        );
    }
    let parent = mailboxes
        .iter()
        .find(|m| m.wire == "[Gmail]")
        .expect("[Gmail]");
    assert!(!parent.selectable);

    // A message of INBOX: `\Inbox` among its labels in All Mail, left out
    // in INBOX (the layer does the same).
    let all_mail = wire_of(&mut session, Role::All).await;
    let inbox = session.examine("INBOX").await.expect("EXAMINE");
    if inbox.exists > 0 {
        let items = [Item::GmMsgId, Item::GmLabels, Item::Flags];
        let seen = session
            .uid_fetch(
                &format!("{}:*", inbox.uid_next.unwrap_or(2) - 1),
                &items,
                None,
            )
            .await
            .expect("FETCH");
        let from_inbox = seen.last().expect("a message").clone();
        let labels = from_inbox.gm_labels.clone().unwrap_or_default();
        assert!(!labels.iter().any(|l| l == "\\Inbox"), "{labels:?}");
        session.examine(&all_mail).await.expect("EXAMINE");
        let search = format!("X-GM-MSGID {}", from_inbox.gm_msgid.unwrap());
        let uids = session.uid_search(&search).await.expect("SEARCH");
        let there = session
            .uid_fetch(&uids[0].to_string(), &items, None)
            .await
            .expect("FETCH");
        let labels = there[0].gm_labels.clone().unwrap_or_default();
        assert!(labels.iter().any(|l| l == "\\Inbox"), "{labels:?}");
        // Labels are never keywords among the flags.
        assert_eq!(there[0].flags, from_inbox.flags);
    }
    session.logout().await.expect("LOGOUT");
    assert!(wire.counts().refused.is_empty());

    // A refused token: before login the capabilities offer XOAUTH2; then
    // Gmail's challenge, answered with an empty line, then its words.
    let mut raw = Raw::connect().await;
    let (caps, done) = raw.command("CAPABILITY").await;
    assert!(done.starts_with("OK"), "{done}");
    let caps = caps.join(" ");
    for wanted in ["X-GM-EXT-1", "AUTH=XOAUTH2", "IDLE", "UNSELECT"] {
        assert!(caps.split_whitespace().any(|c| c == wanted), "{caps}");
    }
    let tag = raw.tag();
    raw.write(format!("{tag} AUTHENTICATE XOAUTH2\r\n").as_bytes())
        .await;
    let go = raw.line().await;
    assert_eq!(go.trim_end(), "+", "the empty challenge");
    raw.write(format!("{}\r\n", Raw::xoauth2(&address, "not-a-token")).as_bytes())
        .await;
    let challenge = raw.line().await;
    let json = challenge
        .strip_prefix("+ ")
        .and_then(base64_decode)
        .map(|b| String::from_utf8_lossy(&b).into_owned())
        .unwrap_or_else(|| panic!("not a challenge: {challenge}"));
    let fields = |text: &str| -> BTreeSet<String> {
        text.trim_matches(['{', '}'])
            .split(',')
            .map(|f| f.trim().to_owned())
            .collect()
    };
    assert_eq!(
        fields(&json),
        fields(XOAUTH2_CHALLENGE),
        "Gmail's challenge"
    );
    raw.write(b"\r\n").await;
    let (_, refused) = raw.tagged(&tag).await;
    assert_eq!(refused, format!("NO {XOAUTH2_REFUSED}"));
    let _ = raw.command("LOGOUT").await;
}

/// The child the copy test starts and kills: the copy on the test clock,
/// until done.
#[tokio::test]
#[ignore = "started by gmail::the_copy_killed_twice_resumes_then_keeps_up"]
async fn copy_child() {
    let Some(store) = std::env::var_os("OWL_SYNC_STORE") else {
        return;
    };
    let clock = TestClock::at(Path::new(&std::env::var("OWL_SYNC_CLOCK").unwrap()), T0);
    let storage = StoreThread::spawn(open_store(Path::new(&store)));
    assert_eq!(copy_until_done(&storage, &clock).await, Outcome::Done);
    println!("done");
}

async fn copy_until_done(storage: &StoreThread, clock: &TestClock) -> Outcome {
    let mut opener = opener(&address(), &Wire::default());
    let copy = Copy::new(storage, clock, Settings { budget: BUDGET });
    loop {
        let mut session = open(&mut opener).await;
        let outcome = copy.run(&mut session).await.expect("the copy runs");
        let _ = session.logout().await;
        match outcome {
            Outcome::Limited { resumes_at } => clock.sleep_until(resumes_at).await,
            outcome => return outcome,
        }
    }
}

fn spawn_copy(sandbox: &Sandbox, store: &Path, clock: &Path) -> Helper {
    let mut command = Command::new(std::env::current_exe().unwrap());
    command
        .args(["gmail::copy_child", "--exact", "--ignored", "--nocapture"])
        .env_clear()
        .envs(sandbox.vars())
        .env("OWL_TEST_GMAIL", address())
        .env(
            "DBUS_SESSION_BUS_ADDRESS",
            owl_bench::developer_session_bus(),
        )
        .env("OWL_SYNC_STORE", store)
        .env("OWL_SYNC_CLOCK", clock)
        .stdout(Stdio::piped())
        .stderr(Stdio::null());
    Helper::spawn("gmail copy", command)
}

/// Waits until `done` holds of the store, or the child ends first.
fn kill_when(child: &mut Helper, what: &str, done: impl Fn() -> bool) {
    let deadline = Instant::now() + Duration::from_secs(30 * 60);
    while !done() {
        assert!(child.ended().is_none(), "the copy ended before {what}");
        assert!(Instant::now() < deadline, "never {what}");
        std::thread::sleep(Duration::from_millis(50));
    }
    child.child().kill().unwrap();
    child.child().wait().unwrap();
}

fn ledger(store: &Path, kind: &str) -> u64 {
    count(
        store,
        &format!(
            "SELECT coalesce(sum(coalesce(received, reserved)), 0) FROM transfers WHERE kind = '{kind}'"
        ),
    )
}

/// The whole copy of the test account under a 20 MB budget, killed twice
/// and resumed (S30); nothing changed on Gmail, every flag and label as
/// the server has them. Then keeping up: a mail the phone appends stored
/// within 10 s, a label it sets seen at the next catch-up.
#[tokio::test(flavor = "multi_thread")]
#[ignore = "on the Gmail test account: OWL_TEST_GMAIL=<its address>, on purpose only"]
async fn the_copy_killed_twice_resumes_then_keeps_up() {
    let address = address();
    let sandbox = Sandbox::new();
    let store = sandbox.root().join("store");
    let clock = sandbox.root().join("clock");
    TestClock::at(&clock, T0);
    let wire = Wire::default();
    let mut session = open(&mut opener(&address, &wire)).await;
    let all_mail = wire_of(&mut session, Role::All).await;
    let before = view(&mut session).await;
    session.logout().await.expect("LOGOUT");
    start(&store);

    // Killed once its first whole message is stored, then at half of them.
    let full = || {
        count(
            &store,
            "SELECT count(*) FROM messages WHERE content = 'full'",
        )
    };
    let mut child = spawn_copy(&sandbox, &store, &clock);
    kill_when(&mut child, "a whole message", || full() > 0);
    let mut child = spawn_copy(&sandbox, &store, &clock);
    let half = (before.marks.len() - before.junk.len()) as u64 / 2;
    kill_when(&mut child, "half the messages", || full() >= half);
    let storage = StoreThread::spawn(open_store(&store));
    let test_clock = TestClock::at(&clock, T0);
    assert_eq!(copy_until_done(&storage, &test_clock).await, Outcome::Done);
    drop(storage);

    // Everything here: whole but Junk's, by its headers.
    let here: BTreeSet<u64> = {
        let db = db(&store);
        let mut statement = db.prepare("SELECT gm_msgid FROM messages").unwrap();
        statement
            .query_map([], |r| r.get::<_, i64>(0))
            .unwrap()
            .map(|id| id.unwrap() as u64)
            .collect()
    };
    let missing: Vec<&u64> = before
        .marks
        .keys()
        .filter(|id| !here.contains(id))
        .collect();
    assert!(missing.is_empty(), "not copied: {missing:?}");
    let headers_only = count(
        &store,
        "SELECT count(*) FROM messages WHERE content = 'headers'",
    );
    assert_eq!(headers_only, before.junk.len() as u64);
    let checked = open_store(&store).check().unwrap();
    assert_eq!(checked.altered_blobs, 0);
    assert!(checked.damaged.is_empty());
    // A kill costs at most what was in flight.
    let whole_bytes = count(
        &store,
        "SELECT coalesce(sum(size), 0) FROM messages WHERE content = 'full'",
    );
    let bodies = ledger(&store, "bodies");
    assert!(
        bodies * 100 <= whole_bytes * 105,
        "{bodies} bytes of bodies for {whole_bytes} stored"
    );
    assert_windows_under(&store, BUDGET);
    let days = (TestClock::at(&clock, T0).now() - T0) / DAY;
    println!(
        "the test account: {} messages ({} in Junk), {whole_bytes} bytes whole; the copy took \
         {days} days of the test clock; the ledger: survey {}, headers {}, bodies {bodies}",
        before.marks.len(),
        before.junk.len(),
        ledger(&store, "survey"),
        ledger(&store, "headers"),
    );

    // Nothing changed on Gmail; the store has what it shows.
    let mut session = open(&mut opener(&address, &wire)).await;
    let after = view(&mut session).await;
    session.logout().await.expect("LOGOUT");
    let moved = assert_unchanged(&before, &after);
    println!("mailboxes whose mail moved meanwhile: {}", moved.len());
    assert_eq!(stored_marks(&store, &before.all), {
        let mut server = after.marks.clone();
        server.retain(|id, _| before.all.contains(id));
        server
    });
    assert!(wire.counts().refused.is_empty(), "{:?}", wire.counts());

    // Keeping up, on the system's clock: the phone appends a mail, then
    // labels it.
    let schedule = Schedule {
        regular: Duration::from_secs(10),
        ..Schedule::default()
    };
    // Which catch-up stored the mail, IDLE's (`Inbox`) or the regular one,
    // with its time: the copy's logs only, never zbus's, whose messages
    // carry the token.
    {
        use tracing_subscriber::layer::SubscriberExt;
        let only_ours = tracing_subscriber::filter::Targets::new()
            .with_target("owl_sync", tracing::Level::DEBUG);
        let subscriber = tracing_subscriber::fmt()
            .with_max_level(tracing::Level::DEBUG)
            .with_test_writer()
            .finish()
            .with(only_ours);
        let _ = tracing::subscriber::set_global_default(subscriber);
    }
    let mut running = run(&store, &address, &wire, schedule, 2_000_000_000);
    running
        .until("up to date", PATIENCE, |s| *s == State::UpToDate)
        .await;
    let (mail, message_id, subject) = small_mail("new mail");
    let mut phone = Phone::new(&address, &all_mail).await;
    phone.append(&mail).await;
    let took = eventually(PATIENCE, "the new mail stored", || {
        stored(&store, &subject) > 0
    })
    .await;
    println!("the new mail was stored {took:?} after its APPEND");
    assert!(took < NEW_MAIL_WITHIN, "the new mail took {took:?}");
    phone.label(&message_id).await;
    phone.logout().await;
    let took = eventually(PATIENCE, "the label seen", || {
        labelled(&store, &subject) > 0
    })
    .await;
    println!("the label was seen {took:?} after it was set");
    running.assert_never_failed();
    running.stop().await;

    // Only the phone's writes changed the server.
    let mut session = open(&mut opener(&address, &wire)).await;
    let last = view(&mut session).await;
    session.logout().await.expect("LOGOUT");
    assert_unchanged(&after, &last);
    assert!(wire.counts().refused.is_empty(), "{:?}", wire.counts());
    println!(
        "bytes read from Gmail by the product: {}; most connections at once: {}",
        wire.counts().received,
        wire.counts().most_open
    );
}

/// Keeping up past the token's end (copy.md section 7): an hour, the
/// sessions renewed before their token ends, or closed by Gmail at its end
/// as planned; never an error. A mail the phone appends then is stored
/// within 10 s.
#[tokio::test(flavor = "multi_thread")]
#[ignore = "on the Gmail test account: OWL_TEST_GMAIL=<its address>, on purpose only"]
async fn a_session_outlives_its_token() {
    let address = address();
    let sandbox = Sandbox::new();
    let store = sandbox.root().join("store");
    let wire = Wire::default();
    let mut session = open(&mut opener(&address, &wire)).await;
    let all_mail = wire_of(&mut session, Role::All).await;
    session.logout().await.expect("LOGOUT");
    let (_, expires) = token(&address).await;
    start(&store);
    // The headers' copy and a few bodies, then nothing: the budget is
    // spent, and keeping up goes on.
    let mut running = run(&store, &address, &wire, Schedule::default(), 10_000_000);
    running
        .until("resting", Duration::from_secs(10 * 60), |s| {
            matches!(s, State::Limited { .. } | State::UpToDate)
        })
        .await;
    let past = expires + Duration::from_secs(2 * 60);
    println!(
        "the token ends in {:?}: keeping up until 2 minutes after",
        expires.saturating_duration_since(Instant::now())
    );
    tokio::time::sleep_until(past.into()).await;
    running.assert_never_failed();

    let (mail, _, subject) = small_mail("past the token");
    let mut phone = Phone::new(&address, &all_mail).await;
    phone.append(&mail).await;
    phone.logout().await;
    let took = eventually(PATIENCE, "the new mail stored", || {
        stored(&store, &subject) > 0
    })
    .await;
    println!("the new mail was stored {took:?} after its APPEND");
    assert!(took < NEW_MAIL_WITHIN, "the new mail took {took:?}");
    running.assert_never_failed();
    running.stop().await;
    let counts = wire.counts();
    assert!(counts.refused.is_empty(), "{counts:?}");
    assert!(counts.most_open <= 2, "{counts:?}");
    println!(
        "bytes read from Gmail by the product: {}; sign-ins: {}",
        counts.received,
        counts.sent.get("AUTHENTICATE").copied().unwrap_or(0)
    );
}

// --- Keeping up ---

struct Running {
    controls: mpsc::UnboundedSender<Control>,
    state: watch::Receiver<State>,
    states: Arc<Mutex<Vec<State>>>,
    task: tokio::task::JoinHandle<()>,
}

fn run(store: &Path, address: &str, wire: &Wire, schedule: Schedule, budget: u64) -> Running {
    let storage = StoreThread::spawn(open_store(store));
    let runner = Runner::new(
        opener(address, wire),
        storage,
        owl_sync::SystemClock,
        RunSettings { budget, schedule },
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

    /// No state but connecting, copying, resting: no error, no sign-in
    /// asked, no retry.
    fn assert_never_failed(&self) {
        let states = self.states.lock().unwrap();
        let failed: Vec<&State> = states
            .iter()
            .filter(|s| {
                !matches!(
                    s,
                    State::Connecting | State::Copying | State::UpToDate | State::Limited { .. }
                )
            })
            .collect();
        assert!(failed.is_empty(), "{states:?}");
    }

    async fn stop(self) {
        let _ = self.controls.send(Control::Stop);
        tokio::time::timeout(PATIENCE, self.task)
            .await
            .expect("the runner stops")
            .expect("the runner's task");
    }
}
