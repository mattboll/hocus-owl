//! What the store's tests share: a store in a sandbox, invented mail, a
//! writer child to kill, and the start-time consistency check.

use std::collections::BTreeSet;
use std::num::NonZeroU32;
use std::os::unix::process::CommandExt;
use std::path::{Path, PathBuf};
use std::process::{Command, Stdio};

use owl_bench::{Helper, Sandbox};
use owl_config::Paths;
use owl_store::{
    Address, AddressRole, Content, DateSource, Fetch, NewAttachment, NewMessage, Options,
    Recovered, Store,
};
use owl_types::{AccountId, GmMsgId, Uid, UidValidity};

pub fn account(name: &str) -> AccountId {
    AccountId::try_from(name.to_owned()).unwrap()
}

/// A sandbox and where `travail`'s store lives in it.
pub struct Bench {
    pub sandbox: Sandbox,
    pub dir: PathBuf,
    pub account: AccountId,
}

impl Bench {
    pub fn new() -> Bench {
        let sandbox = Sandbox::new();
        let account = account("travail");
        let dir = Paths::from_lookup(|name| sandbox.var(name))
            .unwrap()
            .store_dir(&account);
        Bench {
            sandbox,
            dir,
            account,
        }
    }

    pub fn open(&self) -> Store {
        Store::open(&self.dir, &self.account, Options::default())
            .unwrap_or_else(|e| panic!("the store does not open: {e}"))
    }

    /// A raw connection beside the store's, for what its API does not say.
    pub fn sql(&self) -> rusqlite::Connection {
        rusqlite::Connection::open(self.dir.join("store.sqlite")).unwrap()
    }
}

/// Invented message number `n`: its bytes are a function of `n`, so a
/// test can make them again and compare. One in 50 is big (100 KB), as an
/// attachment would make it.
pub struct Mail {
    pub n: u64,
    pub raw: Vec<u8>,
    pub fetch: bool,
}

impl Mail {
    pub fn new(n: u64) -> Mail {
        let mut raw = format!(
            "From: Ada Lovelace <ada{n}@example.com>\r\nTo: <bob@example.org>\r\n\
             Subject: Message {n}\r\nMessage-ID: <{n}@owl.example>\r\n\
             Date: Tue, 14 Nov 2023 22:13:20 +0000\r\nMIME-Version: 1.0\r\n\
             Content-Type: text/plain; charset=utf-8\r\n\r\nBonjour, jeton{n}.\r\n"
        );
        if n.is_multiple_of(50) {
            for i in 0..1_600 {
                raw.push_str(&format!(
                    "padding line {i:08} ........................................\r\n"
                ));
            }
        }
        Mail {
            n,
            raw: raw.into_bytes(),
            fetch: false,
        }
    }

    pub fn with_fetch(mut self) -> Mail {
        self.fetch = true;
        self
    }

    /// Its unique word, found by a search once it is stored.
    pub fn token(&self) -> String {
        format!("jeton{}", self.n)
    }

    pub fn message(&self) -> NewMessage<'_> {
        let uid = NonZeroU32::new(self.n as u32).unwrap();
        let validity = UidValidity(NonZeroU32::new(7).unwrap());
        NewMessage {
            content: Content::Full(&self.raw),
            gm_msgid: Some(GmMsgId(1_780_000_000_000_000_000 + self.n)),
            gm_thrid: Some(1_780_000_000_000_000_000 + self.n),
            internal_date: 1_700_000_000 + self.n as i64 * 60,
            date: Some(1_700_000_000),
            date_source: DateSource::Header,
            message_id: Some(format!("<{}@owl.example>", self.n)),
            subject: format!("Message {}", self.n),
            sender: "Ada Lovelace".to_owned(),
            flags: vec!["\\Seen".to_owned()],
            locations: vec![Uid {
                mailbox: "[Gmail]/All Mail".to_owned(),
                validity,
                uid,
            }],
            labels: vec!["\\Inbox".to_owned()],
            addresses: vec![
                Address {
                    role: AddressRole::From,
                    name: Some("Ada Lovelace".to_owned()),
                    address: format!("ada{}@example.com", self.n),
                },
                Address {
                    role: AddressRole::To,
                    name: None,
                    address: "bob@example.org".to_owned(),
                },
            ],
            attachments: if self.n.is_multiple_of(50) {
                vec![NewAttachment {
                    part: "2".to_owned(),
                    name: Some("annexe.pdf".to_owned()),
                    mime_type: "application/pdf".to_owned(),
                    size: 100_000,
                }]
            } else {
                Vec::new()
            },
            visible_text: format!("Bonjour, {}.", self.token()),
            fetch: self.fetch.then(|| Fetch {
                mailbox: "[Gmail]/All Mail".to_owned(),
                uidvalidity: 7,
                uid: self.n as u32,
                day: "2026-11-21".to_owned(),
            }),
            ..NewMessage::default()
        }
    }

    /// The `n` a stored Gmail id came from.
    pub fn n_of(gm_msgid: i64) -> u64 {
        (gm_msgid as u64) - 1_780_000_000_000_000_000
    }
}

