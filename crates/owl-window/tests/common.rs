//! What the window's tests share: a sandbox with the mockup's world (its
//! configuration, its stores seeded as the copy writes them), the
//! background process from `cargo programs`' build, and the window's link
//! run in the test's own runtime, against the sandbox only.

use std::collections::VecDeque;
use std::fs::{self, File};
use std::future::Future;
use std::num::NonZeroU32;
use std::path::{Path, PathBuf};
use std::process::Stdio;
use std::sync::{Arc, Mutex};
use std::time::{Duration, Instant};

use iced::Task;
use iced::futures::StreamExt;
use iced::futures::channel::mpsc;
use owl_bench::{Helper, PrivateBus, Proxy, Sandbox};
use owl_config::{Colour, Paths, Presence, Provider, SignInMethod};
use owl_link::{
    AccountRequest, AccountRights, AccountSettings, AccountStatus, AccountsAnswer, BudgetStatus,
    CopyStatus, DraftRequest, Event, GestureRequest, Hello, Peer, Phase, Problem, ReadingRequest,
    Request, StatusAnswer, StoreAt, SyncState, SyncStatus, WindowRequest,
};
use owl_store::{EntryKind, Fetch, NewMessage, Options, Store};
use owl_types::{
    AccountId, AgentsDo, AgentsRead, ConversationId, GmMsgId, LocalId, Uid, UidValidity,
};
use owl_window::clock::Clock;
use owl_window::desktop::Desktop;
use owl_window::link::{self, Daemon, LinkEvent, Setup};
use owl_window::sheets::add::{self, At};
use owl_window::theme::Scheme;
use owl_window::{Boot, Message, Window, fonts};
use owl_words::Lang;
use rustix::process::{Pid, Signal, kill_process};

/// How long the background process has to start, or anything to come.
pub const WAIT: Duration = Duration::from_secs(15);

pub fn id(name: &str) -> AccountId {
    AccountId::try_from(name.to_owned()).unwrap()
}

pub struct Bench {
    pub sandbox: Sandbox,
    pub paths: Paths,
    daemons: std::cell::Cell<u32>,
}

impl Bench {
    pub fn new() -> Bench {
        let sandbox = Sandbox::new();
        let paths = Paths::from_lookup(|name| sandbox.var(name)).unwrap();
        Bench {
            sandbox,
            paths,
            daemons: std::cell::Cell::new(0),
        }
    }

    /// The configuration as the background process wrote it; empty
    /// before it did.
    pub fn config(&self) -> String {
        fs::read_to_string(self.paths.config_file()).unwrap_or_default()
    }

    /// The world's configuration (the background process is its one
    /// writer; the test sets the scene before it runs).
    pub fn configure_world(&self) {
        let path = self.paths.config_file();
        fs::create_dir_all(path.parent().unwrap()).unwrap();
        fs::copy(owl_bench::fixture("world").join("config.toml"), &path).unwrap();
    }

    pub fn store_dir(&self, account: &str) -> PathBuf {
        self.paths.store_dir(&id(account))
    }

    /// The world's mail of `account` in its store, as the copy writes it,
    /// before any background process runs: inbox- in the inbox, sent- in
    /// Sent; read as the mockup shows them (what was sent or archived, and
    /// [`READ`]); in conversations by their References. Their local ids, in
    /// the files' order.
    pub fn seed_world(&self, account: &str, address: &str) -> Vec<LocalId> {
        self.seed_folder(account, address, &format!("world/{account}"), 1)
    }

    /// Travail's seeded mail marked important (triage.md, section 9): the
    /// failed CI run by the agent `secretaire`, its record done on the
    /// server; HR's reminder by the label alone, as the phone shows a mark
    /// this computer has no record of. `ids` as [`Bench::seed_world`]
    /// gave them.
    pub fn mark_world(&self, ids: &[LocalId]) {
        let at = |name: &str| {
            owl_bench::fixture_messages("world/travail")
                .iter()
                .position(|p| p.file_name().unwrap().to_string_lossy().starts_with(name))
                .map(|n| ids[n])
                .unwrap()
        };
        let secretaire = owl_store::Who {
            actor: owl_types::Actor::Agent(owl_types::AgentName::new("secretaire").unwrap()),
            origin: owl_types::Origin::Mcp,
        };
        let mark = owl_types::IMPORTANT_LABELS[0];
        self.done(
            &secretaire,
            &owl_types::Gesture::on_messages(
                owl_types::GestureKind::MarkImportant,
                vec![at("inbox-12-")],
            )
            .with_label(mark),
        );
        let db = rusqlite::Connection::open(self.store_dir("travail").join(owl_store::DATABASE))
            .unwrap();
        db.execute(
            "INSERT INTO labels (message, label) VALUES (?1, ?2)",
            rusqlite::params![at("inbox-09-").0, mark],
        )
        .unwrap();
    }

    /// Léo's world mail as its school's plain server keeps it, in INBOX,
    /// without Gmail's ids; Lumio's automated code, not written to Léo
    /// directly, marked by the keyword `$Important` alone, as the phone or
    /// another client would leave it.
    pub fn seed_plain_leo(&self) {
        let mut store = self.writer("leo");
        store.set_apart_version(owl_sync::apart::version()).unwrap();
        for (n, path) in owl_bench::fixture_messages("world/leo")
            .into_iter()
            .enumerate()
        {
            let raw = fs::read(&path).unwrap();
            let uid = 1 + u32::try_from(n).unwrap();
            let mut message = in_all_mail(
                &raw,
                date_of(&raw),
                "leo.martin@lycee-jean-moulin.example",
                uid,
            );
            message.gm_msgid = None;
            message.gm_thrid = None;
            message.labels = Vec::new();
            message.locations = vec![Uid {
                mailbox: "INBOX".to_owned(),
                validity: UidValidity(NonZeroU32::new(3).unwrap()),
                uid: NonZeroU32::new(uid).unwrap(),
            }];
            if path.to_string_lossy().contains("lumio") {
                message.flags = vec![owl_types::IMPORTANT_KEYWORD.to_owned()];
            }
            store.put(&message).unwrap();
        }
        owl_sync::threads::thread_new(&mut store).unwrap();
    }

