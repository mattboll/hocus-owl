//! The outbox's sender (writing.md sections 6, 11 and 14; ticket 7.7), over
//! the runner, against the bench's SMTP responder in Gmail mode (it files
//! each message it keeps into Sent, as Gmail does) and Dovecot behind the
//! proxy's Gmail layer, on a schedule shrunk so that minutes pass in a
//! second. Messages are built by `owl-compose`, entries written by the
//! store's `enqueue`, as the window's `send` does.
//!
//! Gmail files the copy, never an APPEND (SYNC-11, CONT-38); Bcc in the
//! envelope only (CONT-02); a cut after the final dot settled by All Mail,
//! never by sending again, and a message not found sent again only by
//! Renvoyer, with the same bytes (SYNC-20); Envoyer twice and a restart
//! during the hold, one submission (SYNC-21); one message refused, one
//! deferred, one at once (SYNC-23); each account submits as itself
//! (SYNC-24); a kill after each move of a send, one submission (S30); a line
//! the guard refuses, never written, the account in `error`.

use std::net::SocketAddr;
use std::path::Path;
use std::sync::{Arc, Mutex};
use std::time::{Duration, Instant};

use owl_bench::{
    Act, Event, Fate, Gmail, Helper, Locale, PASSWORD, Proxy, Received, Sandbox, Smtp, SmtpSetup,
    SmtpTls, Step, Tokens, USER,
};
use owl_compose::{Limits, Mailbox, Stamp};
use owl_config::Account;
use owl_imap::{Server, Wire};
use owl_secrets::{Credentials, ScriptedSignIn, Secret, SignIn, SignInOutcome};
use owl_store::{DraftError, DraftFields, NewDraft, NewSend, Pace, Person, Who};
use owl_sync::{Control, Opener, Post, RunSettings, Runner, Schedule, State, Storage, StoreThread};
use owl_types::{
    AccountId, DraftMode, DraftState, OutboxId, OutboxState, SendTrouble, SentCopy, SentCopyBy,
};
use tokio::sync::{mpsc, watch};
use tokio::task::JoinHandle;

use crate::bench::{BUDGET, Bench, PATIENCE, T0, account, eventually, facts_account};
use crate::runner::fast;
use crate::sending::user_rights;

const ADA: &str = "ada@example.com";
const BOB: &str = "bob@example.org";
const CAROL: &str = "carol@example.net";

fn person(address: &str) -> Person {
    Person {
        name: None,
        address: address.to_owned(),
    }
}

/// The submission server: the responder, trusted by its certificate.
fn submission(port: u16, certificate: Vec<u8>) -> owl_smtp::Server {
    with_patience(owl_smtp::Server::tls("localhost", port).trusting(certificate))
}

/// A plain server's on 587: the responder, `STARTTLS` first.
fn on_587(port: u16, certificate: Vec<u8>) -> owl_smtp::Server {
    with_patience(owl_smtp::Server::starttls("localhost", port).trusting(certificate))
}

fn with_patience(mut server: owl_smtp::Server) -> owl_smtp::Server {
    server.timeouts = owl_smtp::Timeouts {
        connect: PATIENCE,
        answer: PATIENCE,
        dot: PATIENCE,
    };
    server
}

fn imap(addr: SocketAddr) -> Server {
    let mut server = Server::loopback(addr).expect("a loopback address");
    server.timeouts.connect = PATIENCE;
    server.timeouts.answer = PATIENCE;
    server.timeouts.done = Duration::from_secs(2);
    server
}

/// The bench's password, for IMAP through the Gmail layer and SMTP alike.
pub(crate) fn password(id: &AccountId) -> ScriptedSignIn {
    let sign_in = ScriptedSignIn::default();
    sign_in.set(
        id,
        SignInOutcome::Credentials(Credentials::AppPassword {
            user: USER.to_owned(),
            password: Secret::new(PASSWORD),
        }),
    );
    sign_in
}

/// What was sent: the entry, its Message-ID and its bytes.
struct Sent {
    entry: OutboxId,
    message_id: String,
    bytes: Vec<u8>,
}

/// Envoyer on a new message from `from` to `to`, with `bcc`, on Gmail: the
/// draft written, its bytes built, the entry held.
async fn envoyer<S: Storage>(
    storage: &S,
    from: &str,
    to: &[&str],
    bcc: &[&str],
    subject: &str,
) -> Sent {
    envoyer_on(storage, Filed::ByGmail, from, to, bcc, subject).await
}

/// Who files the copy in Envoyés of what an account sends.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum Filed {
    ByGmail,
    /// A plain server: its client appends it (`ClientSaves`), unless the
    /// server is known to file its own, as the daemon's `send` decides.
    OnAPlainServer,
}

/// Envoyer as [`envoyer`] does, on an account whose copy is `filed`.
async fn envoyer_on<S: Storage>(
    storage: &S,
    filed: Filed,
    from: &str,
    to: &[&str],
    bcc: &[&str],
    subject: &str,
) -> Sent {
    let fields = DraftFields {
        to: to.iter().map(|a| person(a)).collect(),
        bcc: bcc.iter().map(|a| person(a)).collect(),
        subject: subject.to_owned(),
        text: format!("{subject}: le texte."),
        ..DraftFields::default()
    };
    let author = Mailbox::new(Some("Ada Lovelace"), from);
    let draft = owl_compose::Draft {
        signature: None,
        formats: None,
        from: author.clone(),
        to: to.iter().map(|a| Mailbox::new(None, a)).collect(),
        cc: Vec::new(),
        bcc: bcc.iter().map(|a| Mailbox::new(None, a)).collect(),
        subject: subject.to_owned(),
        text: fields.text.clone(),
        quote: None,
        in_reply_to: None,
        references: Vec::new(),
        attachments: Vec::new(),
        inline: Vec::new(),
        lang: owl_words::Lang::French,
    };
    let stamp = Stamp {
        message_id: owl_compose::new_message_id(&author).unwrap(),
        date: owl_compose::local_date(T0).unwrap(),
    };
    let built = owl_compose::build(&draft, &stamp, &Limits::GMAIL).unwrap();
    // A plain server's copy keeps the Bcc the message never says (CONT-02).
    let with_bcc = (filed == Filed::OnAPlainServer)
        .then(|| owl_compose::with_bcc_field(&built.bytes, &draft.bcc));
    let new = NewDraft {
        mode: DraftMode::New,
        conversation: None,
        answered: None,
        from: person(from),
        fields: fields.clone(),
        in_reply_to: None,
        references: Vec::new(),
    };
    let message_id = stamp.message_id.clone();
    let bytes = built.bytes.clone();
    let entry = storage
        .run(move |s| {
            let draft = s
                .create_draft(
                    &Who::user(),
                    &new,
                    &user_rights(),
                    &mut Pace::new(),
                    Instant::now(),
                )
                .unwrap()
                .draft;
            let server_files = s.server_limits().unwrap().sent_copy == Some(SentCopyBy::Server);
            let send = NewSend {
                fields: &fields,
                message_id: &stamp.message_id,
                bytes: &built.bytes,
                with_bcc: with_bcc.as_deref(),
                from: &built.envelope.from,
                recipients: &built.envelope.recipients,
                sent_copy: if filed == Filed::OnAPlainServer && !server_files {
                    SentCopy::Pending
                } else {
                    SentCopy::ServerSaves
                },
            };
            s.enqueue(draft, &send).unwrap().0
        })
        .await
        .unwrap();
    Sent {
        entry,
        message_id,
        bytes,
    }
}

