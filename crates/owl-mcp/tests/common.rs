//! What the MCP server's tests share: owl-harness's sandbox, stores and
//! background process, with `hocus-owl mcp` started from `cargo programs`'
//! build and an MCP client as an agent drives it (spike 11): the server a
//! child process, tools called by name with JSON arguments.

use std::fs::{self, File};
use std::path::PathBuf;
use std::time::{Duration, Instant};

use owl_bench::die_with_parent;
use rmcp::model::{CallToolRequestParams, CallToolResult};
use rmcp::service::RunningService;
use rmcp::transport::TokioChildProcess;
use rmcp::{RoleClient, ServiceExt};
use serde_json::Value;

pub use owl_harness::{Bench, Daemon, Seeder, crlf, id};

/// How long a gesture's answer waits for the server here: shorter than
/// the spec's 5 s, so that a "waiting" answer does not cost the suite 5 s,
/// and long enough that a gesture the bench's server takes is "done".
pub const WAIT_FOR_SERVER: Duration = Duration::from_secs(2);

/// `hocus-owl mcp --agent secretary`, as an agent starts it.
pub async fn start_mcp(bench: &Bench) -> Mcp {
    let log = bench.sandbox.root().join("mcp.log");
    let mut command = bench.sandbox.ours("hocus-owl");
    command.args(["mcp", "--agent", "secretary"]);
    command.env(
        "OWL_TEST_WAIT_FOR_SERVER_MS",
        WAIT_FOR_SERVER.as_millis().to_string(),
    );
    die_with_parent(&mut command);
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

fn read(path: &PathBuf) -> String {
    fs::read_to_string(path).unwrap_or_default()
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

    /// Waits until the server's log says `words`.
    pub async fn logged(&self, words: &str) {
        let deadline = Instant::now() + Duration::from_secs(30);
        while !self.log().contains(words) {
            assert!(
                Instant::now() < deadline,
                "the MCP server never said \"{words}\":\n{}",
                self.log()
            );
            tokio::time::sleep(Duration::from_millis(20)).await;
        }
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
