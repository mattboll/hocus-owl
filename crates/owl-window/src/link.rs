//! The window's link to the background process (window-reading.md,
//! section 2): its hello as `window`, the accounts and their states read,
//! every account subscribed; the background process started, detached,
//! when none answers, waited for 5 s; reconnected every 2 s when it goes.
//! What happens comes out as [`LinkEvent`]s, in order.

use std::collections::HashMap;
use std::ffi::OsString;
use std::fmt;
use std::io;
use std::path::PathBuf;
use std::process::Stdio;
use std::sync::Arc;
use std::time::Duration;

use iced::futures::SinkExt;
use iced::futures::channel::mpsc::Sender;
use owl_link::{
    AccountsAnswer, CallError, Client, Event, Hello, LinkError, Problem, Speaker, StatusAnswer,
    Welcome,
};
use owl_types::AccountId;
use tokio::time::Instant;

/// How long a background process just started has to answer.
pub const START_WAIT: Duration = Duration::from_secs(5);
/// How often the window tries again once the background process went.
pub const RECONNECT_EVERY: Duration = Duration::from_secs(2);
/// How often it looks for the one it started, while waiting.
const POLL: Duration = Duration::from_millis(50);

/// The background process's program: beside the window's, with the
/// window's environment; a test's own, with the sandbox's.
#[derive(Debug, Clone, PartialEq, Eq, Hash)]
pub struct Daemon {
    pub program: PathBuf,
    /// The whole environment to give it, or `None` for the window's own.
    pub env: Option<Vec<(OsString, OsString)>>,
}

/// The program's name, beside the window's.
pub const DAEMON: &str = "hocus-owl-daemon";

impl Daemon {
    /// Beside this program, with its environment.
    pub fn beside_me() -> Daemon {
        Daemon {
            program: owl_config::program::beside(DAEMON),
            env: None,
        }
    }
}

/// What the link is set up with; a new one (another `attempt`) is a new
/// link, which starts the background process again if none answers.
#[derive(Debug, Clone, PartialEq, Eq, Hash)]
pub struct Setup {
    pub socket: PathBuf,
    pub daemon: Daemon,
    /// Bumped by "Réessayer".
    pub attempt: u32,
}

/// A link that answers: the client to ask, and what it said first.
#[derive(Clone)]
pub struct Connection {
    pub client: Arc<Client>,
    pub welcome: Welcome,
    pub accounts: AccountsAnswer,
    pub status: Box<StatusAnswer>,
}

impl fmt::Debug for Connection {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.debug_struct("Connection")
            .field("accounts", &self.welcome.accounts.len())
            .finish_non_exhaustive()
    }
}

/// What happens on the link, in order.
#[derive(Debug, Clone)]
pub enum LinkEvent {
    /// None answered: the background process was started, this PID.
    Started {
        pid: u32,
    },
    /// Welcomed, the accounts and their states read, each subscribed.
    Connected(Connection),
    Event(Box<Event>),
    /// The background process went: the stores stay readable; the link
    /// tries again every 2 s.
    Gone,
    /// The one started did not answer within 5 s ("Réessayer"); the link
    /// still tries every 2 s. Or the socket's path cannot be used: the
    /// link waits for "Réessayer".
    NotStarted,
    /// The background process refused this window (another version):
    /// its words. The link tries again every 2 s.
    Refused(Problem),
}

/// Why a connection did not come up.
enum Failure {
    /// Nothing listens: no background process.
    Absent,
    /// The socket's path cannot be used (too long for a Unix socket, not
    /// ours): no background process could listen there either.
    Unusable(io::Error),
    Refused(Problem),
    Other(String),
}

fn hello() -> Hello {
    Hello::new(Speaker::Window)
}

/// Connects, says hello as the window, reads the accounts (which
/// subscribes to their changes) and their states, and subscribes to each
/// account's changes after `seen`.
async fn connect(setup: &Setup, seen: &HashMap<AccountId, i64>) -> Result<Connection, Failure> {
    let client = match Client::connect(&setup.socket, hello()).await {
        Ok(client) => client,
        Err(LinkError::Io(e))
            if matches!(
                e.kind(),
                io::ErrorKind::NotFound | io::ErrorKind::ConnectionRefused
            ) =>
        {
            return Err(Failure::Absent);
        }
        Err(LinkError::Io(e))
            if matches!(
                e.kind(),
                io::ErrorKind::InvalidInput | io::ErrorKind::PermissionDenied
            ) =>
        {
            return Err(Failure::Unusable(e));
        }
        Err(LinkError::Refused(problem)) => return Err(Failure::Refused(problem)),
        Err(e) => return Err(Failure::Other(e.to_string())),
    };
    let asked = async {
        let accounts = client.accounts().await?;
        let status = client.status().await?;
        for at in &client.welcome().accounts {
            let after = seen.get(&at.id).copied().unwrap_or(0);
            client.subscribe(at.id.clone(), after).await?;
        }
        Ok::<_, CallError>((accounts, status))
    };
    match asked.await {
        Ok((accounts, status)) => Ok(Connection {
            welcome: client.welcome().clone(),
            client: Arc::new(client),
            accounts,
            status: Box::new(status),
        }),
        Err(CallError::Answer(problem)) => Err(Failure::Refused(problem)),
        Err(CallError::Link(e)) => Err(Failure::Other(e.to_string())),
    }
}