/// A running account, its outbox sent to the responder.
pub(crate) struct Running {
    controls: mpsc::UnboundedSender<Control>,
    /// Every state it went through, in order.
    states: Arc<Mutex<Vec<State>>>,
    /// What its submission server lacks, as last told.
    trouble: watch::Receiver<Option<SendTrouble>>,
    task: JoinHandle<()>,
}

impl Running {
    pub(crate) async fn stop(self) {
        let _ = self.controls.send(Control::Stop);
        tokio::time::timeout(PATIENCE, self.task)
            .await
            .expect("the runner stops")
            .expect("the runner's task");
    }
}

/// The account a test runs: its id, its address, how it signs in.
pub(crate) struct Signer<'a, I> {
    pub(crate) id: &'a AccountId,
    pub(crate) address: &'a str,
    pub(crate) sign_in: I,
}

/// Runs the account `signer` on `storage`, its outbox to `smtp`, told by
/// `post`; its verbs in `wire`.
pub(crate) fn run<I: SignIn + Send + Sync + 'static>(
    bench: &Bench<'_>,
    storage: Arc<StoreThread>,
    signer: Signer<'_, I>,
    smtp: owl_smtp::Server,
    post: &Post,
    wire: &Wire,
    schedule: Schedule,
) -> Running {
    let Signer {
        id,
        address,
        sign_in,
    } = signer;
    let _ = tracing_subscriber::fmt()
        .with_max_level(tracing::Level::DEBUG)
        .with_test_writer()
        .try_init();
    let opener = Opener::new(
        Account::new(id.clone(), "Travail", address),
        imap(bench.proxy.addr()),
        sign_in,
        wire.clone(),
    );
    let runner = Runner::new(
        opener,
        storage,
        bench.clock(),
        RunSettings {
            budget: BUDGET,
            schedule,
            account: facts_account(),
        },
    )
    .submitting(smtp, post.clone());
    let trouble = runner.send_trouble();
    let (controls, receiver) = mpsc::unbounded_channel();
    let (sender, mut state) = watch::channel(State::Connecting);
    let states = Arc::new(Mutex::new(Vec::new()));
    {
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
        states,
        trouble,
        task,
    }
}

/// A Gmail bench, its copy started, and the responder filing what it keeps.
fn gmail_bench(sandbox: &Sandbox) -> Bench<'_> {
    let bench = Bench::new(sandbox, true);
    bench.start();
    bench
}

pub(crate) fn responder<'d>(bench: &'d Bench<'_>, tokens: Tokens) -> Smtp<'d> {
    Smtp::gmail(
        SmtpSetup {
            tokens,
            ..SmtpSetup::default()
        },
        &bench.proxy,
        &bench.dovecot,
    )
}

pub(crate) fn server_of(smtp: &Smtp<'_>) -> owl_smtp::Server {
    submission(smtp.port(), smtp.certificate_der())
}

async fn state_of<S: Storage>(storage: &S, entry: OutboxId) -> OutboxState {
    storage
        .run(move |s| s.outbox_entry(entry))
        .await
        .unwrap()
        .unwrap()
        .unwrap()
        .state
}

/// Waits until `entry` is `state`, failing with every state it went
/// through.
pub(crate) async fn until<S: Storage>(
    storage: &S,
    entry: OutboxId,
    state: OutboxState,
    within: Duration,
) {
    let start = Instant::now();
    let mut seen = Vec::new();
    loop {
        let now = state_of(storage, entry).await;
        if seen.last() != Some(&now) {
            seen.push(now);
        }
        if now == state {
            return;
        }
        assert!(
            start.elapsed() < within,
            "entry {} not {state} within {within:?}: {seen:?}",
            entry.0
        );
        tokio::time::sleep(Duration::from_millis(20)).await;
    }
}

/// The messages the responder received with `message_id`.
fn received(smtp: &Smtp<'_>, message_id: &str) -> Vec<Received> {
    let header = format!("Message-ID: <{message_id}>");
    smtp.messages()
        .into_iter()
        .filter(|m| String::from_utf8_lossy(&m.bytes).contains(&header))
        .collect()
}

/// The copies of `message_id` in Dovecot's Sent.
fn in_sent(bench: &Bench<'_>, message_id: &str) -> usize {
    bench
        .dovecot
        .uids("Sent")
        .into_iter()
        .filter(|uid| bench.dovecot.message_id("Sent", *uid) == format!("<{message_id}>"))
        .count()
}

/// The `MAIL` lines the responder read.
pub(crate) fn mails(smtp: &Smtp<'_>) -> Vec<owl_bench::SmtpLine> {
    smtp.lines()
        .into_iter()
        .filter(|l| l.line.starts_with("MAIL FROM"))
        .collect()
}

// --- SYNC-11, CONT-38, CONT-02 ---

/// Gmail files the copy itself: one submission, Bcc in the envelope only,
/// never an APPEND; the copy found in All Mail makes it sent, after the
/// hold; the SMTP verbs counted on the account's wire.
#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn sync_11_gmail_files_the_copy_and_nothing_is_appended() {
    let sandbox = Sandbox::new();
    let bench = gmail_bench(&sandbox);
    let smtp = responder(&bench, Tokens::default());
    let storage = Arc::new(StoreThread::spawn(bench.open()));
    let (post, wire) = (Post::default(), Wire::default());
    let sent = envoyer(&*storage, ADA, &[BOB], &[CAROL], "Compte rendu").await;
    let held_at = Instant::now();
    let running = run(
        &bench,
        storage.clone(),
        Signer {
            id: &account(),
            address: ADA,
            sign_in: password(&account()),
        },
        server_of(&smtp),
        &post,
        &wire,
        fast(),
    );
    post.ring();
    until(&*storage, sent.entry, OutboxState::Sent, PATIENCE).await;

    let got = received(&smtp, &sent.message_id);
    assert_eq!(got.len(), 1, "{got:#?}");
    assert_eq!(got[0].fate, Fate::Accepted);
    assert_eq!(got[0].from, ADA);
    assert_eq!(got[0].to, vec![BOB.to_owned(), CAROL.to_owned()]);
    assert_eq!(got[0].bytes, sent.bytes, "the bytes recorded, exactly");
    let text = String::from_utf8_lossy(&got[0].bytes);
    assert!(!text.contains("\nBcc:") && !text.contains(CAROL), "{text}");
    let first = mails(&smtp)[0].at;
    assert!(first >= held_at + fast().hold, "sent before its hold ended");
    assert_eq!(in_sent(&bench, &sent.message_id), 1);
    assert!(
        !bench.proxy.commands().iter().any(|c| c.verb == "APPEND"),
        "an APPEND on Gmail"
    );
    let entry = storage
        .run(move |s| s.outbox_entry(sent.entry))
        .await
        .unwrap()
        .unwrap()
        .unwrap();
    assert_eq!(entry.sent_copy, SentCopy::Found);
    assert_eq!(entry.attempts, 1);
    let draft = storage
        .run(move |s| s.draft(entry.draft))
        .await
        .unwrap()
        .unwrap()
        .unwrap();
    assert_eq!(draft.state, DraftState::Sent);
    let counts = wire.counts();
    for verb in ["SMTP MAIL", "SMTP DATA", "SMTP MESSAGE"] {
        assert_eq!(counts.sent.get(verb), Some(&1), "{verb}: {counts:?}");
    }
    assert_eq!(counts.sent.get("SMTP RCPT"), Some(&2));
    assert!(counts.refused.is_empty(), "{counts:?}");
    // No record was made for the sent draft: nothing waits to be sent.
    let waiting = storage.run(|s| s.to_send()).await.unwrap().unwrap();
    assert!(waiting.is_empty(), "{waiting:?}");
    running.stop().await;
}

