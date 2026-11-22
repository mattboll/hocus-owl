//! A client's half: the window, the MCP server and `hocus-owl` connect,
//! say hello, then ask; answers come back by `id`, events in between.

use std::collections::HashMap;
use std::fmt;
use std::io;
use std::path::Path;
use std::sync::atomic::{AtomicU64, Ordering};
use std::sync::{Arc, Mutex};

use owl_config::{Presence, SignInMethod};
use owl_types::{AccountId, AgentsRead, Gesture};
use serde::de::DeserializeOwned;
use serde_json::Value;
use tokio::io::BufReader;
use tokio::net::UnixStream;
use tokio::net::unix::{OwnedReadHalf, OwnedWriteHalf};
use tokio::sync::{mpsc, oneshot};
use tokio::task::JoinHandle;

use crate::frame::{self, Read};
use crate::message::{
    AddAccountAnswer, AppPassword, CheckAnswer, ClientLine, CopyAction, CopyAnswer, Event,
    GestureAnswer, Hello, PROTOCOL, Problem, Request, ServerLine, SetApartAnswer, StartCopyAnswer,
    StatusAnswer, SubscribeAnswer, UndoAnswer, Welcome, answer_as,
};
use crate::reading::{
    AccountsAnswer, AgentsRightsAnswer, AttachmentTextAnswer, AttachmentsAnswer, ChangesAnswer,
    ConversationAnswer, SearchAnswer, SetApartListAnswer,
};

/// Events waiting to be read; past this, new ones are dropped (the change
/// feed is read again from the last `seq` anyway).
const EVENTS: usize = 256;

/// Why the link failed.
#[derive(Debug)]
pub enum LinkError {
    Io(io::Error),
    /// The background process refused this client, or closed it, and
    /// why; or it speaks another protocol.
    Refused(Problem),
    /// The connection ended.
    Closed,
    /// A line from the background process that does not read.
    BadLine(String),
}

impl fmt::Display for LinkError {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            LinkError::Io(e) => write!(f, "the background process cannot be reached: {e}"),
            LinkError::Refused(problem) => problem.fmt(f),
            LinkError::Closed => f.write_str("the background process closed the connection"),
            LinkError::BadLine(e) => {
                write!(f, "the background process said something unreadable: {e}")
            }
        }
    }
}

impl std::error::Error for LinkError {}

/// Why a request got no answer of its kind.
#[derive(Debug)]
pub enum CallError {
    /// The background process's answer: an error with its code and words.
    Answer(Problem),
    Link(LinkError),
}

impl fmt::Display for CallError {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            CallError::Answer(problem) => problem.fmt(f),
            CallError::Link(e) => e.fmt(f),
        }
    }
}

impl std::error::Error for CallError {}

type Pending = Arc<Mutex<HashMap<u64, oneshot::Sender<Result<Value, Problem>>>>>;

pub struct Client {
    write: tokio::sync::Mutex<OwnedWriteHalf>,
    next_id: AtomicU64,
    pending: Pending,
    events: tokio::sync::Mutex<mpsc::Receiver<Event>>,
    /// Why the connection ended, once it has.
    ended: Arc<Mutex<Option<Problem>>>,
    reader: JoinHandle<()>,
    welcome: Welcome,
}

impl Client {
    /// Connects to the socket at `path` and says hello. Inside a tokio
    /// runtime.
    pub async fn connect(path: &Path, hello: Hello) -> Result<Client, LinkError> {
        let stream = UnixStream::connect(path).await.map_err(LinkError::Io)?;
        let (read, mut write) = stream.into_split();
        frame::write_line(&mut write, &ClientLine::Hello(hello).to_line())
            .await
            .map_err(LinkError::Io)?;
        let mut reader = BufReader::new(read);
        let mut buf = Vec::new();
        let welcome = loop {
            match read_server_line(&mut reader, &mut buf).await? {
                Some(ServerLine::Welcome(welcome)) => break welcome,
                Some(ServerLine::Refused(problem)) => return Err(LinkError::Refused(problem)),
                Some(_) => return Err(LinkError::BadLine("no welcome first".to_owned())),
                None => continue,
            }
        };
        if welcome.protocol != PROTOCOL {
            return Err(LinkError::Refused(Problem::protocol()));
        }
        let pending: Pending = Arc::default();
        let ended = Arc::default();
        let (tx, rx) = mpsc::channel(EVENTS);
        let reader = tokio::spawn(read_all(reader, pending.clone(), tx, Arc::clone(&ended)));
        Ok(Client {
            write: tokio::sync::Mutex::new(write),
            next_id: AtomicU64::new(1),
            pending,
            events: tokio::sync::Mutex::new(rx),
            ended,
            reader,
            welcome,
        })
    }

