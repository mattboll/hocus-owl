//! What the background process's tests share: a sandbox with a
//! configuration, stores of invented mail, the daemon started from
//! `cargo programs`' build, and clients on its socket.

use std::cell::Cell;
use std::ffi::OsStr;
use std::fs::{self, File};
use std::io::{Read, Write};
use std::num::NonZeroU32;
use std::path::PathBuf;
use std::process::Stdio;
use std::time::{Duration, Instant};

use owl_bench::{Helper, Sandbox};
use owl_config::Paths;
use owl_link::{Client, Hello, PROTOCOL};
use owl_store::{Address, AddressRole, Content, DateSource, Fetch, NewMessage, Options, Store};
use owl_types::{AccountId, AgentName, GmMsgId, LocalId, Origin, Uid, UidValidity};
use rustix::process::{Pid, Signal, kill_process};

/// Where the seeded mail is, as on Gmail.
const ALL_MAIL: &str = "[Gmail]/All Mail";

/// Who the seeded mail is for, as its facts need it.
fn mail_for() -> owl_facts::Account {
    owl_facts::Account {
        address: "owl@owl.example".to_owned(),
        server: owl_facts::Server::Gmail,
    }
}

/// How long a daemon has to start, or to stop.
pub const WAIT: Duration = Duration::from_secs(10);

pub fn id(name: &str) -> AccountId {
    AccountId::try_from(name.to_owned()).unwrap()
}

pub struct Bench {
    pub sandbox: Sandbox,
    pub paths: Paths,
    daemons: Cell<u32>,
}

/// An account of the configuration: its id, name, and what agents may do.
pub struct Setting<'a> {
    pub id: &'a str,
    pub name: &'a str,
    pub agents_do: &'a str,
}

pub fn account<'a>(id: &'a str, name: &'a str) -> Setting<'a> {
    Setting {
        id,
        name,
        agents_do: "read",
    }
}

impl Bench {
    pub fn new() -> Bench {
        let sandbox = Sandbox::new();
        let paths = Paths::from_lookup(|name| sandbox.var(name)).unwrap();
        Bench {
            sandbox,
            paths,
            daemons: Cell::new(0),
        }
    }

    /// Writes the configuration with these accounts (the background
    /// process is its one writer; the test sets the scene before it
    /// starts, or as a person editing the file would).
    pub fn configure(&self, accounts: &[Setting<'_>]) {
        let mut text = "version = 1\n".to_owned();
        for a in accounts {
            text.push_str(&format!(
                "\n[[account]]\nid = \"{}\"\nname = \"{}\"\naddress = \"{}@example.com\"\n\
                 agents-do = \"{}\"\n",
                a.id, a.name, a.id, a.agents_do
            ));
        }
        self.write_config(&text);
    }

    pub fn write_config(&self, text: &str) {
        let path = self.paths.config_file();
        fs::create_dir_all(path.parent().unwrap()).unwrap();
        fs::write(&path, text).unwrap();
    }

    pub fn store_dir(&self, account: &str) -> PathBuf {
        self.paths.store_dir(&id(account))
    }

    /// `n` invented messages in the account's store, before a daemon
    /// runs. Their local ids are 1 to `n`.
    pub fn seed(&self, account: &str, n: u64) {
        let mut store = Store::open(&self.store_dir(account), &id(account), Options::default())
            .unwrap_or_else(|e| panic!("the store does not open: {e}"));
        for i in 1..=n {
            let mail = Mail::new(account, i);
            store.put(&mail.message()).unwrap();
        }
    }

    /// The daemon, once its socket answers.
    pub async fn start(&mut self) -> Daemon {
        self.start_with(&[]).await
    }

    /// The daemon with these variables added to the sandbox's: the private
    /// bus (`DBUS_SESSION_BUS_ADDRESS`), the tests' IMAP server
    /// (`OWL_TEST_IMAP`).
    pub async fn start_with(&self, vars: &[(&str, &str)]) -> Daemon {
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
        let mut daemon = Daemon {
            helper: Helper::spawn("hocus-owl-daemon", command),
            log,
            socket: self.paths.socket(),
        };
        let deadline = Instant::now() + WAIT;
        loop {
            if let Some(status) = daemon.helper.ended() {
                panic!("the daemon ended ({status}):\n{}", daemon.log());
            }
            if Client::connect(&daemon.socket, hello(Origin::Cli, None))
                .await
                .is_ok()
            {
                return daemon;
            }
            assert!(
                Instant::now() < deadline,
                "the daemon does not answer:\n{}",
                daemon.log()
            );
            tokio::time::sleep(Duration::from_millis(20)).await;
        }
    }
}

pub fn hello(client: Origin, agent: Option<&str>) -> Hello {
    Hello {
        protocol: PROTOCOL,
        client,
        agent: agent.map(|a| AgentName::new(a).unwrap()),
    }
}

/// A background process this test started, stopped by its PID.
pub struct Daemon {
    pub helper: Helper,
    log: PathBuf,
    socket: PathBuf,
}

impl Daemon {
    pub fn pid(&self) -> u32 {
        self.helper.pid()
    }