// --- SYNC-20 ---

/// The connection cut after the final dot, the message kept: `unknown`,
/// then found in All Mail, `sent`; given once.
#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn sync_20_a_cut_after_the_dot_is_found_in_all_mail_and_never_sent_again() {
    let sandbox = Sandbox::new();
    let bench = gmail_bench(&sandbox);
    let smtp = responder(&bench, Tokens::default());
    smtp.script(Step::Dot, Act::CutKept);
    let storage = Arc::new(StoreThread::spawn(bench.open()));
    let (post, wire) = (Post::default(), Wire::default());
    let sent = envoyer(&*storage, ADA, &[BOB], &[], "Coupé après le point").await;
    let running = run(
        &bench,
        storage.clone(),
        Signer {
            id: &account(),
            address: ADA,
            sign_in: password(&account()),
        },
        server_of(&smtp),
        &post,
        &wire,
        fast(),
    );
    until(&*storage, sent.entry, OutboxState::Sent, PATIENCE).await;
    let got = received(&smtp, &sent.message_id);
    assert_eq!(got.len(), 1, "{got:#?}");
    assert_eq!(got[0].fate, Fate::CutKept);
    assert_eq!(mails(&smtp).len(), 1, "sent again");
    assert_eq!(in_sent(&bench, &sent.message_id), 1);
    let looked = bench
        .proxy
        .commands()
        .iter()
        .filter(|c| c.line.contains("rfc822msgid:"))
        .count();
    assert!(looked >= 1, "never looked for in All Mail");
    running.stop().await;
}

/// The connection cut after the final dot, the message lost: `not_found`
/// once All Mail has not had it for `check_for`, nothing sent again
/// meanwhile; Renvoyer sends the same bytes, once.
#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn sync_20_a_message_not_found_goes_again_only_on_renvoyer_with_the_same_bytes() {
    let sandbox = Sandbox::new();
    let bench = gmail_bench(&sandbox);
    let smtp = responder(&bench, Tokens::default());
    smtp.script(Step::Dot, Act::Cut);
    let storage = Arc::new(StoreThread::spawn(bench.open()));
    let (post, wire) = (Post::default(), Wire::default());
    let sent = envoyer(&*storage, ADA, &[BOB], &[], "Perdu").await;
    let running = run(
        &bench,
        storage.clone(),
        Signer {
            id: &account(),
            address: ADA,
            sign_in: password(&account()),
        },
        server_of(&smtp),
        &post,
        &wire,
        fast(),
    );
    until(&*storage, sent.entry, OutboxState::Checking, PATIENCE).await;
    let checking = Instant::now();
    until(&*storage, sent.entry, OutboxState::NotFound, PATIENCE).await;
    assert!(checking.elapsed() >= fast().check_for - fast().check_every);
    // Left alone a while: never sent again by itself.
    tokio::time::sleep(fast().check_for).await;
    assert_eq!(state_of(&*storage, sent.entry).await, OutboxState::NotFound);
    assert_eq!(mails(&smtp).len(), 1, "sent again by itself");

    // Renvoyer: the same entry, back to `queued`.
    let entry = sent.entry;
    storage
        .run(move |s| s.outbox_move(entry, OutboxState::Queued, None))
        .await
        .unwrap()
        .unwrap();
    post.ring();
    until(&*storage, sent.entry, OutboxState::Sent, PATIENCE).await;
    let got = received(&smtp, &sent.message_id);
    assert_eq!(got.len(), 2, "{got:#?}");
    assert_eq!(got[0].fate, Fate::CutLost);
    assert_eq!(got[1].fate, Fate::Accepted);
    assert_eq!(got[0].bytes, got[1].bytes, "Renvoyer sends the same bytes");
    assert_eq!(got[1].bytes, sent.bytes);
    assert_eq!(in_sent(&bench, &sent.message_id), 1);
    running.stop().await;
}

// --- SYNC-21 ---

/// Envoyer twice within 10 ms: one entry. A restart during the hold holds
/// it again from the start: one submission, after the whole delay.
#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn sync_21_envoyer_twice_and_a_restart_during_the_hold_send_once() {
    let sandbox = Sandbox::new();
    let bench = gmail_bench(&sandbox);
    let smtp = responder(&bench, Tokens::default());
    let storage = Arc::new(StoreThread::spawn(bench.open()));
    let (post, wire) = (Post::default(), Wire::default());
    let sent = envoyer(&*storage, ADA, &[BOB], &[], "Deux fois").await;
    let entry = sent.entry;
    let again = storage
        .run(move |s| {
            let draft = s.outbox_entry(entry).unwrap().unwrap().draft;
            let fields = DraftFields::default();
            s.enqueue(
                draft,
                &NewSend {
                    fields: &fields,
                    message_id: "x@example.com",
                    bytes: b"x",
                    with_bcc: None,
                    from: ADA,
                    recipients: &[BOB.to_owned()],
                    sent_copy: SentCopy::ServerSaves,
                },
            )
        })
        .await
        .unwrap();
    assert!(
        matches!(
            again,
            Err(DraftError::NotNow {
                state: DraftState::Sending,
                ..
            })
        ),
        "{again:?}"
    );
    let schedule = Schedule {
        hold: Duration::from_secs(3),
        ..fast()
    };
    let first = run(
        &bench,
        storage.clone(),
        Signer {
            id: &account(),
            address: ADA,
            sign_in: password(&account()),
        },
        server_of(&smtp),
        &post,
        &wire,
        schedule,
    );
    tokio::time::sleep(Duration::from_millis(300)).await;
    first.stop().await;
    assert_eq!(state_of(&*storage, sent.entry).await, OutboxState::Held);
    let restarted = Instant::now();
    let second = run(
        &bench,
        storage.clone(),
        Signer {
            id: &account(),
            address: ADA,
            sign_in: password(&account()),
        },
        server_of(&smtp),
        &post,
        &wire,
        schedule,
    );
    until(&*storage, sent.entry, OutboxState::Sent, PATIENCE).await;
    let lines = mails(&smtp);
    assert_eq!(lines.len(), 1, "{lines:#?}");
    assert!(
        lines[0].at >= restarted + schedule.hold,
        "not held again from the start"
    );
    assert_eq!(received(&smtp, &sent.message_id).len(), 1);
    second.stop().await;
}

// --- SYNC-23 ---