    /// `gesture` of `who`'s recorded in Travail's journal and done on the
    /// server, as the sender would leave it.
    pub fn done(&self, who: &owl_store::Who, gesture: &owl_types::Gesture) {
        static READ_ALL: owl_store::Audience = owl_store::Audience::User;
        let rights = owl_store::Rights {
            account: "Travail",
            agents_on: true,
            agents_do: AgentsDo::Tidy,
            agents_read: &READ_ALL,
        };
        let mut store = self.writer("travail");
        let record = store
            .record(
                who,
                gesture,
                &rights,
                &mut owl_store::Pace::new(),
                Instant::now(),
            )
            .unwrap()
            .id;
        let begun = store.begin(record).unwrap().unwrap();
        let done: Vec<owl_store::Outcome> = begun
            .targets
            .iter()
            .map(|t| owl_store::Outcome {
                message: t.message,
                result: owl_store::TargetResult::Done,
                sent_to: None,
                modseq: None,
            })
            .collect();
        store.settle(record, &done).unwrap().unwrap();
    }

    /// The mail of fixture `folder` in `account`'s store as
    /// [`Bench::seed_world`] puts it, from UID `first` on: Travail's older
    /// mail with its client (S22) is `world/travail-vauquois`.
    pub fn seed_folder(
        &self,
        account: &str,
        address: &str,
        folder: &str,
        first: u32,
    ) -> Vec<LocalId> {
        let mut store = self.writer(account);
        store.set_apart_version(owl_sync::apart::version()).unwrap();
        let mut ids = Vec::new();
        for (n, path) in owl_bench::fixture_messages(folder).into_iter().enumerate() {
            let raw = fs::read(&path).unwrap();
            let name = path.file_name().unwrap().to_string_lossy().into_owned();
            let uid = first + u32::try_from(n).unwrap();
            ids.push(put_mail(&mut store, address, &raw, uid, &name));
        }
        owl_sync::threads::thread_new(&mut store).unwrap();
        ids
    }

    /// The world for search: its configuration; Travail with its client's
    /// older mail (S22) and its quote's PDF read; Perso with its 2023
    /// report's PDF read.
    pub fn seed_search_world(&self) {
        const TRAVAIL: &str = "alex.martin@ondine.example";
        self.configure_world();
        self.seed_world("travail", TRAVAIL);
        let older = self.seed_folder("travail", TRAVAIL, "world/travail-vauquois", 100);
        self.give_text(
            "travail",
            older[3],
            "Devis 2016-031\nApplication de gestion des stocks\nInventaire en temps reel",
        );
        let perso = self.seed_world("perso", "alex.martin@example.com");
        self.give_text(
            "perso",
            perso[0],
            "Rapport de visite\nDiagnostic de performance energetique\nClasse energie D",
        );
    }

    /// `message`'s first attachment's text, as the background process's
    /// extractor writes it.
    pub fn give_text(&self, account: &str, message: LocalId, text: &str) {
        let mut store = self.writer(account);
        let (attachment, _) = store.attachments_of(message).unwrap().remove(0);
        store
            .set_attachment_text(
                attachment,
                owl_store::TextStatus::Text,
                Some(text),
                owl_store::Apart::default(),
            )
            .unwrap();
    }

    /// The reader's fixtures (owl-bench's `reader/`) in `account`'s store
    /// beside the world's, as the copy writes them; `headers_only` names
    /// those stored by their header only. Their ids by file name.
    pub fn seed_reader(
        &self,
        account: &str,
        address: &str,
        headers_only: &[&str],
    ) -> Vec<(String, LocalId)> {
        let mut store = self.writer(account);
        let mut ids = Vec::new();
        let files = owl_bench::fixture_messages("reader")
            .into_iter()
            .chain(owl_bench::fixture_messages("world/perso"));
        for (n, path) in files.enumerate() {
            let raw = fs::read(&path).unwrap();
            let name = path.file_name().unwrap().to_string_lossy().into_owned();
            // The phishing mail only, of Perso's.
            if path.parent().is_some_and(|p| p.ends_with("perso")) && !name.contains("colibri") {
                continue;
            }
            let uid = 1000 + u32::try_from(n).unwrap();
            let id = if headers_only.contains(&name.as_str()) {
                put_headers_only(&mut store, address, &raw, uid)
            } else {
                put_mail(&mut store, address, &raw, uid, &name)
            };
            ids.push((name, id));
        }
        owl_sync::threads::thread_new(&mut store).unwrap();
        ids
    }

    /// `account`'s store's database, for what a test sets that no
    /// request of the window's makes: a return's marks, a time set aside
    /// long past.
    pub fn sql(&self, account: &str) -> rusqlite::Connection {
        rusqlite::Connection::open(self.store_dir(account).join(owl_store::DATABASE)).unwrap()
    }

    /// `account`'s store knows the mailbox `name`, with its special use
    /// (`\Trash`, `\Junk`).
    pub fn mailbox(&self, account: &str, name: &str, special_use: &str) {
        self.sql(account)
            .execute(
                "INSERT OR IGNORE INTO mailboxes (name, special_use, uidvalidity) VALUES (?1, ?2, 9)",
                [name, special_use],
            )
            .unwrap();
    }

    /// `conversation` set aside until `due` under `label`, as a Plus tard
    /// sent and done leaves it: out of the inbox, labelled.
    pub fn set_aside(&self, account: &str, conversation: ConversationId, due: i64, label: &str) {
        let db = self.sql(account);
        let (gm, root) = identity(&db, conversation);
        db.execute(
            "INSERT INTO later (gm_thrid, root, due, label) VALUES (?1, ?2, ?3, ?4)",
            rusqlite::params![gm, root, due, label],
        )
        .unwrap();
        for message in members(&db, conversation) {
            db.execute(
                "DELETE FROM labels WHERE message = ?1 AND label = '\\Inbox'",
                [message],
            )
            .unwrap();
            db.execute(
                "INSERT OR IGNORE INTO labels (message, label) VALUES (?1, ?2)",
                rusqlite::params![message, label],
            )
            .unwrap();
        }
    }

