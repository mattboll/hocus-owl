//! The two halves over a real socket in the bench's sandbox: the
//! handshake, events, and what is refused without harm to other clients.

use std::path::PathBuf;
use std::sync::{Arc, Mutex};
use std::time::Duration;

use owl_bench::Sandbox;
use owl_config::Paths;
use owl_link::{
    AccountRequest, CallError, Client, Event, GestureRequest, Handler, Hello, LinkError, MAX_LINE,
    PROTOCOL, Peer, Problem, Read, ReadingRequest, Request, Server, Speaker, StoreAt, VERSION,
    WindowRequest, read_line, write_line,
};
use owl_types::{AccountId, AgentName, Origin};
use serde_json::{Value, json};
use tokio::io::{AsyncWriteExt, BufReader};
use tokio::net::UnixStream;
use tokio::net::unix::{OwnedReadHalf, OwnedWriteHalf};
use tokio::time::timeout;

const WAIT: Duration = Duration::from_secs(5);

fn travail() -> AccountId {
    AccountId::try_from("travail".to_owned()).unwrap()
}

/// A handler of the test's own: fixed answers, and the subscribers kept
/// for the test to push to.
#[derive(Clone, Default)]
struct Toy {
    subscribers: Arc<Mutex<Vec<Peer>>>,
}

impl Handler for Toy {
    async fn welcome(&self, _: &Hello) -> Result<Vec<StoreAt>, Problem> {
        Ok(vec![StoreAt {
            id: travail(),
            store: PathBuf::from("/data/travail/store.sqlite"),
        }])
    }

    async fn request(&self, peer: &Peer, request: Request) -> Result<Value, Problem> {
        match request {
            Request::Window(WindowRequest::Status) => Ok(json!({"accounts": [{
                "id": "travail", "name": "Travail", "state": "ready",
                "messages": 3, "size": 12000,
            }]})),
            Request::Window(WindowRequest::Subscribe { .. }) => {
                self.subscribers.lock().unwrap().push(peer.clone());
                Ok(json!({"seq": 7}))
            }
            Request::Gesture(GestureRequest::Gesture { .. }) => Ok(json!({"journal": 88})),
            Request::Account(AccountRequest::Check { .. }) => Ok(json!({
                "messages": 3, "good_files": 3, "altered_files": 0, "damaged": [],
            })),
            Request::Gesture(GestureRequest::Undo { .. }) => Err(Problem::new(
                "nothing_to_undo",
                "Nothing to undo in Travail.",
            )),
            // An answer no line can hold.
            Request::Reading(ReadingRequest::Accounts) => {
                Ok(json!({"accounts": "x".repeat(2 << 20)}))
            }
            _ => Err(Problem::new("not_here", "Not in this test.")),
        }
    }
}

struct Bench {
    _sandbox: Sandbox,
    socket: PathBuf,
    toy: Toy,
}

/// The server on the sandbox's socket, on this test's runtime.
fn serve(uid: Option<u32>) -> Bench {
    let sandbox = Sandbox::new();
    let socket = Paths::from_lookup(|name| sandbox.var(name))
        .unwrap()
        .socket();
    let toy = Toy::default();
    let mut server = Server::bind(&socket, toy.clone()).unwrap();
    if let Some(uid) = uid {
        server = server.serve_uid(uid);
    }
    tokio::spawn(server.run());
    Bench {
        _sandbox: sandbox,
        socket,
        toy,
    }
}

fn hello(client: Origin, agent: Option<&str>) -> Hello {
    Hello::new(match (client, agent) {
        (Origin::Mcp, Some(agent)) => Speaker::Mcp {
            agent: AgentName::new(agent).unwrap(),
        },
        (Origin::Window, None) => Speaker::Window,
        (Origin::Cli, None) => Speaker::Cli,
        _ => panic!("only an MCP server names an agent"),
    })
}

/// A client speaking raw lines, to send what ours never would.
struct Raw {
    reader: BufReader<OwnedReadHalf>,
    write: OwnedWriteHalf,
    buf: Vec<u8>,
}

impl Raw {
    async fn connect(bench: &Bench) -> Raw {
        let (read, write) = UnixStream::connect(&bench.socket)
            .await
            .unwrap()
            .into_split();
        Raw {
            reader: BufReader::new(read),
            write,
            buf: Vec::new(),
        }
    }

    async fn send(&mut self, line: &str) {
        write_line(&mut self.write, line).await.unwrap();
    }