    /// What it said on stderr.
    pub fn log(&self) -> String {
        fs::read_to_string(&self.log).unwrap_or_default()
    }

    pub async fn connect(&self, client: Origin, agent: Option<&str>) -> Client {
        Client::connect(&self.socket, hello(client, agent))
            .await
            .unwrap_or_else(|e| panic!("cannot connect: {e}\n{}", self.log()))
    }

    pub fn signal(&self, signal: Signal) {
        let pid = Pid::from_raw(self.pid() as i32).unwrap();
        kill_process(pid, signal).unwrap();
    }

    /// Waits until it has ended, and says how.
    pub async fn ended(&mut self) -> std::process::ExitStatus {
        let deadline = Instant::now() + WAIT;
        loop {
            if let Some(status) = self.helper.ended() {
                return status;
            }
            assert!(
                Instant::now() < deadline,
                "the daemon does not end:\n{}",
                self.log()
            );
            tokio::time::sleep(Duration::from_millis(10)).await;
        }
    }

    /// Waits until its log says `words`.
    pub async fn logged(&self, words: &str) {
        let deadline = Instant::now() + WAIT;
        while !self.log().contains(words) {
            assert!(
                Instant::now() < deadline,
                "the daemon never said \"{words}\":\n{}",
                self.log()
            );
            tokio::time::sleep(Duration::from_millis(20)).await;
        }
    }
}

/// Invented message `n` of an account: written by us, addresses in
/// `example.com`.
pub struct Mail {
    raw: Vec<u8>,
    n: u64,
    /// As its header says it: an account's own.
    message_id: String,
    subject: String,
    sender: String,
}

const SUBJECTS: [&str; 6] = [
    "Réunion de lundi",
    "Devis pour la cuisine",
    "Votre colis arrive demain",
    "Ordre du jour du conseil",
    "Photos du week-end",
    "Facture de novembre",
];
const SENDERS: [&str; 4] = [
    "Ada Lovelace",
    "Grace Hopper",
    "Alan Turing",
    "Katherine Johnson",
];

impl Mail {
    pub fn new(account: &str, n: u64) -> Mail {
        let subject = format!("{} ({n})", SUBJECTS[n as usize % SUBJECTS.len()]);
        let sender = SENDERS[n as usize % SENDERS.len()].to_owned();
        let message_id = format!("<{account}.{n}@owl.example>");
        let raw = format!(
            "From: {sender} <sender{n}@example.com>\r\nTo: <{account}@example.com>\r\n\
             Subject: {subject}\r\nMessage-ID: {message_id}\r\n\
             Date: Tue, 14 Nov 2023 22:13:20 +0000\r\nMIME-Version: 1.0\r\n\
             Content-Type: text/plain; charset=utf-8\r\n\r\nBonjour,\r\n\r\n{}\r\n",
            "Un message inventé pour les tests de hocus-owl. ".repeat(40)
        );
        Mail {
            raw: raw.into_bytes(),
            n,
            message_id,
            subject,
            sender,
        }
    }

    pub fn message(&self) -> NewMessage<'_> {
        NewMessage {
            content: Content::Full(&self.raw),
            gm_msgid: Some(GmMsgId(1_780_000_000_000_000_000 + self.n)),
            gm_thrid: Some(1_780_000_000_000_000_000 + self.n),
            internal_date: 1_700_000_000 + self.n as i64 * 60,
            date: Some(1_700_000_000),
            date_source: DateSource::Header,
            message_id: Some(self.message_id.clone()),
            subject: self.subject.clone(),
            sender: self.sender.clone(),
            flags: Vec::new(),
            locations: vec![Uid {
                mailbox: "[Gmail]/All Mail".to_owned(),
                validity: UidValidity(NonZeroU32::new(7).unwrap()),
                uid: NonZeroU32::new(self.n as u32).unwrap(),
            }],
            labels: vec!["\\Inbox".to_owned()],
            addresses: vec![Address {
                role: AddressRole::From,
                name: Some(self.sender.clone()),
                address: format!("sender{}@example.com", self.n),
            }],
            attachments: Vec::new(),
            visible_text: "Bonjour, un message inventé.".to_owned(),
            fetch: None,
            ..NewMessage::default()
        }
    }
}