    /// `conversation` back in the inbox at `at`, as the Plus tard clock or
    /// a catch-up marks it: due at `planned`, late, or put back elsewhere.
    pub fn mark_back(
        &self,
        account: &str,
        conversation: ConversationId,
        at: i64,
        planned: Option<i64>,
        late: bool,
        elsewhere: bool,
    ) {
        let db = self.sql(account);
        let (gm, root) = identity(&db, conversation);
        db.execute(
            "INSERT INTO conversation_marks (gm_thrid, root, back_at, back_planned, back_late,
                                             back_elsewhere)
             VALUES (?1, ?2, ?3, ?4, ?5, ?6)",
            rusqlite::params![gm, root, at, planned, late, elsewhere],
        )
        .unwrap();
    }

    /// `conversation` kept at the top of the inbox since `since`, as "Non
    /// lu" marks it (S14).
    pub fn mark_on_top(&self, account: &str, conversation: ConversationId, since: i64) {
        let db = self.sql(account);
        let (gm, root) = identity(&db, conversation);
        db.execute(
            "INSERT INTO conversation_marks (gm_thrid, root, on_top_since) VALUES (?1, ?2, ?3)",
            rusqlite::params![gm, root, since],
        )
        .unwrap();
    }

    /// `label` put on `messages` by `agent`'s gesture, sent and done: its
    /// record in the journal, the label on the messages.
    pub fn agent_label(&self, account: &str, agent: &str, messages: &[LocalId], label: &str) {
        let mut store = self.writer(account);
        let who = owl_store::Who {
            actor: owl_types::Actor::Agent(owl_types::AgentName::new(agent).unwrap()),
            origin: owl_types::Origin::Mcp,
        };
        static ALL: owl_store::Audience = owl_store::Audience::User;
        let rights = owl_store::Rights {
            account: "Travail",
            agents_on: true,
            agents_do: AgentsDo::Tidy,
            agents_read: &ALL,
        };
        let gesture =
            owl_types::Gesture::on_messages(owl_types::GestureKind::AddLabel, messages.to_vec())
                .with_label(label);
        let id = store
            .record(
                &who,
                &gesture,
                &rights,
                &mut owl_store::Pace::new(),
                Instant::now(),
            )
            .unwrap()
            .id;
        let begun = store.begin(id).unwrap().unwrap();
        let outcomes: Vec<owl_store::Outcome> = begun
            .targets
            .iter()
            .map(|t| owl_store::Outcome {
                message: t.message,
                result: owl_store::TargetResult::Done,
                sent_to: None,
                modseq: None,
            })
            .collect();
        store.settle(id, &outcomes).unwrap().unwrap();
        drop(store);
        let db = self.sql(account);
        for message in messages {
            db.execute(
                "INSERT OR IGNORE INTO labels (message, label) VALUES (?1, ?2)",
                rusqlite::params![message.0, label],
            )
            .unwrap();
        }
    }

    /// `account`'s store, as its writer: what a test seeds it with.
    pub fn writer(&self, account: &str) -> Store {
        Store::open(&self.store_dir(account), &id(account), Options::default())
            .unwrap_or_else(|e| panic!("the store does not open: {e}"))
    }

    /// The background process, started by the test, once its socket
    /// answers; stopped by its PID when dropped.
    pub async fn start_daemon(&mut self) -> Helper {
        self.start_daemon_with(&[]).await
    }

    /// The background process with `vars` on top of the sandbox's: the
    /// bench's bus, its IMAP server.
    /// The background process on `bus` (GNOME's accounts, the keyring),
    /// its IMAP through `proxy`.
    pub async fn start_daemon_on(&self, bus: &PrivateBus<'_>, proxy: &Proxy) -> Helper {
        let imap = proxy.addr().to_string();
        self.start_daemon_with(&[
            ("DBUS_SESSION_BUS_ADDRESS", bus.address()),
            ("OWL_TEST_IMAP", &imap),
        ])
        .await
    }

    pub async fn start_daemon_with(&self, vars: &[(&str, &str)]) -> Helper {
        self.daemons.set(self.daemons.get() + 1);
        let log = self
            .sandbox
            .root()
            .join(format!("daemon-{}.log", self.daemons.get()));
        let mut command = self.sandbox.ours("hocus-owl-daemon");
        command
            .envs(vars.iter().copied())
            .stdin(Stdio::null())
            .stdout(Stdio::null())
            .stderr(File::create(&log).unwrap());
        let mut daemon = Helper::spawn("hocus-owl-daemon", command);
        let deadline = Instant::now() + WAIT;
        while !answers(&self.paths.socket()).await {
            if let Some(status) = daemon.ended() {
                panic!(
                    "the daemon ended ({status}):\n{}",
                    fs::read_to_string(&log).unwrap_or_default()
                );
            }
            assert!(Instant::now() < deadline, "the daemon does not answer");
            tokio::time::sleep(Duration::from_millis(20)).await;
        }
        daemon
    }

    /// How the window starts the background process here: the sandbox's
    /// program and environment.
    pub fn daemon(&self) -> Daemon {
        Daemon {
            program: owl_bench::ours("hocus-owl-daemon"),
            env: Some(
                self.sandbox
                    .vars()
                    .into_iter()
                    .map(|(k, v)| (k.into(), v))
                    .collect(),
            ),
        }
    }

    pub fn setup(&self) -> Setup {
        Setup {
            socket: self.paths.socket(),
            daemon: self.daemon(),
            attempt: 0,
        }
    }
}

async fn answers(socket: &Path) -> bool {
    tokio::net::UnixStream::connect(socket).await.is_ok()
}

/// The world's mail the mockup shows read.
const READ: &[&str] = &[
    "inbox-01-lenoir.eml",
    "inbox-02-lenoir.eml",
    "inbox-03-vauquois.eml",
    "inbox-07-nimbus.eml",
    "inbox-09-rh.eml",
    "inbox-12-github.eml",
    "inbox-16-gitlab.eml",
];

/// The add sheet's step, while it is open.
pub fn add_at(window: &Window) -> Option<At> {
    window.sheets().add().map(add::Add::at)
}

/// `raw` stored as the copy would on `address`'s Gmail account, at `uid`
/// in All Mail; where and whether it is read by `name`, as the world's
/// files are named.
pub fn put_mail(store: &mut Store, address: &str, raw: &[u8], uid: u32, name: &str) -> LocalId {
    let mut message = in_all_mail(raw, date_of(raw), address, uid);
    message.labels = if name.starts_with("inbox-") {
        vec!["\\Inbox".to_owned()]
    } else if name.starts_with("sent-") {
        vec!["\\Sent".to_owned()]
    } else {
        Vec::new()
    };
    if !name.starts_with("inbox-") || READ.contains(&name) {
        message.flags = vec!["\\Seen".to_owned()];
    }
    store.put(&message).unwrap().id()
}

/// `raw` stored by its header only, as the copy's first phase leaves it.
pub fn put_headers_only(store: &mut Store, address: &str, raw: &[u8], uid: u32) -> LocalId {
    let end = raw
        .windows(4)
        .position(|w| w == b"\r\n\r\n")
        .map_or(raw.len(), |i| i + 4);
    let mut message = in_all_mail(&raw[..end], date_of(raw), address, uid);
    message.content = owl_store::Content::Headers {
        size: raw.len() as u64,
    };
    message.fetch = None;
    message.visible_text.clear();
    message.attachments.clear();
    message.hidden_chars = 0;
    message.damage.clear();
    message.labels = vec!["\\Inbox".to_owned()];
    store.put(&message).unwrap().id()
}