    pub fn welcome(&self) -> &Welcome {
        &self.welcome
    }

    /// The connection has ended: every call on it fails. A client that
    /// lives long (the MCP server) connects again instead.
    pub fn is_closed(&self) -> bool {
        self.reader.is_finished()
    }

    /// Any request; its `ok` value as it came.
    pub async fn call(&self, request: Request) -> Result<Value, CallError> {
        let id = self.next_id.fetch_add(1, Ordering::Relaxed);
        let (tx, rx) = oneshot::channel();
        lock(&self.pending).insert(id, tx);
        let line = ClientLine::Request { id, request }.to_line();
        let sent = frame::write_line(&mut *self.write.lock().await, &line).await;
        if let Err(e) = sent {
            lock(&self.pending).remove(&id);
            return Err(CallError::Link(LinkError::Io(e)));
        }
        match rx.await {
            Ok(Ok(value)) => Ok(value),
            Ok(Err(problem)) => Err(CallError::Answer(problem)),
            Err(_) => Err(CallError::Link(match lock(&self.ended).clone() {
                Some(problem) => LinkError::Refused(problem),
                None => LinkError::Closed,
            })),
        }
    }

    async fn typed<T: DeserializeOwned>(&self, request: Request) -> Result<T, CallError> {
        let value = self.call(request).await?;
        answer_as(value).map_err(|e| CallError::Link(LinkError::BadLine(e)))
    }

    pub async fn status(&self) -> Result<StatusAnswer, CallError> {
        self.typed(Request::Status).await
    }

    pub async fn gesture(
        &self,
        account: AccountId,
        gesture: Gesture,
    ) -> Result<GestureAnswer, CallError> {
        self.typed(Request::Gesture { account, gesture }).await
    }

    pub async fn undo(&self, account: AccountId) -> Result<UndoAnswer, CallError> {
        self.typed(Request::Undo { account }).await
    }

    pub async fn subscribe(
        &self,
        account: AccountId,
        after: i64,
    ) -> Result<SubscribeAnswer, CallError> {
        self.typed(Request::Subscribe { account, after }).await
    }

    pub async fn check(&self, account: AccountId) -> Result<CheckAnswer, CallError> {
        self.typed(Request::Check { account }).await
    }

    pub async fn add_account(
        &self,
        name: &str,
        address: &str,
        sign_in: SignInMethod,
        presence: Presence,
        app_password: Option<AppPassword>,
    ) -> Result<AddAccountAnswer, CallError> {
        self.typed(Request::AddAccount {
            name: name.to_owned(),
            address: address.to_owned(),
            sign_in,
            presence,
            app_password,
        })
        .await
    }

    pub async fn start_copy(&self, account: AccountId) -> Result<StartCopyAnswer, CallError> {
        self.typed(Request::StartCopy { account }).await
    }

    pub async fn copy(
        &self,
        account: AccountId,
        action: CopyAction,
    ) -> Result<CopyAnswer, CallError> {
        self.typed(Request::Copy { account, action }).await
    }

    /// Sets `conversation` apart for agents, or brings it back.
    pub async fn set_apart(
        &self,
        account: AccountId,
        conversation: &str,
        on: bool,
    ) -> Result<SetApartAnswer, CallError> {
        self.typed(Request::SetApart {
            account,
            conversation: conversation.to_owned(),
            on,
        })
        .await
    }

    /// What is set apart for agents in `account`, a page from `cursor` on.
    pub async fn set_apart_list(
        &self,
        account: AccountId,
        cursor: Option<String>,
    ) -> Result<SetApartListAnswer, CallError> {
        self.typed(Request::SetApartList { account, cursor }).await
    }

    pub async fn accounts(&self) -> Result<AccountsAnswer, CallError> {
        self.typed(Request::Accounts).await
    }