/// Three queued: Ann's refused for good (`rejected`, Gmail's words), Ben's
/// deferred twice then sent after its backoff, Cat's sent at once, not
/// waiting for Ben's.
#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn sync_23_one_refused_one_deferred_one_at_once() {
    let sandbox = Sandbox::new();
    let bench = gmail_bench(&sandbox);
    let smtp = responder(&bench, Tokens::default());
    smtp.script_where(
        Step::Dot,
        "ann@example.org",
        Act::Answer("552 5.7.0 This message was blocked".to_owned()),
    );
    for _ in 0..2 {
        smtp.script_where(
            Step::Rcpt,
            "ben@example.org",
            Act::Answer("451 4.3.0 Try again later".to_owned()),
        );
    }
    let storage = Arc::new(StoreThread::spawn(bench.open()));
    let (post, wire) = (Post::default(), Wire::default());
    let ann = envoyer(&*storage, ADA, &["ann@example.org"], &[], "Pour Ann").await;
    let ben = envoyer(&*storage, ADA, &["ben@example.org"], &[], "Pour Ben").await;
    let cat = envoyer(&*storage, ADA, &["cat@example.org"], &[], "Pour Cat").await;
    let running = run(
        &bench,
        storage.clone(),
        Signer {
            id: &account(),
            address: ADA,
            sign_in: password(&account()),
        },
        server_of(&smtp),
        &post,
        &wire,
        fast(),
    );
    until(&*storage, ann.entry, OutboxState::Rejected, PATIENCE).await;
    until(&*storage, cat.entry, OutboxState::Sent, PATIENCE).await;
    until(&*storage, ben.entry, OutboxState::Sent, PATIENCE).await;
    let words = storage
        .run(move |s| s.outbox_entry(ann.entry))
        .await
        .unwrap()
        .unwrap()
        .unwrap()
        .words;
    assert!(
        words.as_deref().is_some_and(|w| w.contains("blocked")),
        "{words:?}"
    );
    let rcpts = |to: &str| -> Vec<Instant> {
        smtp.lines()
            .into_iter()
            .filter(|l| l.line == format!("RCPT TO:<{to}>"))
            .map(|l| l.at)
            .collect()
    };
    let (ben_tries, cat_tries) = (rcpts("ben@example.org"), rcpts("cat@example.org"));
    assert_eq!(ben_tries.len(), 3, "Ben's tries");
    assert_eq!(cat_tries.len(), 1, "Cat's tries");
    assert!(cat_tries[0] < ben_tries[1], "Cat waited for Ben's backoff");
    assert!(ben_tries[1] - ben_tries[0] >= fast().backoff_first.mul_f64(0.8));
    assert_eq!(received(&smtp, &ann.message_id).len(), 1);
    assert_eq!(received(&smtp, &ben.message_id).len(), 1);
    assert_eq!(received(&smtp, &cat.message_id).len(), 1);
    assert_eq!(in_sent(&bench, &ann.message_id), 0);
    running.stop().await;
}

// --- SYNC-24 ---

/// Two accounts, each with its own token: each one's message is submitted
/// by its own runner, from its own address, counted on its own wire.
#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn sync_24_each_account_submits_as_itself() {
    const PERSO: &str = "ada.perso@example.net";
    let sandbox = Sandbox::new();
    let tokens = Tokens::default();
    let dovecot = sandbox.gmail_dovecot();
    let proxy = Proxy::gmail(dovecot.addr(), Gmail::new(Locale::French).tokens(&tokens));
    let bench = Bench::with(&sandbox, dovecot, proxy);
    bench.start();
    let smtp = responder(&bench, tokens.clone());
    let perso = AccountId::try_from("perso".to_owned()).unwrap();
    let perso_dir = sandbox.root().join("store-perso");
    {
        let mut store = owl_store::Store::open(
            &perso_dir,
            &perso,
            owl_store::Options { reserve: 1_000_000 },
        )
        .unwrap();
        let mut state = store.sync_state().unwrap();
        state.phase = owl_store::CopyPhase::Headers;
        store.set_sync_state(&state).unwrap();
    }
    let token_of = |id: &AccountId, address: &str| {
        let sign_in = ScriptedSignIn::default();
        let token = tokens.issue(address, Duration::from_secs(3600));
        sign_in.set(
            id,
            SignInOutcome::Credentials(Credentials::oauth2(
                address,
                Secret::new(token),
                Instant::now(),
                Duration::from_secs(3600),
                "goa_1",
            )),
        );
        sign_in
    };
    let work = Arc::new(StoreThread::spawn(bench.open()));
    let home = Arc::new(StoreThread::spawn(
        owl_store::Store::open(
            &perso_dir,
            &perso,
            owl_store::Options { reserve: 1_000_000 },
        )
        .unwrap(),
    ));
    // The reply from Travail, the new message from Perso.
    let reply = envoyer(&*work, ADA, &[BOB], &[], "Re: Compte rendu").await;
    let new = envoyer(&*home, PERSO, &[CAROL], &[], "Nouveau").await;
    let (work_wire, home_wire) = (Wire::default(), Wire::default());
    let a = run(
        &bench,
        work.clone(),
        Signer {
            id: &account(),
            address: ADA,
            sign_in: token_of(&account(), ADA),
        },
        server_of(&smtp),
        &Post::default(),
        &work_wire,
        fast(),
    );
    let b = run(
        &bench,
        home.clone(),
        Signer {
            id: &perso,
            address: PERSO,
            sign_in: token_of(&perso, PERSO),
        },
        server_of(&smtp),
        &Post::default(),
        &home_wire,
        fast(),
    );
    until(&*work, reply.entry, OutboxState::Sent, PATIENCE).await;
    until(&*home, new.entry, OutboxState::Sent, PATIENCE).await;
    let reply_got = received(&smtp, &reply.message_id);
    let new_got = received(&smtp, &new.message_id);
    assert_eq!((reply_got.len(), new_got.len()), (1, 1));
    assert_eq!(reply_got[0].from, ADA);
    assert_eq!(new_got[0].from, PERSO);
    assert_ne!(reply_got[0].conn, new_got[0].conn);
    for wire in [&work_wire, &home_wire] {
        assert_eq!(wire.counts().sent.get("SMTP MAIL"), Some(&1));
    }
    // Each session signed in with its own token, the only one its runner
    // has: the responder takes a token for its own address alone.
    let auths = smtp
        .lines()
        .into_iter()
        .filter(|l| l.line.starts_with("AUTH XOAUTH2"))
        .filter(|l| l.answer.as_deref().is_some_and(|a| a.starts_with("235")))
        .count();
    assert_eq!(auths, 2);
    a.stop().await;
    b.stop().await;
}

// --- The guard ---

/// A recipient the store's envelope smuggles a parameter into: the guard
/// never writes its `RCPT`, the entry is `rejected` as a bug of ours, and
/// the account goes to `error`, its refusal counted on the wire.
#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn a_line_the_guard_refuses_is_never_written_and_the_account_is_in_error() {
    let sandbox = Sandbox::new();
    let bench = gmail_bench(&sandbox);
    let smtp = responder(&bench, Tokens::default());
    let storage = Arc::new(StoreThread::spawn(bench.open()));
    let (post, wire) = (Post::default(), Wire::default());
    let sent = envoyer(&*storage, ADA, &[BOB], &[], "Passager clandestin").await;
    rusqlite::Connection::open(bench.store.join(owl_store::DATABASE))
        .unwrap()
        .execute(
            "UPDATE outbox SET recipients = ?2 WHERE id = ?1",
            rusqlite::params![sent.entry.0, format!("[\"{BOB}> NOTIFY=NEVER\"]")],
        )
        .unwrap();
    let running = run(
        &bench,
        storage.clone(),
        Signer {
            id: &account(),
            address: ADA,
            sign_in: password(&account()),
        },
        server_of(&smtp),
        &post,
        &wire,
        fast(),
    );
    until(&*storage, sent.entry, OutboxState::Rejected, PATIENCE).await;
    eventually(PATIENCE, "the account in error", || {
        running
            .states
            .lock()
            .unwrap()
            .iter()
            .any(|s| matches!(s, State::Error { .. }))
    })
    .await;
    assert!(
        !smtp.lines().iter().any(|l| l.line.starts_with("RCPT")),
        "{:#?}",
        smtp.lines()
    );
    assert!(smtp.messages().is_empty());
    assert_eq!(wire.counts().refused.get("SMTP RCPT"), Some(&1));
    let words = storage
        .run(move |s| s.outbox_entry(sent.entry))
        .await
        .unwrap()
        .unwrap()
        .unwrap()
        .words
        .unwrap_or_default();
    assert!(words.contains("a bug of Hocus Owl"), "{words}");
    running.stop().await;
}

// --- S30 ---