/// `raw` as the copy makes it of `address`'s Gmail account, fetched at
/// `uid` in All Mail.
fn in_all_mail<'r>(raw: &'r [u8], date: i64, address: &str, uid: u32) -> NewMessage<'r> {
    let mail_for = owl_facts::Account {
        address: address.to_owned(),
        server: owl_facts::Server::Gmail,
    };
    let fetch = Fetch {
        mailbox: "[Gmail]/All Mail".to_owned(),
        uidvalidity: 7,
        uid,
        day: "2026-11-26".to_owned(),
    };
    let mut message = owl_sync::whole(raw, date, fetch, &mail_for);
    message.gm_msgid = Some(GmMsgId(1_800_000_000_000_000_000 + u64::from(uid)));
    message.locations = vec![Uid {
        mailbox: "[Gmail]/All Mail".to_owned(),
        validity: UidValidity(NonZeroU32::new(7).unwrap()),
        uid: NonZeroU32::new(uid).unwrap(),
    }];
    message
}

/// A conversation's stable identity as the store keeps it: Gmail's
/// conversation id, else its first message's Message-ID.
fn identity(
    db: &rusqlite::Connection,
    conversation: ConversationId,
) -> (Option<i64>, Option<String>) {
    let gm: Option<i64> = members(db, conversation).into_iter().find_map(|m| {
        db.query_row("SELECT gm_thrid FROM messages WHERE id = ?1", [m], |r| {
            r.get(0)
        })
        .unwrap()
    });
    match gm {
        Some(gm) => (Some(gm), None),
        None => {
            let root = db
                .query_row(
                    "SELECT message_id FROM messages WHERE coalesce(thread, -id) = ?1
                     AND message_id IS NOT NULL ORDER BY internal_date, id LIMIT 1",
                    [conversation.key()],
                    |r| r.get(0),
                )
                .unwrap();
            (None, Some(root))
        }
    }
}

/// A conversation's messages.
fn members(db: &rusqlite::Connection, conversation: ConversationId) -> Vec<i64> {
    db.prepare("SELECT id FROM messages WHERE coalesce(thread, -id) = ?1")
        .unwrap()
        .query_map([conversation.key()], |r| r.get(0))
        .unwrap()
        .collect::<Result<_, _>>()
        .unwrap()
}

/// Runs `task` to its end in the test's runtime: each message it gives
/// goes to `update`, and the task that gives is run in turn. What only
/// iced's runtime does (scrolling, focus) is left out.
pub async fn drive<M: Send + 'static>(task: Task<M>, mut update: impl FnMut(M) -> Task<M>) {
    let mut queue = VecDeque::from([task]);
    while let Some(task) = queue.pop_front() {
        let Some(mut actions) = iced_runtime::task::into_stream(task) else {
            continue;
        };
        while let Some(action) = actions.next().await {
            if let iced_runtime::Action::Output(message) = action {
                queue.push_back(update(message));
            }
        }
    }
}

/// How the world's window starts on `account`, at the mockup's now.
pub fn world_boot(bench: &Bench, account: &str, lang: Lang, desktop: Desktop) -> Boot {
    Boot {
        lang,
        paths: bench.paths.clone(),
        daemon: Daemon {
            program: "/nonexistent/hocus-owl-daemon".into(),
            env: Some(Vec::new()),
        },
        account: Some(id(account)),
        conversation: None,
        activation_token: None,
        session_bus: None,
        clock: Clock::mockup(),
        restart: Default::default(),
        desktop,
    }
}

/// The window on the world's Travail, its store seeded in `bench`, opened
/// and its inbox read: the mockup's now, Travail up to date.
pub async fn travail_window(bench: &Bench, lang: Lang, scheme: Scheme) -> Window {
    world_window(bench, lang, scheme, Desktop::none()).await
}

/// The same, what it opens outside asked of `desktop`.
pub async fn world_window(bench: &Bench, lang: Lang, scheme: Scheme, desktop: Desktop) -> Window {
    world_window_at(bench, lang, scheme, desktop, Clock::mockup()).await
}

/// The same, at `clock`'s time.
pub async fn world_window_at(
    bench: &Bench,
    lang: Lang,
    scheme: Scheme,
    desktop: Desktop,
    clock: Clock,
) -> Window {
    let boot = Boot {
        clock,
        ..world_boot(bench, "travail", lang, desktop)
    };
    let (mut window, _) = Window::new(boot);
    let _ = window.update(Message::Scheme(scheme));
    let opened = window.update(Message::Link(LinkEvent::Event(Box::new(accounts(
        "#8FB3FF",
    )))));
    let _ = window.update(Message::Link(LinkEvent::Event(Box::new(Event::Sync {
        account: id("travail"),
        sync: Box::new(up_to_date()),
    }))));
    run(&mut window, opened).await;
    window
}

/// `task` run against `window`.
pub async fn run(window: &mut Window, task: Task<Message>) {
    drive(task, |message| window.update(message)).await;
}

/// `message` given to `window`, and what it asks run.
pub async fn update(window: &mut Window, message: Message) {
    let task = window.update(message);
    run(window, task).await;
}

/// The list's conversations, newest first.
pub fn conversations(window: &Window) -> Vec<ConversationId> {
    window
        .list()
        .listing()
        .entries
        .iter()
        .filter_map(|e| match e.kind {
            EntryKind::Conversation { id, .. } => Some(id),
            EntryKind::Fold(_) => None,
        })
        .collect()
}

/// The internal date the copy would take: the `Date` field's.
fn date_of(raw: &[u8]) -> i64 {
    let text = String::from_utf8_lossy(raw);
    let date = text
        .lines()
        .find_map(|line| line.strip_prefix("Date: "))
        .expect("a fixture has a Date");
    chrono::DateTime::parse_from_rfc2822(date.trim())
        .expect("a fixture's Date reads")
        .timestamp()
}

/// The window's link, run in the test's runtime: its events in order.
pub struct Linked {
    events: mpsc::Receiver<LinkEvent>,
    task: tokio::task::JoinHandle<()>,
}

impl Linked {
    pub fn start(setup: Setup) -> Linked {
        let (tx, events) = mpsc::channel(64);
        let task = tokio::spawn(link::run(setup, tx));
        Linked { events, task }
    }

    /// The next event, within [`WAIT`].
    pub async fn next(&mut self) -> LinkEvent {
        tokio::time::timeout(WAIT, self.events.next())
            .await
            .expect("no link event in time")
            .expect("the link ended")
    }

    /// The next event, when it comes; none once the link ended.
    pub async fn recv(&mut self) -> Option<LinkEvent> {
        self.events.next().await
    }

