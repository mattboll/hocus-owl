//! A background process a test started.

use std::fs;
use std::path::{Path, PathBuf};
use std::time::{Duration, Instant};

use owl_bench::Helper;
use owl_link::Client;
use owl_types::Origin;
use rustix::process::{Pid, Signal, kill_process};

use crate::{WAIT, hello};

/// A background process this test started, stopped by its PID.
pub struct Daemon {
    pub helper: Helper,
    log: PathBuf,
    socket: PathBuf,
}

impl Daemon {
    pub(crate) fn new(helper: Helper, log: PathBuf, socket: PathBuf) -> Daemon {
        Daemon {
            helper,
            log,
            socket,
        }
    }

    pub fn pid(&self) -> u32 {
        self.helper.pid()
    }

    pub fn socket(&self) -> &Path {
        &self.socket
    }

    /// What it said on stderr.
    pub fn log(&self) -> String {
        fs::read_to_string(&self.log).unwrap_or_default()
    }

    /// A client on its socket: the user's program `client`, or an MCP
    /// server speaking for `agent`.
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

    /// Asked to stop, by its PID; returns once it has.
    pub async fn stop(mut self) {
        self.signal(Signal::TERM);
        self.ended().await;
    }

    /// Waits until the process (the same PID, after an upgrade's exec)
    /// answers as the build's own version, not a test's older one
    /// (daily-use.md, section 3.11); its status then.
    pub async fn upgraded(&mut self) -> owl_link::StatusAnswer {
        let deadline = Instant::now() + 3 * WAIT;
        loop {
            if let Some(status) = self.helper.ended() {
                panic!("the daemon ended ({status}):\n{}", self.log());
            }
            if let Ok(client) = Client::connect(&self.socket, hello(Origin::Cli, None)).await
                && client.welcome().version == owl_link::VERSION
                && let Ok(status) = client.status().await
            {
                return status;
            }
            assert!(
                Instant::now() < deadline,
                "the daemon never ran the new version:\n{}",
                self.log()
            );
            tokio::time::sleep(Duration::from_millis(20)).await;
        }
    }

    /// Waits until a pass of the notifier or the uploads (`what`: "the
    /// notifier's pass", "the uploads' pass") has read `account`'s store
    /// at `seq` or later (`OWL_TEST_PASSES`, set by the bench): what it
    /// would do after that change, it has done by then. An event, never
    /// late by chance: a test proves that nothing comes of a change by it.
    ///
    /// A pass logged before the call answers when it read that `seq`: the
    /// store is what it decides on. A change that is not in a store (a
    /// window's state, a look, the notification server) needs a pass that
    /// began after it, and the notifier passes only when a store changes:
    /// the test makes a harmless change first (a list's mail) and waits
    /// for a pass past it.
    pub async fn passed(&self, what: &str, account: &str, seq: i64) {
        self.passed_with(what, account, seq, "").await;
    }

    /// [`Daemon::passed`], its last pass for `account` saying `with` too
    /// (the notifier's `sign_in=Needed`, `sign_in=Done`).
    pub async fn passed_with(&self, what: &str, account: &str, seq: i64, with: &str) {
        let field = format!(" account={account} ");
        let past = |log: String| {
            log.lines()
                .rfind(|line| line.contains(what) && line.contains(&field))
                .is_some_and(|line| {
                    line.contains(with)
                        && line
                            .rsplit_once(" seq=")
                            .and_then(|(_, n)| n.trim().parse::<i64>().ok())
                            .is_some_and(|n| n >= seq)
                })
        };
        let deadline = Instant::now() + WAIT;
        while !past(self.log()) {
            assert!(
                Instant::now() < deadline,
                "no {what} read {account} at seq {seq} or later ({with}):\n{}",
                self.log()
            );
            tokio::time::sleep(Duration::from_millis(20)).await;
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