/// The child the test below starts: runs the account, its process killed
/// (SIGKILL) right after the `OWL_POST_KILL`th move of an outbox entry is
/// committed.
#[test]
#[ignore = "started by the tests of this file"]
fn child() {
    let Some(store) = std::env::var_os("OWL_POST_STORE") else {
        return;
    };
    let imap_addr: SocketAddr = std::env::var("OWL_POST_IMAP").unwrap().parse().unwrap();
    let port: u16 = std::env::var("OWL_POST_SMTP").unwrap().parse().unwrap();
    let certificate = std::fs::read(std::env::var("OWL_POST_CERT").unwrap()).unwrap();
    let kill: u64 = std::env::var("OWL_POST_KILL").unwrap().parse().unwrap();
    let clock = std::env::var("OWL_POST_CLOCK").unwrap();
    // A plain server's account: STARTTLS on 587, its copy appended.
    let smtp = match std::env::var_os("OWL_POST_STARTTLS") {
        Some(_) => on_587(port, certificate),
        None => submission(port, certificate),
    };
    let runtime = tokio::runtime::Builder::new_multi_thread()
        .worker_threads(2)
        .enable_all()
        .build()
        .unwrap();
    runtime.block_on(async {
        let store = owl_store::Store::open(
            Path::new(&store),
            &account(),
            owl_store::Options { reserve: 1_000_000 },
        )
        .unwrap();
        owl_store::faults::arm(
            owl_store::Step::OutboxMoved,
            owl_store::faults::Fault::Kill,
            kill,
        );
        let opener = Opener::new(
            Account::new(account(), "Travail", ADA),
            imap(imap_addr),
            password(&account()),
            Wire::default(),
        );
        let runner = Runner::new(
            opener,
            StoreThread::spawn(store),
            owl_sync::clock::TestClock::at(Path::new(&clock), T0),
            RunSettings {
                budget: BUDGET,
                schedule: fast(),
                account: facts_account(),
            },
        )
        .submitting(smtp, Post::default());
        let (_controls, receiver) = mpsc::unbounded_channel();
        let (sender, _state) = watch::channel(State::Connecting);
        let _ = tokio::time::timeout(PATIENCE, runner.run(receiver, &sender)).await;
    });
    println!("not killed");
}

/// A send killed after each move of its entry (queued, submitting,
/// accepted, sent): started again, it ends `sent` with one submission.
/// Killed right after `submitting`, before a byte went, it is `unknown`,
/// then `not_found`: Renvoyer sends it, once (SYNC-20).
#[test]
fn s30_a_kill_after_each_move_of_a_send_ends_with_one_submission() {
    let sandbox = Sandbox::new();
    let bench = gmail_bench(&sandbox);
    let smtp = responder(&bench, Tokens::default());
    let certificate = sandbox.root().join("smtp.der");
    std::fs::write(&certificate, smtp.certificate_der()).unwrap();
    let runtime = tokio::runtime::Builder::new_multi_thread()
        .worker_threads(2)
        .enable_all()
        .build()
        .unwrap();
    for kill in 1..=4u64 {
        let sent = runtime.block_on(async {
            let storage = StoreThread::spawn(bench.open());
            envoyer(&storage, ADA, &[BOB], &[], &format!("Tué au pas {kill}")).await
        });
        let mut command = std::process::Command::new(std::env::current_exe().unwrap());
        command
            .args(["outbox::child", "--exact", "--ignored", "--nocapture"])
            .env_clear()
            .envs(sandbox.vars())
            .env("OWL_POST_STORE", &bench.store)
            .env("OWL_POST_IMAP", bench.proxy.addr().to_string())
            .env("OWL_POST_SMTP", smtp.port().to_string())
            .env("OWL_POST_CERT", &certificate)
            .env("OWL_POST_CLOCK", &bench.clock)
            .env("OWL_POST_KILL", kill.to_string())
            .stdout(std::process::Stdio::piped())
            .stderr(std::process::Stdio::null());
        let mut child = Helper::spawn("outbox", command);
        let status = child.child().wait().unwrap();
        assert!(!status.success(), "move {kill}: the sender was not killed");

        runtime.block_on(async {
            let storage = Arc::new(StoreThread::spawn(bench.open()));
            let post = Post::default();
            let running = run(
                &bench,
                storage.clone(),
                Signer {
                    id: &account(),
                    address: ADA,
                    sign_in: password(&account()),
                },
                server_of(&smtp),
                &post,
                &Wire::default(),
                fast(),
            );
            if kill == 2 {
                // `submitting`, nothing given: uncertain, never resent.
                until(&*storage, sent.entry, OutboxState::NotFound, PATIENCE).await;
                assert!(received(&smtp, &sent.message_id).is_empty());
                let entry = sent.entry;
                storage
                    .run(move |s| s.outbox_move(entry, OutboxState::Queued, None))
                    .await
                    .unwrap()
                    .unwrap();
                post.ring();
            }
            until(&*storage, sent.entry, OutboxState::Sent, PATIENCE).await;
            running.stop().await;
        });
        let got = received(&smtp, &sent.message_id);
        assert_eq!(got.len(), 1, "move {kill}: {got:#?}");
        assert!(got[0].kept());
        assert_eq!(in_sent(&bench, &sent.message_id), 1, "move {kill}");
    }
    // Waits for the time a missed look could take, then checks nothing
    // more went.
    runtime.block_on(eventually(PATIENCE, "the responder settles", || {
        smtp.messages().len() == 4
    }));
}

// --- A plain server (opening.md section 3.5) ---

/// A plain Dovecot behind the fault proxy, its copy started.
fn plain_bench(sandbox: &Sandbox) -> Bench<'_> {
    let bench = Bench::new(sandbox, false);
    bench.start();
    bench
}

/// A plain server's submission on 587, keeping no copy of what it takes.
fn plain_responder() -> Smtp<'static> {
    Smtp::start(SmtpSetup {
        tls: SmtpTls::StartTls,
        ..SmtpSetup::default()
    })
}

fn plain_server_of(smtp: &Smtp<'_>) -> owl_smtp::Server {
    on_587(smtp.port(), smtp.certificate_der())
}

/// The APPEND lines clients wrote.
fn appends(bench: &Bench<'_>) -> Vec<String> {
    bench
        .proxy
        .commands()
        .into_iter()
        .filter(|c| c.verb == "APPEND")
        .map(|c| c.line)
        .collect()
}

/// The UIDs in Dovecot's Sent of `message_id`.
fn sent_uids(bench: &Bench<'_>, message_id: &str) -> Vec<u32> {
    bench
        .dovecot
        .uids("Sent")
        .into_iter()
        .filter(|uid| bench.dovecot.message_id("Sent", *uid) == format!("<{message_id}>"))
        .collect()
}

async fn entry_of<S: Storage>(storage: &S, entry: OutboxId) -> owl_store::OutboxEntry {
    storage
        .run(move |s| s.outbox_entry(entry))
        .await
        .unwrap()
        .unwrap()
        .unwrap()
}

