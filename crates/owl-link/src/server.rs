//! The background process's half: the socket, each connection on a task of
//! its own, the peer's user id checked, the handshake, then requests
//! handed to a [`Handler`], which holds all the business logic.

use std::fs::{self, Permissions};
use std::future::Future;
use std::io;
use std::os::unix::fs::{FileTypeExt, PermissionsExt};
use std::path::Path;
use std::sync::Arc;
use std::time::Duration;

use serde_json::Value;
use tokio::io::{AsyncWriteExt, BufReader};
use tokio::net::unix::{OwnedReadHalf, OwnedWriteHalf};
use tokio::net::{UnixListener, UnixStream};
use tokio::sync::{mpsc, watch};

use crate::frame::{self, Read};
use crate::message::{
    Answer, ClientLine, Event, Hello, MAX_LINE, PROTOCOL, Problem, Request, ServerLine, StoreAt,
    Unread, Welcome, code,
};

/// Lines waiting to be written to one client. Answers wait for room;
/// events are dropped when it is full (the client reads the change feed
/// from its last `seq` anyway).
const OUTBOX: usize = 256;

/// What the background process does with its clients.
pub trait Handler: Send + Sync + 'static {
    /// The accounts and their stores, for a client that said hello; or
    /// why it is refused.
    fn welcome(&self, hello: &Hello) -> impl Future<Output = Result<Vec<StoreAt>, Problem>> + Send;

    /// A client welcomed: a handler that pushes to clients unasked (a
    /// window told to show itself) keeps it.
    fn joined(&self, _peer: &Peer) {}

    /// A request's answer: its `ok` value, or an error.
    fn request(
        &self,
        peer: &Peer,
        request: Request,
    ) -> impl Future<Output = Result<Value, Problem>> + Send;
}

/// A client that said hello. Cheap to clone; a subscription keeps one to
/// push events.
#[derive(Debug, Clone)]
pub struct Peer {
    hello: Arc<Hello>,
    pid: Option<i32>,
    outbox: mpsc::WeakSender<String>,
    /// Closed when the connection ends.
    alive: watch::Receiver<()>,
}

impl Peer {
    pub fn hello(&self) -> &Hello {
        &self.hello
    }

    /// The client's process, as the kernel says (for logs).
    pub fn pid(&self) -> Option<i32> {
        self.pid
    }

    /// Pushes an event. False when the client is gone, or reads so slowly
    /// that its outbox is full: the event is dropped.
    pub fn push(&self, event: Event) -> bool {
        self.outbox
            .upgrade()
            .is_some_and(|tx| tx.try_send(ServerLine::Event(event).to_line()).is_ok())
    }

    /// Whether the client is gone.
    pub fn is_gone(&self) -> bool {
        self.outbox.upgrade().is_none_or(|tx| tx.is_closed())
    }

    /// Ends when the client's connection has ended: what a client was
    /// given for its connection's life is then forgotten.
    pub async fn left(&self) {
        let mut alive = self.alive.clone();
        while alive.changed().await.is_ok() {}
    }

    /// Whether `other` is this same connection.
    pub fn same(&self, other: &Peer) -> bool {
        Arc::ptr_eq(&self.hello, &other.hello)
    }
}

pub struct Server<H> {
    listener: UnixListener,
    handler: Arc<H>,
    uid: u32,
}

impl<H: Handler> Server<H> {
    /// Binds the socket at `path`, its folder made `0700`. The caller holds
    /// the writer's lock, so a socket left at `path` is a dead process's:
    /// it is replaced. Inside a tokio runtime.
    pub fn bind(path: &Path, handler: H) -> io::Result<Server<H>> {
        if let Some(folder) = path.parent() {
            fs::create_dir_all(folder)?;
            fs::set_permissions(folder, Permissions::from_mode(0o700))?;
        }
        match fs::symlink_metadata(path) {
            Ok(meta) if meta.file_type().is_socket() => fs::remove_file(path)?,
            Ok(_) => {
                return Err(io::Error::new(
                    io::ErrorKind::AlreadyExists,
                    format!("{} is there and is not a socket", path.display()),
                ));
            }
            Err(e) if e.kind() == io::ErrorKind::NotFound => {}
            Err(e) => return Err(e),
        }
        Ok(Server {
            listener: UnixListener::bind(path)?,
            handler: Arc::new(handler),
            uid: rustix::process::getuid().as_raw(),
        })
    }

    /// The user id whose processes are served: this process's by default.
    /// Tests set another to see a stranger refused.
    pub fn serve_uid(mut self, uid: u32) -> Self {
        self.uid = uid;
        self
    }

    /// Serves until the task is dropped, each client on a task of its own:
    /// one client's trouble never reaches another.
    pub async fn run(self) {
        loop {
            match self.listener.accept().await {
                Ok((stream, _)) => {
                    tokio::spawn(connection(stream, self.handler.clone(), self.uid));
                }
                Err(e) => {
                    // Out of file descriptors, most likely: wait a little
                    // rather than spin.
                    tracing::warn!(error = %e, "accepting a client");
                    tokio::time::sleep(Duration::from_millis(100)).await;
                }
            }
        }
    }
}