    /// The next line as JSON; `None` once the server closed.
    async fn line(&mut self) -> Option<Value> {
        match timeout(WAIT, read_line(&mut self.reader, &mut self.buf))
            .await
            .expect("no answer within 5 s")
            .unwrap()
        {
            Read::Line(line) => Some(serde_json::from_str(&line).unwrap()),
            Read::Closed => None,
            Read::TooLong => panic!("a line over 1 MiB from the server"),
        }
    }

    async fn hello(bench: &Bench) -> Raw {
        let mut raw = Raw::connect(bench).await;
        raw.send(r#"{"hello": {"protocol": 1, "client": "cli"}}"#)
            .await;
        assert!(raw.line().await.unwrap().get("welcome").is_some());
        raw
    }
}

#[tokio::test(flavor = "current_thread")]
async fn the_handshake_then_requests_answers_and_events() {
    let bench = serve(None);
    let client = Client::connect(&bench.socket, hello(Origin::Mcp, Some("secretaire")))
        .await
        .unwrap();
    let welcome = client.welcome();
    assert_eq!(welcome.protocol, PROTOCOL);
    assert_eq!(welcome.version, VERSION);
    assert_eq!(welcome.accounts[0].id, travail());

    let status = client.status().await.unwrap();
    assert_eq!(status.accounts[0].name, "Travail");
    let gesture = owl_types::Gesture::on_messages(
        owl_types::GestureKind::Archive,
        vec![owl_types::LocalId(1)],
    );
    assert_eq!(
        client.gesture(travail(), gesture).await.unwrap().journal,
        88
    );
    let Err(CallError::Answer(problem)) = client.undo(travail()).await else {
        panic!("the error is not an answer");
    };
    assert_eq!(problem.code, "nothing_to_undo");
    assert_eq!(problem.words, "Nothing to undo in Travail.");

    assert_eq!(client.subscribe(travail(), 0).await.unwrap().seq, 7);
    let peer = bench.toy.subscribers.lock().unwrap()[0].clone();
    assert_eq!(
        peer.hello().agent().map(AgentName::as_str),
        Some("secretaire")
    );
    let changed = Event::Changed {
        account: travail(),
        seq: 8,
        kinds: owl_link::Kinds::all(),
    };
    assert!(peer.push(changed.clone()));
    assert_eq!(
        timeout(WAIT, client.next_event()).await.unwrap(),
        Some(changed)
    );

    drop(client);
    timeout(WAIT, async {
        while !peer.is_gone() {
            tokio::time::sleep(Duration::from_millis(5)).await;
        }
    })
    .await
    .expect("the server still holds a client that left");
    assert!(!peer.push(Event::Changed {
        account: travail(),
        seq: 9,
        kinds: owl_link::Kinds::all(),
    }));
}

#[tokio::test(flavor = "current_thread")]
async fn another_protocol_number_is_refused_with_its_words() {
    let bench = serve(None);
    let mut raw = Raw::connect(&bench).await;
    raw.send(r#"{"hello": {"protocol": 2, "client": "window"}}"#)
        .await;
    assert_eq!(
        raw.line().await,
        Some(json!({"refused": {
            "code": "protocol",
            "words": "The background process is another version of Hocus Owl; restart it.",
        }}))
    );
    assert_eq!(raw.line().await, None, "the connection is closed");
    // An agent's MCP server is told to restart its session (daily-use.md,
    // section 3.7).
    let mut raw = Raw::connect(&bench).await;
    raw.send(r#"{"hello": {"protocol": 2, "client": "mcp", "agent": "secretary"}}"#)
        .await;
    assert_eq!(
        raw.line().await,
        Some(json!({"refused": {
            "code": "protocol",
            "words": "Another version of Hocus Owl runs: restart your agent's session.",
        }}))
    );

    let mut newer = hello(Origin::Window, None);
    newer.protocol = 2;
    let Err(LinkError::Refused(problem)) = Client::connect(&bench.socket, newer).await else {
        panic!("not refused");
    };
    assert_eq!(problem.code, "protocol");
    // Others still get in.
    Client::connect(&bench.socket, hello(Origin::Window, None))
        .await
        .unwrap();
}

#[tokio::test(flavor = "current_thread")]
async fn an_over_long_line_closes_that_client_only() {
    let bench = serve(None);
    let other = Client::connect(&bench.socket, hello(Origin::Window, None))
        .await
        .unwrap();
    let mut raw = Raw::hello(&bench).await;
    raw.write
        .write_all(&vec![b'x'; MAX_LINE + 1])
        .await
        .unwrap();
    let refused = raw.line().await.unwrap();
    assert_eq!(refused["refused"]["code"], "line_too_long");
    assert_eq!(raw.line().await, None, "the connection is closed");

    assert_eq!(other.status().await.unwrap().accounts.len(), 1);
    Client::connect(&bench.socket, hello(Origin::Cli, None))
        .await
        .unwrap();
    // A line of exactly 1 MiB is taken.
    let mut raw = Raw::hello(&bench).await;
    let padding = "x".repeat(MAX_LINE - r#"{"id":5,"req":"status","pad":""}"#.len());
    raw.send(&format!(r#"{{"id":5,"req":"status","pad":"{padding}"}}"#))
        .await;
    assert_eq!(raw.line().await.unwrap()["id"], 5);
}

/// The background process never sends a line its clients would refuse:
/// an answer over 1 MiB becomes an error, and the connection goes on.
#[tokio::test(flavor = "current_thread")]
async fn an_answer_over_a_mib_is_an_error_not_a_line() {
    let bench = serve(None);
    let client = Client::connect(&bench.socket, hello(Origin::Cli, None))
        .await
        .unwrap();
    let Err(CallError::Answer(problem)) = client.accounts().await else {
        panic!("the error is not an answer");
    };
    assert_eq!(problem.code, "answer_too_long");
    assert_eq!(client.status().await.unwrap().accounts[0].name, "Travail");
}

#[tokio::test(flavor = "current_thread")]
async fn an_unknown_request_is_answered_and_unknown_fields_ignored() {
    let bench = serve(None);
    let mut raw = Raw::connect(&bench).await;
    raw.send(r#"{"hello": {"protocol": 1, "client": "cli", "theme": "dark"}, "sent": 1}"#)
        .await;
    assert!(raw.line().await.unwrap().get("welcome").is_some());
    raw.send(r#"{"id": 3, "req": "send_later", "account": "travail"}"#)
        .await;
    let answer = raw.line().await.unwrap();
    assert_eq!(answer["id"], 3);
    assert_eq!(answer["error"]["code"], "unknown_request");
    // The connection goes on.
    raw.send(r#"{"id": 4, "req": "status", "verbose": true}"#)
        .await;
    let answer = raw.line().await.unwrap();
    assert_eq!(answer["id"], 4);
    assert_eq!(answer["ok"]["accounts"][0]["id"], "travail");
}

#[tokio::test(flavor = "current_thread")]
async fn another_user_s_process_is_refused() {
    let me = rustix::process::getuid().as_raw();
    let bench = serve(Some(me.wrapping_add(1)));
    // Refused before its hello is read: nothing sent, so the close comes
    // as an end of file, not a reset.
    let mut raw = Raw::connect(&bench).await;
    let refused = raw.line().await.unwrap();
    assert_eq!(refused["refused"]["code"], "not_yours");
    assert_eq!(raw.line().await, None);
}

/// A line the client cannot read ends its connection, though the server
/// is still there: a call made after fails at once, rather than waiting
/// for an answer nothing reads.
#[tokio::test(flavor = "current_thread")]
async fn a_call_after_the_link_ended_fails_at_once() {
    let sandbox = Sandbox::new();
    let socket = Paths::from_lookup(|name| sandbox.var(name))
        .unwrap()
        .socket();
    std::fs::create_dir_all(socket.parent().unwrap()).unwrap();
    let listener = tokio::net::UnixListener::bind(&socket).unwrap();
    let server = tokio::spawn(async move {
        let (stream, _) = listener.accept().await.unwrap();
        let (read, mut write) = stream.into_split();
        let mut reader = BufReader::new(read);
        let mut buf = Vec::new();
        read_line(&mut reader, &mut buf).await.unwrap();
        let welcome =
            json!({"welcome": {"protocol": PROTOCOL, "version": VERSION, "accounts": []}});
        write_line(&mut write, &welcome.to_string()).await.unwrap();
        write_line(&mut write, "not a line of ours").await.unwrap();
        // Reads what comes, never answers, never closes.
        while let Ok(Read::Line(_)) = read_line(&mut reader, &mut buf).await {}
        write
    });
    let client = Client::connect(&socket, hello(Origin::Cli, None))
        .await
        .unwrap();
    timeout(WAIT, async {
        while !client.is_closed() {
            tokio::time::sleep(Duration::from_millis(10)).await;
        }
    })
    .await
    .expect("the connection ends at the line it cannot read");
    let call = timeout(WAIT, client.status())
        .await
        .expect("the call fails at once");
    assert!(
        matches!(call, Err(CallError::Link(LinkError::Closed))),
        "{call:?}"
    );
    server.abort();
}