/// Sent through STARTTLS and `AUTH PLAIN`, then the copy appended once to
/// Sent, `\Seen`, with its `Bcc:`, which the message submitted never says
/// (SYNC-11 for a client that saves, CONT-02).
#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn plain_sent_once_then_its_copy_appended_to_sent_with_its_bcc() {
    let sandbox = Sandbox::new();
    let bench = plain_bench(&sandbox);
    let smtp = plain_responder();
    let storage = Arc::new(StoreThread::spawn(bench.open()));
    let (post, wire) = (Post::default(), Wire::default());
    let sent = envoyer_on(
        &*storage,
        Filed::OnAPlainServer,
        ADA,
        &[BOB],
        &[CAROL],
        "Compte rendu",
    )
    .await;
    let running = run(
        &bench,
        storage.clone(),
        Signer {
            id: &account(),
            address: ADA,
            sign_in: password(&account()),
        },
        plain_server_of(&smtp),
        &post,
        &wire,
        fast(),
    );
    until(&*storage, sent.entry, OutboxState::Sent, PATIENCE).await;

    let got = received(&smtp, &sent.message_id);
    assert_eq!(got.len(), 1, "{got:#?}");
    assert_eq!(got[0].to, vec![BOB.to_owned(), CAROL.to_owned()]);
    assert_eq!(got[0].bytes, sent.bytes);
    assert!(!String::from_utf8_lossy(&got[0].bytes).contains(CAROL));
    let lines: Vec<String> = smtp.lines().into_iter().map(|l| l.line).collect();
    assert_eq!(
        lines[..4],
        [
            "EHLO [127.0.0.1]",
            "STARTTLS",
            "EHLO [127.0.0.1]",
            "AUTH PLAIN"
        ]
    );

    let copies = sent_uids(&bench, &sent.message_id);
    assert_eq!(copies.len(), 1, "one copy in Sent");
    assert_eq!(
        bench.dovecot.header("Sent", copies[0], "Bcc"),
        format!("<{CAROL}>")
    );
    let flags = bench.dovecot.flags("Sent", copies[0]).unwrap();
    assert!(flags.contains(&"\\Seen".to_owned()), "{flags:?}");
    let appended = appends(&bench);
    assert_eq!(appended.len(), 1, "{appended:?}");
    assert!(
        appended[0].contains("APPEND \"Sent\" (\\Seen) {"),
        "{appended:?}"
    );
    let entry = entry_of(&*storage, sent.entry).await;
    assert_eq!(entry.sent_copy, SentCopy::Appended);
    // Who files was unknown: Sent searched before the APPEND, counted
    // after; one copy, the account appends its own from now on.
    let first = bench.proxy.commands();
    assert_eq!(
        in_order(&first, &sent.message_id),
        ["search", "append", "search"]
    );
    let limits = storage.run(|s| s.server_limits()).await.unwrap().unwrap();
    assert_eq!(limits.sent_copy, Some(SentCopyBy::Client));
    let counts = wire.counts();
    assert_eq!(counts.sent.get("APPEND"), Some(&1), "{counts:?}");
    assert_eq!(counts.sent.get("SMTP STARTTLS"), Some(&1), "{counts:?}");
    assert!(counts.refused.is_empty(), "{counts:?}");

    // Known now: no search before the next one's APPEND.
    let next = envoyer_on(
        &*storage,
        Filed::OnAPlainServer,
        ADA,
        &[BOB],
        &[],
        "Le suivant",
    )
    .await;
    post.ring();
    until(&*storage, next.entry, OutboxState::Sent, PATIENCE).await;
    let after = bench.proxy.commands().split_off(first.len());
    assert_eq!(in_order(&after, &next.message_id), ["append", "search"]);
    assert_eq!(sent_uids(&bench, &next.message_id).len(), 1);
    running.stop().await;
}

/// Among `commands`, in order, the searches of Sent for `message_id` and
/// the `APPEND`s (whose lines name no Message-ID: the test keeps one
/// message's copy to a stretch of them).
fn in_order(commands: &[owl_bench::Command], message_id: &str) -> Vec<&'static str> {
    commands
        .iter()
        .filter_map(|c| match c.verb.as_str() {
            "APPEND" => Some("append"),
            "UID SEARCH" if c.line.contains(message_id) => Some("search"),
            _ => None,
        })
        .collect()
}

/// The APPEND answered, its answer cut on its way back: the copy is
/// searched for by its Message-ID, found, never appended again (SYNC-14).
#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn plain_sync_14_an_append_whose_answer_was_cut_is_found_not_made_twice() {
    let sandbox = Sandbox::new();
    let bench = plain_bench(&sandbox);
    let smtp = plain_responder();
    bench.proxy.cut_after_answer("APPEND");
    let storage = Arc::new(StoreThread::spawn(bench.open()));
    let (post, wire) = (Post::default(), Wire::default());
    let sent = envoyer_on(
        &*storage,
        Filed::OnAPlainServer,
        ADA,
        &[BOB],
        &[],
        "Coupé après l'APPEND",
    )
    .await;
    let running = run(
        &bench,
        storage.clone(),
        Signer {
            id: &account(),
            address: ADA,
            sign_in: password(&account()),
        },
        plain_server_of(&smtp),
        &post,
        &wire,
        fast(),
    );
    until(&*storage, sent.entry, OutboxState::Sent, PATIENCE).await;
    assert!(
        bench
            .proxy
            .record()
            .iter()
            .any(|e| matches!(e, Event::CutAfterAnswer { command, .. } if command == "APPEND")),
        "the APPEND's answer was not cut"
    );
    assert_eq!(appends(&bench).len(), 1, "appended twice");
    assert_eq!(sent_uids(&bench, &sent.message_id).len(), 1);
    let searched = bench
        .proxy
        .commands()
        .iter()
        .filter(|c| c.verb == "UID SEARCH" && c.line.contains(&sent.message_id))
        .count();
    assert!(searched >= 1, "never searched for");
    assert_eq!(
        entry_of(&*storage, sent.entry).await.sent_copy,
        SentCopy::Appended
    );
    assert_eq!(received(&smtp, &sent.message_id).len(), 1);
    running.stop().await;
}

/// The copy refused, `[OVERQUOTA]`: the mail is sent all the same, its
/// copy waiting with the server's words, nothing submitted again; room
/// back, one APPEND makes it (SYNC-22).
#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn plain_sync_22_a_copy_refused_leaves_the_mail_sent_and_goes_once_room_is_back() {
    let sandbox = Sandbox::new();
    let bench = plain_bench(&sandbox);
    let smtp = plain_responder();
    bench
        .proxy
        .answer_no("APPEND", "[OVERQUOTA] Quota exceeded", 1);
    let storage = Arc::new(StoreThread::spawn(bench.open()));
    let (post, wire) = (Post::default(), Wire::default());
    let sent = envoyer_on(
        &*storage,
        Filed::OnAPlainServer,
        ADA,
        &[BOB],
        &[],
        "Boîte pleine",
    )
    .await;
    // The copy's second try waits long enough to be seen waiting.
    let schedule = Schedule {
        backoff_first: Duration::from_secs(2),
        backoff_max: Duration::from_secs(4),
        ..fast()
    };
    let running = run(
        &bench,
        storage.clone(),
        Signer {
            id: &account(),
            address: ADA,
            sign_in: password(&account()),
        },
        plain_server_of(&smtp),
        &post,
        &wire,
        schedule,
    );
    let entry = sent.entry;
    let start = Instant::now();
    let mut waiting = None;
    while start.elapsed() < PATIENCE {
        let now = entry_of(&*storage, entry).await;
        if now.sent_copy == SentCopy::Pending && now.words.is_some() {
            waiting = Some(now);
            break;
        }
        tokio::time::sleep(Duration::from_millis(20)).await;
    }
    let waiting = waiting.expect("the copy waiting with the server's words");
    assert_eq!(waiting.state, OutboxState::Accepted, "the mail is sent");
    assert!(
        waiting
            .words
            .as_deref()
            .is_some_and(|w| w.contains("OVERQUOTA")),
        "{waiting:?}"
    );
    until(&*storage, entry, OutboxState::Sent, PATIENCE).await;
    assert_eq!(appends(&bench).len(), 2, "{:?}", appends(&bench));
    assert_eq!(sent_uids(&bench, &sent.message_id).len(), 1);
    assert_eq!(mails(&smtp).len(), 1, "submitted again");
    let done = entry_of(&*storage, entry).await;
    assert_eq!((done.sent_copy, done.words), (SentCopy::Appended, None));
    running.stop().await;
}