    /// Events skipped until one `want` takes, within [`WAIT`].
    pub async fn until<T>(&mut self, mut want: impl FnMut(&LinkEvent) -> Option<T>) -> T {
        let deadline = tokio::time::Instant::now() + WAIT;
        loop {
            let event = tokio::time::timeout_at(deadline, self.events.next())
                .await
                .expect("not the event awaited, in time")
                .expect("the link ended");
            if let Some(found) = want(&event) {
                return found;
            }
        }
    }
}

impl Drop for Linked {
    fn drop(&mut self) {
        self.task.abort();
    }
}

/// A background process the window started: stopped by its PID when
/// dropped, as the test would not otherwise.
pub struct Started(pub u32);

impl Started {
    /// Stopped by its PID, and waited for by the window that started it:
    /// gone from `/proc`, no zombie (#232).
    pub async fn stop(self) {
        let pid = self.0;
        if let Some(raw) = Pid::from_raw(pid as i32) {
            let _ = kill_process(raw, Signal::TERM);
        }
        std::mem::forget(self);
        assert!(
            owl_bench::reaped(pid).await,
            "the background process stays a zombie"
        );
    }
}

impl Drop for Started {
    fn drop(&mut self) {
        let Some(pid) = Pid::from_raw(self.0 as i32) else {
            return;
        };
        let _ = kill_process(pid, Signal::TERM);
        let deadline = Instant::now() + Duration::from_secs(5);
        // Not waited for here (the window does): gone once a zombie.
        while Instant::now() < deadline {
            if !owl_bench::alive(self.0) {
                return;
            }
            std::thread::sleep(Duration::from_millis(20));
        }
        let _ = kill_process(pid, Signal::KILL);
    }
}

/// The world's accounts as the background process sends them, Travail in
/// `colour`.
pub fn accounts(colour: &str) -> Event {
    let account = |name: &str, address: &str, colour: &str| AccountRights {
        id: id(&name.to_lowercase().replace('é', "e")),
        name: name.to_owned(),
        agents_read: AgentsRead::Nothing,
        agents_do: AgentsDo::Read,
        closed: false,
        messages: None,
        copy: None,
        settings: Some(AccountSettings {
            addresses: Vec::new(),
            address: address.to_owned(),
            display_name: String::new(),
            signature: String::new(),
            colour: Colour::try_from(colour.to_owned()).unwrap(),
            presence: Presence::Notify,
            provider: Provider::Gmail,
            sign_in: SignInMethod::Goa,
            server: None,
            smtp: String::new(),
            smtp_tls: owl_config::SmtpTls::ByPort,
            user: String::new(),
            kept: false,
            set_apart_secrets: true,
            set_apart_confidential: true,
            set_apart_senders: Vec::new(),
            images_from: Vec::new(),
            archive_folder: String::new(),
        }),
    };
    Event::Accounts(AccountsAnswer {
        agents_on: true,
        appearance: None,
        spelling: Vec::new(),
        accounts: vec![
            AccountRights {
                agents_read: AgentsRead::AllButSetApart,
                ..account("Travail", "alex.martin@ondine.example", colour)
            },
            account("Perso", "alex.martin@example.com", "#E07AB5"),
            leo(account(
                "Léo",
                "leo.martin@lycee-jean-moulin.example",
                "#3FB8AF",
            )),
        ],
    })
}

/// Léo as the world has it: on demand, on its school's IMAP server, with
/// an app password.
fn leo(mut account: AccountRights) -> AccountRights {
    if let Some(settings) = account.settings.as_mut() {
        settings.presence = Presence::OnDemand;
        settings.provider = Provider::Imap;
        settings.sign_in = SignInMethod::AppPassword;
        settings.server = Some("imap.lycee-jean-moulin.example:993".to_owned());
        settings.smtp = "smtp.lycee-jean-moulin.example:587".to_owned();
    }
    account
}

/// The world's accounts, `edit` applied to them.
pub fn accounts_with(edit: impl FnOnce(&mut Vec<AccountRights>)) -> Event {
    let Event::Accounts(mut answer) = accounts("#8FB3FF") else {
        unreachable!("accounts() gives accounts");
    };
    edit(&mut answer.accounts);
    Event::Accounts(answer)
}

/// A background process of the test's own, on the sandbox's socket: it
/// welcomes the window with the world's accounts and their states, and
/// keeps every request asked.
pub struct FakeDaemon {
    asked: Arc<Mutex<Vec<Request>>>,
    drafts: Drafts,
    task: tokio::task::JoinHandle<()>,
}

/// What the fake keeps of the composer's requests: each with when it came,
/// and the draft `draft_open` answers.
#[derive(Clone, Default)]
pub struct Drafts {
    asked: Arc<Mutex<Vec<(Instant, Request)>>>,
    open: Arc<Mutex<Option<owl_link::DraftAnswer>>>,
}

/// When the fake says a draft was saved: 8:53 in Paris, the mockup's day.
pub const SAVED_AT: &str = "2026-11-26T07:53:00Z";

/// The draft the fake opens when the test set none: new, empty, from
/// Travail.
pub fn new_draft(mode: owl_types::DraftMode) -> owl_link::DraftAnswer {
    owl_link::DraftAnswer {
        draft: 1,
        created: true,
        mode,
        state: owl_types::DraftState::Open,
        from: owl_link::Person {
            name: Some("Alex Martin".to_owned()),
            address: "alex.martin@ondine.example".to_owned(),
        },
        fields: owl_link::DraftFieldsLine::default(),
        attachments: Vec::new(),
        conversation: None,
        answered: None,
        saved_at: "2026-11-26T07:52:00Z".to_owned(),
        left_out: Vec::new(),
        why: Vec::new(),
        signature: String::new(),
        received: None,
    }
}

/// The draft a `mailto:` link opens on `account`, as the background
/// process reads it (owl-compose's rule): from the account's address, its
/// draft numbered after the requests asked.
fn from_link(account: &AccountId, link: &str, n: usize) -> Result<owl_link::DraftAnswer, Problem> {
    let read = owl_compose::mailto(link)
        .map_err(|_| Problem::new("bad_mailto", "This mailto: link does not decode."))?;
    let address = match account.as_str() {
        "perso" => "alex.martin@example.com",
        _ => "alex.martin@ondine.example",
    };
    let people = |list: Vec<owl_compose::Mailbox>| {
        list.into_iter()
            .map(|m| owl_link::Person {
                name: m.name,
                address: m.address,
            })
            .collect()
    };
    Ok(owl_link::DraftAnswer {
        draft: 100 + n as i64,
        from: owl_link::Person {
            name: Some("Alex Martin".to_owned()),
            address: address.to_owned(),
        },
        fields: owl_link::DraftFieldsLine {
            to: people(read.to),
            cc: people(read.cc),
            bcc: Vec::new(),
            subject: read.subject,
            text: read.body,
            signed: false,
            formats: Some("[]".to_owned()),
        },
        left_out: read.left_out,
        ..new_draft(owl_types::DraftMode::New)
    })
}

