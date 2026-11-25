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
