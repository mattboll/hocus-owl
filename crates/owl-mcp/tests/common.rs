//! What the MCP server's tests share: a sandbox with a configuration and
//! stores of invented mail, the background process and `hocus-owl mcp`
//! started from `cargo programs`' build, and an MCP client as an agent
//! drives it (spike 11): the server a child process, tools called by name
//! with JSON arguments.

use std::fs::{self, File};
use std::io;
use std::num::NonZeroU32;
use std::os::unix::process::CommandExt;
use std::path::PathBuf;
use std::process::Stdio;
use std::time::{Duration, Instant};

use owl_bench::{Helper, Sandbox};
use owl_config::Paths;
use owl_link::{Client, Hello, PROTOCOL};
use owl_store::{Fetch, Options, Store};
use owl_types::{AccountId, AgentName, GmMsgId, LocalId, Origin, Uid, UidValidity};
use rmcp::model::{CallToolRequestParams, CallToolResult};
use rmcp::service::RunningService;
use rmcp::transport::TokioChildProcess;
use rmcp::{RoleClient, ServiceExt};
use rustix::process::{
    Pid, Signal, getpid, getppid, kill_process, set_parent_process_death_signal,
};
use serde_json::Value;

/// How long a program has to start, or to stop.
pub const WAIT: Duration = Duration::from_secs(10);
const ALL_MAIL: &str = "[Gmail]/All Mail";

pub fn id(name: &str) -> AccountId {
    AccountId::try_from(name.to_owned()).unwrap()
}

pub struct Bench {
    pub sandbox: Sandbox,
    pub paths: Paths,
}

impl Bench {
    pub fn new() -> Bench {
        let sandbox = Sandbox::new();
        let paths = Paths::from_lookup(|name| sandbox.var(name)).unwrap();
        Bench { sandbox, paths }
    }

    pub fn write_config(&self, text: &str) {
        let path = self.paths.config_file();
        fs::create_dir_all(path.parent().unwrap()).unwrap();
        fs::write(&path, text).unwrap();
    }

    pub fn store_dir(&self, account: &str) -> PathBuf {
        self.paths.store_dir(&id(account))
    }

    /// The background process with these variables added to the
    /// sandbox's, once its socket answers.
    pub async fn daemon(&self, n: u32, vars: &[(&str, &str)]) -> Daemon {
        let log = self.sandbox.root().join(format!("daemon-{n}.log"));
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
            if Client::connect(&daemon.socket, hello(Origin::Cli))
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

    /// `hocus-owl mcp --agent secretary`, as an agent starts it.
    pub async fn mcp(&self) -> Mcp {
        let log = self.sandbox.root().join("mcp.log");
        let mut command = self.sandbox.ours("hocus-owl");
        command.args(["mcp", "--agent", "secretary"]);
        let parent = getpid();
        // SAFETY: between fork and exec the closure only makes two system
        // calls and builds an error from a raw code: nothing allocates or
        // takes a lock that another thread could hold.
        unsafe {
            command.pre_exec(move || {
                set_parent_process_death_signal(Some(Signal::KILL))?;
                if getppid() != Some(parent) {
                    return Err(io::Error::from(rustix::io::Errno::SRCH));
                }
                Ok(())
            });
        }
        let (child, _) = TokioChildProcess::builder(tokio::process::Command::from(command))
            .stderr(File::create(&log).unwrap())
            .spawn()
            .expect("hocus-owl mcp starts");
        let client = ()
            .serve(child)
            .await
            .unwrap_or_else(|e| panic!("no MCP session: {e}\n{}", read(&log)));
        Mcp { client, log }
    }
}

pub fn hello(client: Origin) -> Hello {
    Hello {
        protocol: PROTOCOL,
        client,
        agent: (client == Origin::Mcp).then(|| AgentName::new("secretary").unwrap()),
    }
}

fn read(path: &PathBuf) -> String {
    fs::read_to_string(path).unwrap_or_default()
}

/// A background process this test started, stopped by its PID.
pub struct Daemon {
    pub helper: Helper,
    log: PathBuf,
    socket: PathBuf,
}

impl Daemon {
    pub fn log(&self) -> String {
        read(&self.log)
    }

    pub async fn connect(&self, client: Origin) -> Client {
        Client::connect(&self.socket, hello(client))
            .await
            .unwrap_or_else(|e| panic!("cannot connect: {e}\n{}", self.log()))
    }