    /// `account` is an id, or `all`.
    pub async fn search(
        &self,
        account: &str,
        query: &str,
        limit: Option<u32>,
        cursor: Option<String>,
    ) -> Result<SearchAnswer, CallError> {
        self.typed(Request::Search {
            account: account.to_owned(),
            query: query.to_owned(),
            limit,
            cursor,
        })
        .await
    }

    pub async fn conversation(
        &self,
        account: &str,
        conversation: &str,
        cursor: Option<String>,
    ) -> Result<ConversationAnswer, CallError> {
        self.typed(Request::Conversation {
            account: account.to_owned(),
            conversation: conversation.to_owned(),
            cursor,
        })
        .await
    }

    /// Of a query's messages, or a conversation's: give one of the two.
    pub async fn attachments(
        &self,
        account: &str,
        query: Option<&str>,
        conversation: Option<&str>,
        limit: Option<u32>,
        cursor: Option<String>,
    ) -> Result<AttachmentsAnswer, CallError> {
        self.typed(Request::Attachments {
            account: account.to_owned(),
            query: query.map(str::to_owned),
            conversation: conversation.map(str::to_owned),
            limit,
            cursor,
        })
        .await
    }

    pub async fn attachment_text(
        &self,
        account: &str,
        attachment: i64,
        offset: u64,
    ) -> Result<AttachmentTextAnswer, CallError> {
        self.typed(Request::AttachmentText {
            account: account.to_owned(),
            attachment,
            offset,
        })
        .await
    }

    pub async fn changes(
        &self,
        account: Option<&str>,
        cursor: Option<String>,
    ) -> Result<ChangesAnswer, CallError> {
        self.typed(Request::Changes {
            account: account.map(str::to_owned),
            cursor,
        })
        .await
    }

    pub async fn set_agents_rights(
        &self,
        account: &str,
        read: AgentsRead,
    ) -> Result<AgentsRightsAnswer, CallError> {
        self.typed(Request::SetAgentsRights {
            account: account.to_owned(),
            read,
        })
        .await
    }

    /// The next event; `None` once the connection has ended.
    pub async fn next_event(&self) -> Option<Event> {
        self.events.lock().await.recv().await
    }
}

impl Drop for Client {
    fn drop(&mut self) {
        self.reader.abort();
    }
}

fn lock<T>(mutex: &Mutex<T>) -> std::sync::MutexGuard<'_, T> {
    // Nothing panics while holding these locks; a poisoned one still holds
    // good data.
    mutex.lock().unwrap_or_else(|e| e.into_inner())
}

/// `None` for an event this program does not know.
async fn read_server_line(
    reader: &mut BufReader<OwnedReadHalf>,
    buf: &mut Vec<u8>,
) -> Result<Option<ServerLine>, LinkError> {
    match frame::read_line(reader, buf).await {
        Ok(Read::Line(line)) => ServerLine::parse(&line).map_err(LinkError::BadLine),
        Ok(Read::TooLong) => Err(LinkError::BadLine("a line over 1 MiB".to_owned())),
        Ok(Read::Closed) => Err(LinkError::Closed),
        Err(e) => Err(LinkError::Io(e)),
    }
}

async fn read_all(
    mut reader: BufReader<OwnedReadHalf>,
    pending: Pending,
    events: mpsc::Sender<Event>,
    ended: Arc<Mutex<Option<Problem>>>,
) {
    let mut buf = Vec::new();
    loop {
        match read_server_line(&mut reader, &mut buf).await {
            Ok(Some(ServerLine::Answer(answer))) => {
                if let Some(tx) = lock(&pending).remove(&answer.id) {
                    let _ = tx.send(answer.outcome);
                }
            }
            Ok(Some(ServerLine::Event(event))) => {
                let _ = events.try_send(event);
            }
            Ok(Some(ServerLine::Refused(problem))) => {
                *lock(&ended) = Some(problem);
                break;
            }
            Ok(Some(ServerLine::Welcome(_)) | None) => {}
            Err(e) => {
                tracing::debug!(error = %e, "the link ended");
                break;
            }
        }
    }
    // Every call still waiting learns the connection ended.
    lock(&pending).clear();
}