struct Fake {
    stores: Vec<StoreAt>,
    accounts: Event,
    states: Vec<(AccountId, SyncStatus)>,
    asked: Arc<Mutex<Vec<Request>>>,
    /// The gestures it recorded, newest last: its journal's ids, kinds
    /// and conversations; Annuler takes the last.
    journal: Mutex<Vec<(i64, owl_types::GestureKind, u64)>>,
    drafts: Drafts,
}

/// The name each of Travail's addresses sends with (S43).
pub fn alias_name(address: &str) -> &'static str {
    match address {
        "contact@ondine.example" => "Ondine, studio web",
        "factures@ondine.example" => "Ondine, facturation",
        _ => "Alex Martin",
    }
}

/// Travail's aliases, as S43 lists them: two offered, one not.
pub fn with_aliases(accounts: &mut [AccountRights]) {
    use owl_config::{AddressState, SendAddress};
    if let Some(settings) = accounts[0].settings.as_mut() {
        settings.display_name = "Alex Martin".to_owned();
        settings.addresses = [
            "contact@ondine.example",
            "factures@ondine.example",
            "projets@ondine.example",
        ]
        .into_iter()
        .map(|address| SendAddress {
            address: address.to_owned(),
            name: alias_name(address).to_owned(),
            signature: String::new(),
            default: false,
            state: if address.starts_with("projets") {
                AddressState::Checking
            } else {
                AddressState::Offered
            },
        })
        .collect();
    }
}

/// The fake's answer to a composer's request; `None` for another.
fn draft_answer(drafts: &Drafts, request: &Request) -> Option<Result<serde_json::Value, Problem>> {
    let saved = |draft: &owl_types::DraftId, state: &str| serde_json::json!({ "draft": draft.0, "state": state, "saved_at": SAVED_AT });
    let answer = match request {
        Request::Draft(DraftRequest::DraftOpen {
            account,
            mailto: Some(link),
            ..
        }) => {
            let n = drafts.asked.lock().unwrap().len();
            drafts
                .asked
                .lock()
                .unwrap()
                .push((Instant::now(), request.clone()));
            return Some(from_link(account, link, n).map(|a| serde_json::to_value(a).unwrap()));
        }
        Request::Draft(DraftRequest::DraftOpen {
            mode, conversation, ..
        }) => {
            let mut answer = drafts
                .open
                .lock()
                .unwrap()
                .clone()
                .unwrap_or_else(|| new_draft(*mode));
            answer.mode = *mode;
            answer.conversation = answer.conversation.or(*conversation);
            serde_json::to_value(answer).unwrap()
        }
        // De changed (richer-writing.md section 3.2): the draft open, from
        // that address, its signature a line of its own.
        Request::Draft(DraftRequest::DraftFrom { from, .. }) => {
            drafts
                .asked
                .lock()
                .unwrap()
                .push((Instant::now(), request.clone()));
            let mut answer = drafts
                .open
                .lock()
                .unwrap()
                .clone()
                .unwrap_or_else(|| new_draft(owl_types::DraftMode::New));
            answer.from = owl_link::Person {
                name: Some(alias_name(from).to_owned()),
                address: from.clone(),
            };
            answer.signature = format!("{}\nOndine, studio web", alias_name(from));
            answer.fields.signed = true;
            serde_json::to_value(answer).unwrap()
        }
        Request::Draft(DraftRequest::DraftSave { draft, .. })
        | Request::Draft(DraftRequest::DraftDetach { draft, .. }) => saved(draft, "open"),
        Request::Draft(DraftRequest::DraftClose { draft, .. }) => saved(draft, "closed"),
        Request::Draft(DraftRequest::DraftAttach { path, .. }) => {
            let n = drafts.asked.lock().unwrap().len();
            serde_json::json!({
                "id": n,
                "name": path.file_name().unwrap().to_string_lossy(),
                "type": "application/pdf",
                "size": fs::metadata(path).map(|m| m.len()).unwrap_or(0),
            })
        }
        Request::Draft(DraftRequest::DraftDiscard { .. }) => serde_json::json!({ "journal": 77 }),
        Request::Draft(DraftRequest::Send { .. }) => {
            serde_json::json!({ "entry": 5, "state": "held", "hold_ms": 10_000 })
        }
        Request::Draft(DraftRequest::Outbox { entry, action, .. }) => {
            let state = match action {
                owl_link::OutboxAction::Resend => "queued",
                _ => "cancelled",
            };
            serde_json::json!({ "entry": entry.0, "state": state })
        }
        _ => return None,
    };
    drafts
        .asked
        .lock()
        .unwrap()
        .push((Instant::now(), request.clone()));
    Some(Ok(answer))
}

/// The record a fake's Annuler answers when it recorded nothing itself:
/// an agent's, as a test tells the window of it.
pub const AGENT_RECORD: i64 = 999;

impl owl_link::Handler for Fake {
    fn welcome(
        &self,
        _hello: &Hello,
    ) -> impl Future<Output = Result<Vec<StoreAt>, Problem>> + Send {
        let stores = self.stores.clone();
        async move { Ok(stores) }
    }