async fn connection<H: Handler>(stream: UnixStream, handler: Arc<H>, uid: u32) {
    let cred = stream.peer_cred();
    let (read, write) = stream.into_split();
    let (tx, rx) = mpsc::channel(OUTBOX);
    let writer = tokio::spawn(write_all(write, rx));
    // Dropped as this function returns: the peer has left.
    let (_alive, alive) = watch::channel(());
    let end = match cred {
        Ok(cred) if cred.uid() == uid => converse(read, &tx, &*handler, cred.pid(), alive).await,
        Ok(cred) => {
            tracing::warn!(uid = cred.uid(), pid = ?cred.pid(), "a stranger's process refused");
            Some(Problem::new(
                code::NOT_YOURS,
                "This socket serves its user's own programs only.",
            ))
        }
        Err(e) => {
            tracing::warn!(error = %e, "reading a client's credentials");
            None
        }
    };
    if let Some(problem) = end {
        let _ = tx.send(ServerLine::Refused(problem).to_line()).await;
    }
    // The writer ends once every line is written: the peers subscriptions
    // keep hold only weak handles.
    drop(tx);
    let _ = writer.await;
}

async fn write_all(mut write: OwnedWriteHalf, mut rx: mpsc::Receiver<String>) {
    while let Some(line) = rx.recv().await {
        if let Err(e) = frame::write_line(&mut write, &line).await {
            tracing::debug!(error = %e, "a client went away");
            return;
        }
    }
    let _ = write.shutdown().await;
}

/// The handshake, then requests until the client leaves; what to refuse
/// it with, when it is refused.
async fn converse<H: Handler>(
    read: OwnedReadHalf,
    tx: &mpsc::Sender<String>,
    handler: &H,
    pid: Option<i32>,
    alive: watch::Receiver<()>,
) -> Option<Problem> {
    let mut reader = BufReader::new(read);
    let mut buf = Vec::new();
    let hello = match next(&mut reader, &mut buf).await {
        Ok(Some(line)) => match ClientLine::parse_hello(&line) {
            Ok(hello) => hello,
            Err(problem) => {
                tracing::info!(pid, code = problem.code, "a client refused at hello");
                return Some(problem);
            }
        },
        Ok(None) => return None,
        Err(problem) => return Some(problem),
    };
    let accounts = match handler.welcome(&hello).await {
        Ok(accounts) => accounts,
        Err(problem) => return Some(problem),
    };
    let welcome = Welcome {
        protocol: PROTOCOL,
        version: crate::message::version().to_owned(),
        accounts,
    };
    if tx
        .send(ServerLine::Welcome(welcome).to_line())
        .await
        .is_err()
    {
        return None;
    }
    let peer = Peer {
        hello: Arc::new(hello),
        pid,
        outbox: tx.downgrade(),
        alive,
    };
    // Before this task yields, so before the writer writes the welcome:
    // a client that read its welcome is known, and no event comes first.
    handler.joined(&peer);
    loop {
        let line = match next(&mut reader, &mut buf).await {
            Ok(Some(line)) => line,
            Ok(None) => return None,
            Err(problem) => return Some(problem),
        };
        let answer = match ClientLine::parse_request(&line) {
            Ok((id, request)) => Answer {
                id,
                outcome: handler.request(&peer, request).await,
            },
            Err(Unread::Answer { id, problem }) => Answer {
                id,
                outcome: Err(problem),
            },
            Err(Unread::Fatal(problem)) => return Some(problem),
        };
        let id = answer.id;
        let mut line = ServerLine::Answer(answer).to_line();
        if line.len() > MAX_LINE {
            // Never a line the client would refuse: the answer is the
            // background process's bug, said as one.
            tracing::error!(bytes = line.len(), "an answer over 1 MiB, not sent");
            line = ServerLine::Answer(Answer {
                id,
                outcome: Err(Problem::new(
                    code::ANSWER_TOO_LONG,
                    "The answer would be longer than 1 MiB: ask for fewer.",
                )),
            })
            .to_line();
        }
        if tx.send(line).await.is_err() {
            return None;
        }
    }
}

/// The next line; `None` when the client left; the problem that closes the
/// connection otherwise.
async fn next(
    reader: &mut BufReader<OwnedReadHalf>,
    buf: &mut Vec<u8>,
) -> Result<Option<String>, Problem> {
    match frame::read_line(reader, buf).await {
        Ok(Read::Line(line)) => Ok(Some(line)),
        Ok(Read::Closed) => Ok(None),
        Ok(Read::TooLong) => {
            tracing::warn!("a client's line over 1 MiB: closed");
            Err(Problem::new(
                code::LINE_TOO_LONG,
                "A line longer than 1 MiB: the connection is closed.",
            ))
        }
        Err(e) if e.kind() == io::ErrorKind::InvalidData => Err(Problem::new(
            code::BAD_LINE,
            "A line that is not UTF-8: the connection is closed.",
        )),
        Err(e) => {
            tracing::debug!(error = %e, "reading a client");
            Ok(None)
        }
    }
}