/// A plain server that files its own copy as it takes the message: while
/// who files is unknown, Sent is searched before any APPEND and the
/// server's copy found there, the account `ServerSaves`, nothing appended,
/// one copy only; the next send is looked for in Sent, and one whose
/// connection was cut after its final dot is found there (SYNC-11,
/// SYNC-20). The wire carries no APPEND at all.
#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn plain_sync_11_a_server_filing_its_own_is_found_before_any_append() {
    let sandbox = Sandbox::new();
    let bench = plain_bench(&sandbox);
    let smtp = Smtp::filing(
        SmtpSetup {
            tls: SmtpTls::StartTls,
            ..SmtpSetup::default()
        },
        &bench.dovecot,
    );
    let storage = Arc::new(StoreThread::spawn(bench.open()));
    let (post, wire) = (Post::default(), Wire::default());
    let plain = Filed::OnAPlainServer;
    let first = envoyer_on(&*storage, plain, ADA, &[BOB], &[], "Premier").await;
    let running = run(
        &bench,
        storage.clone(),
        Signer {
            id: &account(),
            address: ADA,
            sign_in: password(&account()),
        },
        plain_server_of(&smtp),
        &post,
        &wire,
        fast(),
    );
    until(&*storage, first.entry, OutboxState::Sent, PATIENCE).await;
    assert_eq!(
        sent_uids(&bench, &first.message_id).len(),
        1,
        "the server's alone"
    );
    let limits = storage.run(|s| s.server_limits()).await.unwrap().unwrap();
    assert_eq!(limits.sent_copy, Some(SentCopyBy::Server));
    assert_eq!(
        entry_of(&*storage, first.entry).await.sent_copy,
        SentCopy::Found
    );
    assert_eq!(
        in_order(&bench.proxy.commands(), &first.message_id),
        ["search"]
    );

    let second = envoyer_on(&*storage, plain, ADA, &[BOB], &[], "Second").await;
    assert_eq!(
        entry_of(&*storage, second.entry).await.sent_copy,
        SentCopy::ServerSaves
    );
    smtp.script_where(Step::Dot, "Troisi", Act::CutKept);
    let third = envoyer_on(&*storage, plain, ADA, &[BOB], &[], "Troisième").await;
    post.ring();
    until(&*storage, second.entry, OutboxState::Sent, PATIENCE).await;
    until(&*storage, third.entry, OutboxState::Sent, PATIENCE).await;
    for sent in [&second, &third] {
        assert_eq!(sent_uids(&bench, &sent.message_id).len(), 1);
        assert_eq!(received(&smtp, &sent.message_id).len(), 1, "sent again");
        assert_eq!(
            entry_of(&*storage, sent.entry).await.sent_copy,
            SentCopy::Found
        );
    }
    assert_eq!(received(&smtp, &third.message_id)[0].fate, Fate::CutKept);
    assert!(
        appends(&bench).is_empty(),
        "appended where the server files"
    );
    assert!(
        !wire.counts().sent.contains_key("APPEND"),
        "{:?}",
        wire.counts()
    );
    running.stop().await;
}

/// A plain server that files its own copy a little late: not yet in Sent
/// when searched for before the APPEND, there by the count after it. Two
/// copies, once, the extra one left there; the account `ServerSaves` from
/// then on, a copy still owed then looked for instead (SYNC-11).
#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn plain_sync_11_a_server_filing_late_shows_two_copies_once_then_none_is_appended() {
    let sandbox = Sandbox::new();
    let bench = plain_bench(&sandbox);
    let smtp = plain_responder();
    // The server's copy lands while our APPEND waits on its way.
    bench.proxy.hold("APPEND", "");
    let storage = Arc::new(StoreThread::spawn(bench.open()));
    let (post, wire) = (Post::default(), Wire::default());
    let plain = Filed::OnAPlainServer;
    let first = envoyer_on(&*storage, plain, ADA, &[BOB], &[], "Premier").await;
    let running = run(
        &bench,
        storage.clone(),
        Signer {
            id: &account(),
            address: ADA,
            sign_in: password(&account()),
        },
        plain_server_of(&smtp),
        &post,
        &wire,
        fast(),
    );
    let held = tokio::task::block_in_place(|| bench.proxy.held());
    assert_eq!(held.verb, "APPEND");
    assert!(
        sent_uids(&bench, &first.message_id).is_empty(),
        "filed before the search"
    );
    bench.dovecot.seed("Sent", &first.bytes);
    // Written while the copy is appended: owed, then looked for.
    let second = envoyer_on(&*storage, plain, ADA, &[BOB], &[], "Second").await;
    bench.proxy.release();
    until(&*storage, first.entry, OutboxState::Sent, PATIENCE).await;
    assert_eq!(
        sent_uids(&bench, &first.message_id).len(),
        2,
        "ours and the server's"
    );
    assert_eq!(
        in_order(&bench.proxy.commands(), &first.message_id),
        ["search", "append", "search"]
    );
    let limits = storage.run(|s| s.server_limits()).await.unwrap().unwrap();
    assert_eq!(limits.sent_copy, Some(SentCopyBy::Server));
    assert_eq!(
        entry_of(&*storage, first.entry).await.sent_copy,
        SentCopy::Appended
    );
    assert_eq!(
        entry_of(&*storage, second.entry).await.sent_copy,
        SentCopy::ServerSaves
    );
    assert_eq!(appends(&bench).len(), 1);
    running.stop().await;
}

/// Where the account appends its own copy, a cut after the final dot
/// cannot be looked for: `unknown` asks the user at once, nothing is sent
/// again nor appended; Renvoyer sends the same bytes once, then the copy
/// (SYNC-20).
#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn plain_sync_20_a_cut_after_the_dot_asks_at_once_and_nothing_goes_by_itself() {
    let sandbox = Sandbox::new();
    let bench = plain_bench(&sandbox);
    let smtp = plain_responder();
    smtp.script(Step::Dot, Act::CutKept);
    let storage = Arc::new(StoreThread::spawn(bench.open()));
    let (post, wire) = (Post::default(), Wire::default());
    let sent = envoyer_on(
        &*storage,
        Filed::OnAPlainServer,
        ADA,
        &[BOB],
        &[],
        "Incertain",
    )
    .await;
    let running = run(
        &bench,
        storage.clone(),
        Signer {
            id: &account(),
            address: ADA,
            sign_in: password(&account()),
        },
        plain_server_of(&smtp),
        &post,
        &wire,
        fast(),
    );
    until(&*storage, sent.entry, OutboxState::Unknown, PATIENCE).await;
    // Longer than a Gmail entry takes to be `not_found`: still asking.
    tokio::time::sleep(fast().check_for + fast().check_every * 2).await;
    assert_eq!(state_of(&*storage, sent.entry).await, OutboxState::Unknown);
    assert_eq!(mails(&smtp).len(), 1, "sent again by itself");
    assert!(
        appends(&bench).is_empty(),
        "a copy of what may not have left"
    );
    assert!(
        !bench
            .proxy
            .commands()
            .iter()
            .any(|c| c.line.contains(&sent.message_id)),
        "looked for where nothing can tell"
    );

    // Renvoyer: the same entry, back to `queued`.
    let entry = sent.entry;
    storage
        .run(move |s| s.outbox_move(entry, OutboxState::Queued, None))
        .await
        .unwrap()
        .unwrap();
    post.ring();
    until(&*storage, sent.entry, OutboxState::Sent, PATIENCE).await;
    let got = received(&smtp, &sent.message_id);
    assert_eq!(got.len(), 2, "{got:#?}");
    assert_eq!(got[0].bytes, got[1].bytes, "Renvoyer sends the same bytes");
    assert_eq!(got[1].fate, Fate::Accepted);
    assert_eq!(sent_uids(&bench, &sent.message_id).len(), 1);
    running.stop().await;
}