    fn request(
        &self,
        _peer: &Peer,
        request: Request,
    ) -> impl Future<Output = Result<serde_json::Value, Problem>> + Send {
        self.asked.lock().unwrap().push(request.clone());
        if let Some(answer) = draft_answer(&self.drafts, &request) {
            return std::future::ready(answer);
        }
        let Event::Accounts(accounts) = &self.accounts else {
            unreachable!("the fake's accounts are accounts");
        };
        let answer = match request {
            Request::Reading(ReadingRequest::Accounts) => serde_json::to_value(accounts),
            Request::Window(WindowRequest::Status) => serde_json::to_value(StatusAnswer {
                accounts: self
                    .states
                    .iter()
                    .map(|(id, sync)| AccountStatus {
                        id: id.clone(),
                        name: id.to_string(),
                        state: String::new(),
                        words: None,
                        messages: 0,
                        size: 0,
                        address: None,
                        sync: Some(sync.clone()),
                        wire: None,
                        pruned: None,
                    })
                    .collect(),
                ..StatusAnswer::default()
            }),
            Request::Window(WindowRequest::Subscribe { .. }) => Ok(serde_json::json!({ "seq": 0 })),
            Request::Window(WindowRequest::Report) => {
                Ok(serde_json::json!({ "report": "the report" }))
            }
            Request::Account(AccountRequest::CatchUp { .. })
            | Request::Account(AccountRequest::Copy { .. })
            | Request::Account(AccountRequest::Reconnect { .. }) => {
                Ok(serde_json::json!({ "words": "done" }))
            }
            Request::Gesture(GestureRequest::Gesture { gesture, .. }) => {
                let mut journal = self.journal.lock().unwrap();
                let id = journal.len() as i64 + 1;
                let n = gesture.conversations.len() as u64;
                journal.push((id, gesture.kind, n));
                Ok(serde_json::json!({
                    "journal": id, "state": "waiting", "conversations": n, "messages": n
                }))
            }
            Request::Gesture(GestureRequest::Opened { .. }) => {
                Ok(serde_json::json!({ "journal": 500, "state": "waiting", "conversations": 1 }))
            }
            Request::Gesture(GestureRequest::Undo { .. }) => {
                Ok(match self.journal.lock().unwrap().pop() {
                    Some((id, kind, n)) => serde_json::json!({
                        "undone": id, "words": "Undone.", "kind": kind.name(),
                        "by": "user", "conversations": n
                    }),
                    None => serde_json::json!({
                        "undone": AGENT_RECORD, "words": "Undone.", "kind": "archive",
                        "by": "agent:secretaire", "conversations": 4
                    }),
                })
            }
            Request::Gesture(GestureRequest::Retry { .. })
            | Request::Gesture(GestureRequest::Drop { .. })
            | Request::Gesture(GestureRequest::UnsubscribeCancel { .. }) => {
                Ok(serde_json::json!({ "words": "done" }))
            }
            // Held a fifth of a second: the tests wait that long.
            Request::Gesture(GestureRequest::Unsubscribe { .. }) => Ok(serde_json::json!({
                "record": 7, "way": "one_click", "title": "GitLab", "hold_ms": 200
            })),
            Request::Window(WindowRequest::WindowState { .. })
            | Request::Settings(owl_link::SettingsRequest::AddSpellingWord { .. }) => {
                Ok(serde_json::json!({ "words": "Noted." }))
            }
            _ => return std::future::ready(Err(Problem::new("other", "not the fake's"))),
        };
        std::future::ready(answer.map_err(|e| Problem::new("other", e.to_string())))
    }
}

impl FakeDaemon {
    /// Listening on `bench`'s socket, with the world's accounts and
    /// `states`; the stores those of `bench`.
    pub fn start(bench: &Bench, states: Vec<(AccountId, SyncStatus)>) -> FakeDaemon {
        let Event::Accounts(answer) = accounts("#8FB3FF") else {
            unreachable!("accounts() gives accounts");
        };
        let stores = answer
            .accounts
            .iter()
            .map(|a| StoreAt {
                id: a.id.clone(),
                // As the background process says it: the database's path.
                store: bench.paths.store_dir(&a.id).join(owl_store::DATABASE),
            })
            .collect();
        let asked = Arc::new(Mutex::new(Vec::new()));
        let drafts = Drafts::default();
        let fake = Fake {
            stores,
            accounts: Event::Accounts(answer),
            states,
            asked: Arc::clone(&asked),
            journal: Mutex::new(Vec::new()),
            drafts: drafts.clone(),
        };
        let server = owl_link::Server::bind(&bench.paths.socket(), fake).unwrap();
        FakeDaemon {
            asked,
            drafts,
            task: tokio::spawn(server.run()),
        }
    }

    /// What `draft_open` answers from now on (its mode the request's).
    pub fn open_as(&self, answer: owl_link::DraftAnswer) {
        *self.drafts.open.lock().unwrap() = Some(answer);
    }

    /// The composer's requests asked, in order, with when each came.
    pub fn drafts(&self) -> Vec<(Instant, Request)> {
        self.drafts.asked.lock().unwrap().clone()
    }

    /// The requests the sidebar and the banners send (the copy's pause,
    /// the report, a catch-up), in order: not those of every connection,
    /// nor the sheets'.
    pub fn asked(&self) -> Vec<Request> {
        self.asked
            .lock()
            .unwrap()
            .iter()
            .filter(|r| {
                matches!(
                    r,
                    Request::Account(AccountRequest::Copy { .. })
                        | Request::Window(WindowRequest::Report)
                        | Request::Account(AccountRequest::CatchUp { .. })
                )
            })
            .cloned()
            .collect()
    }

    /// The words added to the spell-check's dictionary, in order.
    pub fn spelling(&self) -> Vec<String> {
        self.asked
            .lock()
            .unwrap()
            .iter()
            .filter_map(|r| match r {
                Request::Settings(owl_link::SettingsRequest::AddSpellingWord { word }) => {
                    Some(word.clone())
                }
                _ => None,
            })
            .collect()
    }

    /// The gestures' requests asked, in order: gestures, openings,
    /// Annuler, "Réessayer" and "Laisser", "Se désabonner" and its Annuler.
    pub fn gestures(&self) -> Vec<Request> {
        self.asked
            .lock()
            .unwrap()
            .iter()
            .filter(|r| {
                matches!(
                    r,
                    Request::Gesture(GestureRequest::Gesture { .. })
                        | Request::Gesture(GestureRequest::Opened { .. })
                        | Request::Gesture(GestureRequest::Undo { .. })
                        | Request::Gesture(GestureRequest::Retry { .. })
                        | Request::Gesture(GestureRequest::Drop { .. })
                        | Request::Gesture(GestureRequest::Unsubscribe { .. })
                        | Request::Gesture(GestureRequest::UnsubscribeCancel { .. })
                )
            })
            .cloned()
            .collect()
    }

    /// What the window said of itself (`window_state`), in order: its
    /// focus and its account.
    pub fn window_states(&self) -> Vec<(bool, Option<AccountId>)> {
        self.asked
            .lock()
            .unwrap()
            .iter()
            .filter_map(|r| match r {
                Request::Window(WindowRequest::WindowState { focused, account }) => {
                    Some((*focused, account.clone()))
                }
                _ => None,
            })
            .collect()
    }

    /// Waits until `n` requests are asked, within [`WAIT`].
    pub async fn wait_for(&self, n: usize) -> Vec<Request> {
        let deadline = Instant::now() + WAIT;
        loop {
            let asked = self.asked();
            if asked.len() >= n {
                return asked;
            }
            assert!(Instant::now() < deadline, "asked only {asked:?}");
            tokio::time::sleep(Duration::from_millis(10)).await;
        }
    }
}

impl Drop for FakeDaemon {
    fn drop(&mut self) {
        self.task.abort();
    }
}

/// The window drawn at `size`, to find and press what it shows.
pub fn simulator(window: &Window, size: (f32, f32)) -> iced_test::Simulator<'_, Message> {
    let settings = iced::Settings {
        fonts: fonts::all(),
        default_font: fonts::MANROPE,
        default_text_size: iced::Pixels(14.0),
        ..iced::Settings::default()
    };
    iced_test::Simulator::with_size(settings, size, window.view())
}

