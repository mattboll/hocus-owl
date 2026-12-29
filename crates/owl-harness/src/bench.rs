//! The sandbox, its configuration and stores, and the daemons started in
//! it.

use std::cell::Cell;
use std::fs::{self, File};
use std::path::PathBuf;
use std::process::Stdio;
use std::time::{Duration, Instant};

use owl_bench::{Helper, Sandbox};
use owl_config::Paths;
use owl_link::Client;
use owl_store::{Options, Store};
use owl_types::Origin;

use crate::{Daemon, Mail, WAIT, hello, id};

/// The background process's test-only timers (milliseconds), set for
/// every daemon the bench starts, so that the suite does not wait the
/// spec's seconds again and again: Envoyer's hold (10 s), IDLE's gathering
/// (2 s), the notifier's and the tray's looks (1 s), Annuler's toast
/// (10 s), the drafts' upload pass (5 s). A test that needs another value
/// passes its own: its variables come after these. With them, each pass of
/// the notifier and of the uploads logged with the `seq` it read
/// ([`Daemon::passed`]).
pub const TIMERS: [(&str, &str); 6] = [
    ("OWL_TEST_HOLD_MS", "2000"),
    ("OWL_TEST_GATHER_MS", "300"),
    ("OWL_TEST_LOOK_MS", "200"),
    ("OWL_TEST_UNDO_MS", "2000"),
    ("OWL_TEST_UPLOADS_MS", "500"),
    ("OWL_TEST_PASSES", "1"),
];

/// [`TIMERS`]' hold, as a test asserts it.
pub const HOLD: Duration = Duration::from_millis(2000);
/// [`TIMERS`]' Annuler toast.
pub const UNDO: Duration = Duration::from_millis(2000);

pub struct Bench {
    pub sandbox: Sandbox,
    pub paths: Paths,
    /// Daemons started so far: each logs to a file of its own.
    daemons: Cell<u32>,
}

/// An account of the configuration: its id, name, and what agents may
/// read and do.
pub struct Setting<'a> {
    pub id: &'a str,
    pub name: &'a str,
    pub agents_read: &'a str,
    pub agents_do: &'a str,
}

pub fn account<'a>(id: &'a str, name: &'a str) -> Setting<'a> {
    Setting {
        id,
        name,
        agents_read: "nothing",
        agents_do: "read",
    }
}

impl Default for Bench {
    fn default() -> Self {
        Self::new()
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
                 agents-read = \"{}\"\nagents-do = \"{}\"\n",
                a.id, a.name, a.id, a.agents_read, a.agents_do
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

    /// The account's change feed's last `seq`, as its store has it now:
    /// what a test waits for a pass past ([`Daemon::passed`]).
    pub fn seq(&self, account: &str) -> i64 {
        owl_store::Reader::open(&self.store_dir(account), &id(account))
            .and_then(|r| r.last_seq().map_err(Into::into))
            .unwrap_or_else(|e| panic!("{account}'s store does not read: {e}"))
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
        self.start_program(&owl_bench::ours("hocus-owl-daemon"), vars)
            .await
    }

    /// The daemon at `program` (a copy in the sandbox's `bin/`, which a
    /// test replaces), with these variables added to the sandbox's.
    pub async fn start_program(&self, program: &std::path::Path, vars: &[(&str, &str)]) -> Daemon {
        self.daemons.set(self.daemons.get() + 1);
        let log = self
            .sandbox
            .root()
            .join(format!("daemon-{}.log", self.daemons.get()));
        let mut command = self.sandbox.run(program);
        command
            .envs(TIMERS)
            .envs(vars.iter().copied())
            .stdin(Stdio::null())
            .stdout(Stdio::null())
            .stderr(File::create(&log).unwrap());
        let mut daemon = Daemon::new(
            Helper::spawn("hocus-owl-daemon", command),
            log,
            self.paths.socket(),
        );
        let deadline = Instant::now() + WAIT;
        loop {
            if let Some(status) = daemon.helper.ended() {
                panic!("the daemon ended ({status}):\n{}", daemon.log());
            }
            if Client::connect(daemon.socket(), hello(Origin::Cli, None))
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