/// What a store holds after a start, checked in full: no row without its
/// file, every file hashing to its name, `tmp/` empty, every message with
/// its index entry and no entry without its message.
pub struct Consistent {
    pub recovered: Recovered,
    pub rows: u64,
}

pub fn assert_consistent(bench: &Bench) -> Consistent {
    let mut store = bench.open();
    let recovered = store.recovered().clone();
    let checked = store.check().unwrap();
    assert_eq!(checked.damaged, [], "rows without their file, or altered");
    assert_eq!(
        checked.altered_blobs, 0,
        "files that do not hash to their name"
    );
    let tmp: Vec<_> = std::fs::read_dir(bench.dir.join("tmp")).unwrap().collect();
    assert!(tmp.is_empty(), "tmp/ is not empty after a start");
    let sql = bench.sql();
    let ids = |q: &str| -> BTreeSet<i64> {
        let mut s = sql.prepare(q).unwrap();
        s.query_map([], |r| r.get(0))
            .unwrap()
            .map(Result::unwrap)
            .collect()
    };
    assert_eq!(
        ids("SELECT id FROM messages"),
        ids("SELECT rowid FROM fts_messages"),
        "a message and its index entry, both or neither"
    );
    Consistent {
        recovered,
        rows: checked.messages,
    }
}

/// The number of blob files under the store, wherever they are.
pub fn blob_files(dir: &Path) -> usize {
    std::fs::read_dir(dir.join("blobs"))
        .unwrap()
        .map(|d| std::fs::read_dir(d.unwrap().path()).unwrap().count())
        .sum()
}

/// What the writer child is told, through its environment.
pub struct Writer<'a> {
    pub from: u64,
    pub count: u64,
    pub fetch: bool,
    /// `step:fault:nth`, as `crash::writer` reads it.
    pub fault: Option<String>,
    /// RLIMIT_FSIZE, in bytes.
    pub file_size_limit: Option<u64>,
    pub bench: &'a Bench,
}

impl Writer<'_> {
    /// The test binary itself, running `crash::writer`, in the sandbox's
    /// environment, killed by the kernel if the test dies.
    pub fn spawn(&self) -> Helper {
        self.spawn_with(&[])
    }

    fn spawn_with(&self, vars: &[(&str, &str)]) -> Helper {
        let mut command = Command::new(std::env::current_exe().unwrap());
        command
            .args(["crash::writer", "--exact", "--ignored", "--nocapture"])
            .env_clear()
            .envs(self.bench.sandbox.vars())
            .env("OWL_STORE_DIR", &self.bench.dir)
            .env("OWL_STORE_ACCOUNT", self.bench.account.as_str())
            .env("OWL_STORE_FROM", self.from.to_string())
            .env("OWL_STORE_COUNT", self.count.to_string())
            .env("OWL_STORE_FETCH", if self.fetch { "1" } else { "0" })
            .envs(vars.iter().copied())
            .stdout(Stdio::piped())
            .stderr(Stdio::null());
        if let Some(fault) = &self.fault {
            command.env("OWL_STORE_FAULT", fault);
        }
        if let Some(limit) = self.file_size_limit {
            // SAFETY: setrlimit and signal are async-signal-safe; nothing
            // else runs between fork and exec. SIGXFSZ ignored is kept
            // across exec, so writes past the limit fail with EFBIG
            // instead of killing the writer.
            unsafe {
                command.pre_exec(move || {
                    let r = libc::rlimit {
                        rlim_cur: limit,
                        rlim_max: limit,
                    };
                    if libc::setrlimit(libc::RLIMIT_FSIZE, &r) != 0 {
                        return Err(std::io::Error::last_os_error());
                    }
                    libc::signal(libc::SIGXFSZ, libc::SIG_IGN);
                    Ok(())
                });
            }
        }
        Helper::spawn("store writer", command)
    }

    /// Runs it to its end; what it said it did.
    pub fn run(&self) -> (std::process::ExitStatus, String) {
        self.run_with(&[])
    }

    /// The same, with more of the child's environment.
    pub fn run_with(&self, vars: &[(&str, &str)]) -> (std::process::ExitStatus, String) {
        let mut helper = self.spawn_with(vars);
        let out = std::mem::take(&mut helper.child().stdout).unwrap();
        let said = std::io::read_to_string(out).unwrap();
        let status = helper.child().wait().unwrap();
        let line = said
            .lines()
            .find(|l| l.starts_with("stored="))
            .unwrap_or("")
            .to_owned();
        (status, line)
    }
}

/// 21 November 2026: the clock a query's relative dates are read against.
pub fn clock() -> owl_query::Clock {
    owl_query::Clock::new(owl_query::Day::new(2026, 11, 21).unwrap())
}

/// `input` as the user types it in the search field.
pub fn query(input: &str) -> owl_query::Query {
    owl_query::parse(input, clock()).unwrap_or_else(|e| panic!("{input:?}: {e}"))
}

/// `input` searched as the user, a page of at most `limit`.
pub fn search(store: &Store, input: &str, limit: u32) -> owl_store::Results {
    store
        .query(&query(input), &owl_store::Audience::User, limit, None)
        .unwrap()
}