    pub fn signal(&self, signal: Signal) {
        let pid = Pid::from_raw(self.helper.pid() as i32).unwrap();
        kill_process(pid, signal).unwrap();
    }

    /// Asked to stop, by its PID; returns once it has.
    pub async fn stop(mut self) {
        let pid = Pid::from_raw(self.helper.pid() as i32).unwrap();
        kill_process(pid, Signal::TERM).unwrap();
        let deadline = Instant::now() + WAIT;
        while self.helper.ended().is_none() {
            assert!(
                Instant::now() < deadline,
                "the daemon does not end:\n{}",
                self.log()
            );
            tokio::time::sleep(Duration::from_millis(10)).await;
        }
    }
}

/// The agent's side of an MCP session.
pub struct Mcp {
    client: RunningService<RoleClient, ()>,
    log: PathBuf,
}

/// A tool's answer: whether it succeeded, its text, and the text as JSON
/// when it is.
pub struct Said {
    pub ok: bool,
    pub text: String,
    pub json: Value,
}

impl Mcp {
    pub fn client(&self) -> &RunningService<RoleClient, ()> {
        &self.client
    }

    /// What the server said on stderr.
    pub fn log(&self) -> String {
        read(&self.log)
    }

    pub async fn call(&self, tool: &str, args: Value) -> Said {
        let result: CallToolResult = self
            .client
            .call_tool(
                CallToolRequestParams::new(tool.to_owned())
                    .with_arguments(args.as_object().cloned().unwrap_or_default()),
            )
            .await
            .unwrap_or_else(|e| panic!("{tool} failed as a protocol error: {e}\n{}", self.log()));
        assert_eq!(result.content.len(), 1, "one block a answer: {result:?}");
        let text = result.content[0]
            .as_text()
            .map(|t| t.text.clone())
            .unwrap_or_else(|| panic!("not a text block: {result:?}"));
        Said {
            ok: result.is_error != Some(true),
            json: serde_json::from_str(&text).unwrap_or(Value::Null),
            text,
        }
    }

    /// `tool` answered, as JSON.
    pub async fn answer(&self, tool: &str, args: Value) -> Value {
        let said = self.call(tool, args).await;
        assert!(said.ok, "{tool} refused: {}\n{}", said.text, self.log());
        assert!(!said.json.is_null(), "{tool}: not JSON: {}", said.text);
        said.json
    }

    /// `tool` refused, in these words.
    pub async fn refused(&self, tool: &str, args: Value) -> String {
        let said = self.call(tool, args).await;
        assert!(!said.ok, "{tool} answered: {}", said.text);
        said.text
    }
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

    /// `raw`, alone in its Gmail conversation.
    pub fn put(&mut self, raw: &[u8]) -> LocalId {
        self.n += 1;
        let n = self.n;
        let fetch = Fetch {
            mailbox: ALL_MAIL.to_owned(),
            uidvalidity: 7,
            uid: n,
            day: "2026-09-21".to_owned(),
        };
        let mut message = owl_sync::whole(raw, 1_790_000_000 + i64::from(n) * 3_600, fetch);
        message.gm_msgid = Some(GmMsgId(1_790_000_000_000_000_000 + u64::from(n)));
        message.gm_thrid = Some(1_790_000_000_000_000_000 + u64::from(n));
        message.locations = vec![Uid {
            mailbox: ALL_MAIL.to_owned(),
            validity: UidValidity(NonZeroU32::new(7).unwrap()),
            uid: NonZeroU32::new(n).unwrap(),
        }];
        message.labels = vec!["\\Inbox".to_owned()];
        self.store.put(&message).unwrap().id()
    }

    /// Every message checked under today's rules, `apart` set apart as a
    /// secret (what the writer's check decides as it stores).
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

/// The journal's records in an account's store, read as readers read it.
pub fn journal(bench: &Bench, account: &str) -> i64 {
    let db = rusqlite::Connection::open_with_flags(
        bench.store_dir(account).join("store.sqlite"),
        rusqlite::OpenFlags::SQLITE_OPEN_READ_ONLY,
    )
    .unwrap();
    db.query_row("SELECT count(*) FROM journal", [], |r| r.get(0))
        .unwrap()
}

pub fn crlf(text: &str) -> Vec<u8> {
    text.replace("\r\n", "\n")
        .replace('\n', "\r\n")
        .into_bytes()
}