/// A server that answers without what sending needs (opening.md section
/// 3.2): no `STARTTLS` on 587, or no `AUTH PLAIN` once TLS is up. Nothing
/// is written after `EHLO`, the entry waits `queued`, and the account's
/// trouble says why, for as long as the server says the same; once it
/// offers them again, the entry goes, once, and the trouble is gone.
#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn plain_a_server_without_tls_or_plain_is_said_and_nothing_goes() {
    let sandbox = Sandbox::new();
    let bench = plain_bench(&sandbox);
    let storage = Arc::new(StoreThread::spawn(bench.open()));
    let (post, wire) = (Post::default(), Wire::default());
    let sent = envoyer_on(
        &*storage,
        Filed::OnAPlainServer,
        ADA,
        &[BOB],
        &[],
        "Sans TLS",
    )
    .await;
    let told = |trouble| move |now: &Option<SendTrouble>| *now == Some(trouble);
    let in_clear = |offers: &str| {
        Act::Answer(format!(
            "250-owl-bench at your service\r\n250-SIZE 35882577\r\n250 {offers}"
        ))
    };

    // No STARTTLS, each time: said, nothing after EHLO.
    let smtp = plain_responder();
    for _ in 0..100 {
        smtp.script(Step::Ehlo, in_clear("AUTH PLAIN"));
    }
    let mut running = run(
        &bench,
        storage.clone(),
        Signer {
            id: &account(),
            address: ADA,
            sign_in: password(&account()),
        },
        plain_server_of(&smtp),
        &post,
        &wire,
        fast(),
    );
    tokio::time::timeout(PATIENCE, running.trouble.wait_for(told(SendTrouble::NoTls)))
        .await
        .expect("no TLS, said")
        .unwrap();
    assert_eq!(state_of(&*storage, sent.entry).await, OutboxState::Queued);
    let lines = smtp.lines();
    assert!(
        lines.iter().all(|l| l.line == "EHLO [127.0.0.1]"),
        "{lines:?}"
    );
    running.stop().await;

    // STARTTLS, but no PLAIN once TLS is up, a few times: said, never an
    // AUTH; then offered again, the entry goes once, the trouble gone.
    let smtp = plain_responder();
    for _ in 0..4 {
        smtp.script(Step::Ehlo, in_clear("STARTTLS"));
        smtp.script(Step::Ehlo, in_clear("AUTH XOAUTH2"));
    }
    let mut running = run(
        &bench,
        storage.clone(),
        Signer {
            id: &account(),
            address: ADA,
            sign_in: password(&account()),
        },
        plain_server_of(&smtp),
        &post,
        &wire,
        fast(),
    );
    tokio::time::timeout(
        PATIENCE,
        running.trouble.wait_for(told(SendTrouble::NoPlain)),
    )
    .await
    .expect("no PLAIN, said")
    .unwrap();
    until(&*storage, sent.entry, OutboxState::Sent, PATIENCE).await;
    tokio::time::timeout(PATIENCE, running.trouble.wait_for(Option::is_none))
        .await
        .expect("the trouble gone once a session signed in")
        .unwrap();
    let auths = smtp
        .lines()
        .into_iter()
        .filter(|l| l.line.starts_with("AUTH"))
        .count();
    assert_eq!(auths, 1, "an AUTH only where PLAIN was offered");
    assert_eq!(received(&smtp, &sent.message_id).len(), 1);
    assert!(wire.counts().refused.is_empty(), "{:?}", wire.counts());
    running.stop().await;
}

/// A plain send killed after each of its steps (queued, submitting,
/// accepted, its copy appending, sent): started again, one submission and
/// one copy in Sent, with its Bcc. Killed right after `submitting`, it is
/// `unknown` and asks at once; Renvoyer sends it, once (SYNC-20).
#[test]
fn plain_s30_a_kill_after_each_step_of_a_send_ends_with_one_submission_and_one_copy() {
    let sandbox = Sandbox::new();
    let bench = plain_bench(&sandbox);
    let smtp = plain_responder();
    let certificate = sandbox.root().join("smtp.der");
    std::fs::write(&certificate, smtp.certificate_der()).unwrap();
    let runtime = tokio::runtime::Builder::new_multi_thread()
        .worker_threads(2)
        .enable_all()
        .build()
        .unwrap();
    for kill in 1..=5u64 {
        let sent = runtime.block_on(async {
            let storage = StoreThread::spawn(bench.open());
            let subject = format!("Tué au pas {kill}");
            let plain = Filed::OnAPlainServer;
            envoyer_on(&storage, plain, ADA, &[BOB], &[CAROL], &subject).await
        });
        let mut command = std::process::Command::new(std::env::current_exe().unwrap());
        command
            .args(["outbox::child", "--exact", "--ignored", "--nocapture"])
            .env_clear()
            .envs(sandbox.vars())
            .env("OWL_POST_STORE", &bench.store)
            .env("OWL_POST_IMAP", bench.proxy.addr().to_string())
            .env("OWL_POST_SMTP", smtp.port().to_string())
            .env("OWL_POST_STARTTLS", "1")
            .env("OWL_POST_CERT", &certificate)
            .env("OWL_POST_CLOCK", &bench.clock)
            .env("OWL_POST_KILL", kill.to_string())
            .stdout(std::process::Stdio::piped())
            .stderr(std::process::Stdio::null());
        let mut child = Helper::spawn("outbox", command);
        let status = child.child().wait().unwrap();
        assert!(!status.success(), "step {kill}: the sender was not killed");

        runtime.block_on(async {
            let storage = Arc::new(StoreThread::spawn(bench.open()));
            let post = Post::default();
            let running = run(
                &bench,
                storage.clone(),
                Signer {
                    id: &account(),
                    address: ADA,
                    sign_in: password(&account()),
                },
                plain_server_of(&smtp),
                &post,
                &Wire::default(),
                fast(),
            );
            if kill == 2 {
                // `submitting`, nothing given: uncertain, asked at once.
                until(&*storage, sent.entry, OutboxState::Unknown, PATIENCE).await;
                assert!(received(&smtp, &sent.message_id).is_empty());
                let entry = sent.entry;
                storage
                    .run(move |s| s.outbox_move(entry, OutboxState::Queued, None))
                    .await
                    .unwrap()
                    .unwrap();
                post.ring();
            }
            until(&*storage, sent.entry, OutboxState::Sent, PATIENCE).await;
            running.stop().await;
        });
        let got = received(&smtp, &sent.message_id);
        assert_eq!(got.len(), 1, "step {kill}: {got:#?}");
        assert!(got[0].kept());
        let copies = sent_uids(&bench, &sent.message_id);
        assert_eq!(copies.len(), 1, "step {kill}: copies in Sent");
        assert_eq!(
            bench.dovecot.header("Sent", copies[0], "Bcc"),
            format!("<{CAROL}>"),
            "step {kill}"
        );
    }
    assert_eq!(appends(&bench).len(), 5, "{:?}", appends(&bench));
    runtime.block_on(eventually(PATIENCE, "the responder settles", || {
        smtp.messages().len() == 5
    }));
}