/// Starts the background process, detached: its own process group, so
/// that it outlives the window and a signal to the window's group does
/// not reach it.
fn start(daemon: &Daemon) -> io::Result<u32> {
    let mut command = tokio::process::Command::new(&daemon.program);
    if let Some(env) = &daemon.env {
        command.env_clear().envs(env.iter().map(|(k, v)| (k, v)));
    }
    // Under systemd, the user's service (daily-use.md, section 3.2):
    // the background process is the unit's, whoever started it.
    command
        .arg("--session")
        .stdin(Stdio::null())
        .stdout(Stdio::null())
        .process_group(0);
    let child = command.spawn()?;
    let pid = child
        .id()
        .ok_or_else(|| io::Error::other("the background process ended at once"));
    // Not killed with the window; waited for while it runs.
    tokio::spawn(crate::desktop::waited(child));
    pid
}

/// Runs the link until `out` is closed.
pub async fn run(setup: Setup, mut out: Sender<LinkEvent>) {
    // Each account's last change seen, to subscribe after it again.
    let mut seen: HashMap<AccountId, i64> = HashMap::new();
    // A background process is started once a link at most: one that went
    // was stopped by someone, and is waited for.
    let mut may_start = true;
    let mut waiting_until: Option<Instant> = None;
    loop {
        let failure = match connect(&setup, &seen).await {
            Ok(connection) => {
                waiting_until = None;
                may_start = false;
                let client = Arc::clone(&connection.client);
                if out.send(LinkEvent::Connected(connection)).await.is_err() {
                    return;
                }
                while let Some(event) = client.next_event().await {
                    if let Event::Changed { account, seq, .. } = &event {
                        seen.insert(account.clone(), *seq);
                    }
                    if out.send(LinkEvent::Event(Box::new(event))).await.is_err() {
                        return;
                    }
                }
                tracing::info!("the background process went; trying again every 2 s");
                if out.send(LinkEvent::Gone).await.is_err() {
                    return;
                }
                tokio::time::sleep(RECONNECT_EVERY).await;
                continue;
            }
            Err(failure) => failure,
        };
        match failure {
            Failure::Absent if may_start => {
                may_start = false;
                match start(&setup.daemon) {
                    Ok(pid) => {
                        tracing::info!(pid, "no background process answered: started one");
                        waiting_until = Some(Instant::now() + START_WAIT);
                        if out.send(LinkEvent::Started { pid }).await.is_err() {
                            return;
                        }
                    }
                    Err(e) => {
                        tracing::error!(
                            program = %setup.daemon.program.display(),
                            error = %e,
                            "starting the background process"
                        );
                        if out.send(LinkEvent::NotStarted).await.is_err() {
                            return;
                        }
                    }
                }
                tokio::time::sleep(POLL).await;
            }
            Failure::Unusable(e) => {
                tracing::error!(error = %e, "the background process's socket cannot be used");
                if out.send(LinkEvent::NotStarted).await.is_err() {
                    return;
                }
                // The path stays the same until "Réessayer" makes a new
                // link: trying it again would fail the same way.
                std::future::pending::<()>().await;
            }
            Failure::Absent => {
                if !waited(&mut waiting_until, &mut out).await {
                    return;
                }
            }
            Failure::Refused(problem) => {
                tracing::error!(code = %problem.code, "the background process refused the window");
                if out.send(LinkEvent::Refused(problem)).await.is_err() {
                    return;
                }
                tokio::time::sleep(RECONNECT_EVERY).await;
            }
            Failure::Other(why) => {
                tracing::warn!(%why, "the link did not come up");
                if !waited(&mut waiting_until, &mut out).await {
                    return;
                }
            }
        }
    }
}

/// Waits before the next try: briefly while the background process
/// started has its 5 s, saying it did not start once they are over, else
/// 2 s. False when `out` is closed.
async fn waited(waiting_until: &mut Option<Instant>, out: &mut Sender<LinkEvent>) -> bool {
    match *waiting_until {
        Some(until) if Instant::now() < until => tokio::time::sleep(POLL).await,
        Some(_) => {
            *waiting_until = None;
            tracing::error!("the background process started did not answer within 5 s");
            if out.send(LinkEvent::NotStarted).await.is_err() {
                return false;
            }
            tokio::time::sleep(RECONNECT_EVERY).await;
        }
        None => tokio::time::sleep(RECONNECT_EVERY).await,
    }
    true
}