/// What `hocus-owl` printed, given `input`, and whether it succeeded.
pub fn hocus_owl(bench: &Bench, args: &[&str], input: &str) -> (String, bool) {
    hocus_owl_with(bench, args, input, &[])
}

/// [`hocus_owl`] with these variables added to the sandbox's.
pub fn hocus_owl_with(
    bench: &Bench,
    args: &[&str],
    input: &str,
    vars: &[(&str, &OsStr)],
) -> (String, bool) {
    let mut command = bench.sandbox.ours("hocus-owl");
    command
        .envs(vars.iter().copied())
        .args(args)
        .stdin(Stdio::piped())
        .stdout(Stdio::piped())
        .stderr(Stdio::piped());
    let mut helper = Helper::spawn("hocus-owl", command);
    let mut stdin = helper.child().stdin.take().expect("piped");
    stdin.write_all(input.as_bytes()).unwrap();
    drop(stdin);
    let deadline = Instant::now() + Duration::from_secs(60);
    let status = loop {
        if let Some(status) = helper.ended() {
            break status;
        }
        assert!(Instant::now() < deadline, "hocus-owl did not end");
        std::thread::sleep(Duration::from_millis(20));
    };
    let mut out = String::new();
    helper
        .child()
        .stdout
        .take()
        .unwrap()
        .read_to_string(&mut out)
        .unwrap();
    helper
        .child()
        .stderr
        .take()
        .unwrap()
        .read_to_string(&mut out)
        .unwrap();
    (out, status.success())
}

/// Mail stored as the copy would, before the background process runs.
pub struct Seeder {
    store: Store,
    n: u32,
}

impl Seeder {
    pub fn open(bench: &Bench, account: &str) -> Seeder {
        let store = Store::open(&bench.store_dir(account), &id(account), Options::default())
            .unwrap_or_else(|e| panic!("the store does not open: {e}"));
        Seeder { store, n: 0 }
    }

    /// `raw` stored as the copy would, alone in its conversation.
    pub fn put(&mut self, raw: &[u8]) -> LocalId {
        self.n += 1;
        let n = self.n;
        let date = 1_790_000_000 + i64::from(n) * 3_600;
        let fetch = Fetch {
            mailbox: ALL_MAIL.to_owned(),
            uidvalidity: 7,
            uid: n,
            day: "2026-09-21".to_owned(),
        };
        let mut message = owl_sync::whole(raw, date, fetch, &mail_for());
        message.gm_msgid = Some(GmMsgId(1_790_000_000_000_000_000 + u64::from(n)));
        message.gm_thrid = Some(1_790_000_000_000_000_000 + u64::from(n));
        message.locations = vec![Uid {
            mailbox: ALL_MAIL.to_owned(),
            validity: UidValidity(NonZeroU32::new(7).unwrap()),
            uid: NonZeroU32::new(n).unwrap(),
        }];
        message.labels = vec!["\\Inbox".to_owned(), "Clients".to_owned()];
        self.store.put(&message).unwrap().id()
    }

    /// Every message checked under the rules of today, `apart` set apart
    /// as a secret (what the writer's check decides as it stores).
    pub fn verdicts(self, bench: &Bench, account: &str, apart: &[LocalId]) {
        drop(self.store);
        let version = owl_apart::Rules::builtin().unwrap().version();
        let db = rusqlite::Connection::open(bench.store_dir(account).join("store.sqlite")).unwrap();
        db.execute_batch(&format!(
            "UPDATE meta SET apart_version = {version};
             UPDATE messages SET apart_version = {version}, apart = 0;"
        ))
        .unwrap();
        for id in apart {
            db.execute("UPDATE messages SET apart = 1 WHERE id = ?1", [id.0])
                .unwrap();
        }
    }
}

pub fn crlf(text: &str) -> Vec<u8> {
    text.replace("\r\n", "\n")
        .replace('\n', "\r\n")
        .into_bytes()
}