/// The window drawn frame after frame as iced's runtime draws it: what its
/// widgets keep goes from one view to the next, where the simulator builds
/// each anew (#172).
pub struct Screen {
    renderer: iced::Renderer,
    cache: Option<iced_test::runtime::user_interface::Cache>,
    size: iced::Size,
}

impl Screen {
    pub fn new(size: (f32, f32)) -> Screen {
        use iced_test::core::renderer::Headless;
        for font in fonts::all() {
            iced_test::renderer::graphics::text::font_system()
                .write()
                .expect("the font system")
                .load_font(font);
        }
        let backend = std::env::var("ICED_TEST_BACKEND").ok();
        let renderer = iced::futures::executor::block_on(iced::Renderer::new(
            fonts::MANROPE,
            iced::Pixels(14.0),
            backend.as_deref(),
        ))
        .expect("a headless renderer");
        Screen {
            renderer,
            cache: None,
            size: iced::Size::new(size.0, size.1),
        }
    }

    /// One frame of `window`: its view built over the last frame's state,
    /// the pointer moved `over` a point, a redraw's event, then drawn.
    pub fn frame(&mut self, window: &Window, over: Option<iced::Point>) {
        use iced_test::core::{clipboard, mouse, renderer, theme::Base};
        use iced_test::runtime::UserInterface;
        let cache = self.cache.take().unwrap_or_default();
        let mut ui = UserInterface::build(window.view(), self.size, cache, &mut self.renderer);
        let cursor = over.map_or(mouse::Cursor::Unavailable, mouse::Cursor::Available);
        let mut events: Vec<iced::Event> = over
            .map(|position| iced::Event::Mouse(mouse::Event::CursorMoved { position }))
            .into_iter()
            .collect();
        events.push(iced::Event::Window(iced::window::Event::RedrawRequested(
            iced::time::Instant::now(),
        )));
        let mut messages = Vec::new();
        let _ = ui.update(
            &events,
            cursor,
            &mut self.renderer,
            &mut clipboard::Null,
            &mut messages,
        );
        let theme = window.theme();
        let style = renderer::Style {
            text_color: theme.base().text_color,
        };
        ui.draw(&mut self.renderer, &theme, &style, cursor);
        self.cache = Some(ui.into_cache());
    }
}

impl Screen {
    /// `events` given to the field `field` of `window`, which gets the
    /// focus first, `clipboard` standing for the session's: each event's
    /// status, and the messages. What the widgets keep stays for the next
    /// call, as from one frame to the next.
    pub fn keys(
        &mut self,
        window: &Window,
        field: iced::widget::Id,
        events: &[iced::Event],
        clipboard: &mut dyn iced::advanced::Clipboard,
    ) -> (Vec<iced::event::Status>, Vec<Message>) {
        use iced_test::core::{mouse, widget::operation::focusable};
        use iced_test::runtime::UserInterface;
        let cache = self.cache.take().unwrap_or_default();
        let mut ui = UserInterface::build(window.view(), self.size, cache, &mut self.renderer);
        ui.operate(&self.renderer, &mut focusable::focus(field));
        let mut messages = Vec::new();
        let (_, statuses) = ui.update(
            events,
            mouse::Cursor::Unavailable,
            &mut self.renderer,
            clipboard,
            &mut messages,
        );
        self.cache = Some(ui.into_cache());
        (statuses, messages)
    }
}

/// Presses what shows `words` in `window`, and runs what it asks: every
/// message it gave, in order.
pub async fn press(window: &mut Window, words: &str) -> Vec<Message> {
    let messages: Vec<Message> = {
        let mut ui = simulator(window, (1280.0, 800.0));
        ui.click(words)
            .unwrap_or_else(|e| panic!("nothing shows {words:?}: {e}"));
        ui.into_messages().collect()
    };
    assert!(!messages.is_empty(), "pressing {words:?} did nothing");
    let mut seen = Vec::new();
    for message in messages {
        seen.push(message.clone());
        let task = window.update(message);
        drive(task, |m| {
            seen.push(m.clone());
            window.update(m)
        })
        .await;
    }
    seen
}

/// An account up to date, its copy done, as the background process says
/// it.
pub fn up_to_date() -> SyncStatus {
    SyncStatus {
        state: SyncState::UpToDate,
        reason: None,
        since: None,
        checked_at: None,
        words: String::new(),
        copy: CopyStatus {
            phase: Phase::Done,
            headers: [48_213, 48_213],
            recent: [1_904, 1_904],
            rest: [46_309, 46_309],
            bytes: [21_000_000_000, 21_000_000_000],
            days_left: None,
            seconds_left: None,
        },
        budget: BudgetStatus {
            used: 0,
            of: 2_000_000_000,
            resumes_at: None,
        },
        warnings: Vec::new(),
    }
}

/// The window on the world, linked to a fake background process saying
/// `states`.
pub async fn linked(
    bench: &Bench,
    desktop: Desktop,
    states: Vec<(owl_types::AccountId, SyncStatus)>,
) -> (Window, FakeDaemon, Linked) {
    linked_at(bench, desktop, states, Clock::mockup()).await
}

/// The same, at `clock`'s time.
pub async fn linked_at(
    bench: &Bench,
    desktop: Desktop,
    states: Vec<(owl_types::AccountId, SyncStatus)>,
    clock: Clock,
) -> (Window, FakeDaemon, Linked) {
    linked_in(
        bench,
        Lang::French,
        owl_window::theme::Scheme::Light,
        desktop,
        states,
        clock,
    )
    .await
}

/// The same, in `lang` and `scheme`.
pub async fn linked_in(
    bench: &Bench,
    lang: Lang,
    scheme: owl_window::theme::Scheme,
    desktop: Desktop,
    states: Vec<(owl_types::AccountId, SyncStatus)>,
    clock: Clock,
) -> (Window, FakeDaemon, Linked) {
    let fake = FakeDaemon::start(bench, states);
    let mut window = world_window_at(bench, lang, scheme, desktop, clock).await;
    let mut link = Linked::start(Setup {
        socket: bench.paths.socket(),
        // Never started: the fake answers.
        daemon: Daemon {
            program: "/nonexistent/hocus-owl-daemon".into(),
            env: Some(Vec::new()),
        },
        attempt: 0,
    });
    let connection = link
        .until(|e| match e {
            LinkEvent::Connected(connection) => Some(connection.clone()),
            _ => None,
        })
        .await;
    let task = window.update(Message::Link(LinkEvent::Connected(connection)));
    run(&mut window, task).await;
    (window, fake, link)
}
