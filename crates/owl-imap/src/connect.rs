//! Reaching a server: TCP with keepalive, implicit TLS with the system's
//! certificates, or plaintext to this machine only; the greeting; signing
//! in.

use std::net::SocketAddr;
use std::sync::{Arc, OnceLock};
use std::time::Duration;

use async_imap::{Authenticator, Client};
use rustls::pki_types::ServerName;
use rustls::{ClientConfig, RootCertStore};
use socket2::{SockRef, TcpKeepalive};
use tokio::net::{TcpSocket, TcpStream};
use tokio::time::timeout;
use tokio_rustls::TlsConnector;

use crate::error::{Error, Kind, Result};
use crate::gesture::{GestureSession, Owned};
use crate::guard::{Guard, Wire};
use crate::session::{ReadSession, library_error};
use crate::stream::{Guarded, Transport};

/// How long each step may take before the link counts as dead.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct Timeouts {
    /// TCP, TLS and the greeting.
    pub connect: Duration,
    /// Between two pieces of an answer (copy.md section 7: 60 s).
    pub answer: Duration,
    /// For IDLE's go-ahead, and its `DONE`, to be answered (copy.md
    /// section 7: 15 s). A live server answers them at once: this bounds
    /// how long a dead link under IDLE goes unnoticed (#84).
    pub done: Duration,
}

impl Default for Timeouts {
    fn default() -> Timeouts {
        Timeouts {
            connect: Duration::from_secs(30),
            answer: Duration::from_secs(60),
            done: Duration::from_secs(15),
        }
    }
}

/// Where a session goes.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Server {
    host: String,
    port: u16,
    security: Security,
    pub timeouts: Timeouts,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum Security {
    /// Implicit TLS (port 993).
    Tls,
    /// Plaintext: the tests' servers, on this machine.
    Loopback,
}

impl Server {
    /// A server over implicit TLS, verified by the system's certificates.
    pub fn tls(host: impl Into<String>, port: u16) -> Server {
        Server {
            host: host.into(),
            port,
            security: Security::Tls,
            timeouts: Timeouts::default(),
        }
    }

    /// A server in plaintext: on this machine only, where nothing crosses a
    /// network (the tests' Dovecot and proxy).
    pub fn loopback(addr: SocketAddr) -> Result<Server> {
        if !addr.ip().is_loopback() {
            return Err(Error::new(Kind::NotLoopback, "connect"));
        }
        Ok(Server {
            host: addr.ip().to_string(),
            port: addr.port(),
            security: Security::Loopback,
            timeouts: Timeouts::default(),
        })
    }

    /// Its host, as people read it ("imap.gmail.com").
    pub fn host(&self) -> &str {
        &self.host
    }
}

/// How to sign in. Never logged.
pub enum Credentials<'a> {
    /// `LOGIN`: an app password, or the tests' Dovecot.
    Password { user: &'a str, password: &'a str },
    /// `AUTHENTICATE XOAUTH2` with an access token.
    XOAuth2 { user: &'a str, token: &'a str },
}

/// TCP keepalive (SYNC-60): a link dropped by a NAT is found by the
/// system, not only by the next command.
const KEEPALIVE_IDLE: Duration = Duration::from_secs(60);
const KEEPALIVE_INTERVAL: Duration = Duration::from_secs(15);
const KEEPALIVE_RETRIES: u32 = 4;

/// Connects, reads the greeting, signs in, reads the capabilities and
/// enables CONDSTORE, QRESYNC and UTF8=ACCEPT where offered. `wire` counts
/// what this session sends, with whatever else shares it.
pub async fn connect(
    server: &Server,
    credentials: &Credentials<'_>,
    wire: &Wire,
) -> Result<ReadSession> {
    let session = signed_in(server, credentials, Guard::new(wire.clone()), wire).await?;
    ReadSession::start(session, server.timeouts).await
}

/// Connects as [`connect`] does, with a gesture connection's guard, then
/// reads the mailboxes (`LIST`) and sets the guard's rules from what the
/// server and `owned` say (triage.md section 12): the gesture session,
/// which only the sender uses.
pub async fn connect_gestures(
    server: &Server,
    credentials: &Credentials<'_>,
    wire: &Wire,
    owned: &Owned,
) -> Result<GestureSession> {
    let session = signed_in(server, credentials, Guard::gestures(wire.clone()), wire).await?;
    let read = ReadSession::start(session, server.timeouts).await?;
    GestureSession::start(read, owned).await
}

/// A connection to `server`, `guard` on what it writes, signed in.
async fn signed_in(
    server: &Server,
    credentials: &Credentials<'_>,
    guard: Guard,
    wire: &Wire,
) -> Result<async_imap::Session<Guarded>> {
    let client = greeted(server, guard, wire).await?;
    let within = server.timeouts.connect;
    Ok(match credentials {
        Credentials::Password { user, password } => timeout(within, client.login(user, password))
            .await
            .map_err(|_| Error::new(Kind::DeadLink, "LOGIN"))?
            .map_err(|(e, client)| library_error(e, client.get_ref(), true, "LOGIN"))?,
        Credentials::XOAuth2 { user, token } => {
            let xoauth2 = XOAuth2 {
                response: Some(format!("user={user}\x01auth=Bearer {token}\x01\x01")),
            };
            timeout(within, client.authenticate("XOAUTH2", xoauth2))
                .await
                .map_err(|_| Error::new(Kind::DeadLink, "AUTHENTICATE"))?
                .map_err(|(e, client)| library_error(e, client.get_ref(), true, "AUTHENTICATE"))?
        }
    })
}

/// Whether `server` answers as an IMAP server: TLS (verified), the
/// greeting, `CAPABILITY`, then `LOGOUT`. Nothing is signed in.
pub async fn probe(server: &Server, wire: &Wire) -> Result<()> {
    const DURING: &str = "CAPABILITY";
    let mut client = greeted(server, Guard::new(wire.clone()), wire).await?;
    let within = server.timeouts.connect;
    timeout(within, client.run_command_and_check_ok("CAPABILITY", None))
        .await
        .map_err(|_| Error::new(Kind::DeadLink, DURING))?
        .map_err(|e| library_error(e, client.get_ref(), false, DURING))?;
    // The goodbye is a courtesy: the answer above is what counted.
    let _ = timeout(within, client.run_command_and_check_ok("LOGOUT", None)).await;
    Ok(())
}

/// A connection to `server` that greeted us, not signed in.
async fn greeted(server: &Server, guard: Guard, wire: &Wire) -> Result<Client<Guarded>> {
    const DURING: &str = "connect";
    let within = server.timeouts.connect;
    let tcp = timeout(within, dial(&server.host, server.port))
        .await
        .map_err(|_| Error::new(Kind::DeadLink, DURING))?
        .map_err(|e| Error::new(Kind::Offline(e.kind()), DURING))?;
    if server.security == Security::Loopback {
        let peer = tcp
            .peer_addr()
            .map_err(|e| Error::new(Kind::Offline(e.kind()), DURING))?;
        if !peer.ip().is_loopback() {
            return Err(Error::new(Kind::NotLoopback, DURING));
        }
    }
    // Commands are short and each waits for its answer: no batching delay.
    tcp.set_nodelay(true)
        .map_err(|e| Error::new(Kind::Offline(e.kind()), DURING))?;
    let keepalive = TcpKeepalive::new()
        .with_time(KEEPALIVE_IDLE)
        .with_interval(KEEPALIVE_INTERVAL)
        .with_retries(KEEPALIVE_RETRIES);
    SockRef::from(&tcp)
        .set_tcp_keepalive(&keepalive)
        .map_err(|e| Error::new(Kind::Offline(e.kind()), DURING))?;
    let transport = match server.security {
        Security::Loopback => Transport::Plain(tcp),
        Security::Tls => {
            let name = ServerName::try_from(server.host.clone())
                .map_err(|_| Error::new(Kind::Misuse("a host name that is not one"), DURING))?;
            let tls = timeout(within, TlsConnector::from(tls_config()?).connect(name, tcp))
                .await
                .map_err(|_| Error::new(Kind::DeadLink, DURING))?
                .map_err(|e| Error::new(tls_kind(&e), DURING))?;
            Transport::Tls(Box::new(tls))
        }
    };
    let mut client = Client::new(Guarded::new(transport, guard, wire.clone()));
    greeting(&mut client, within).await?;
    Ok(client)
}

/// What the socket may hold that the session has not read yet. Small, so
/// the server sends little ahead of what the store has made durable: a
/// stop then costs little more than the message in flight (copy.md
/// section 6, S30). The window it allows is still far above what a day's
/// budget needs.
const RECEIVE_BUFFER: u32 = 32 * 1024;

/// TCP to the first of the host's addresses that answers, its receive
/// buffer set before the handshake (the window is agreed then).
async fn dial(host: &str, port: u16) -> std::io::Result<TcpStream> {
    let mut last = std::io::Error::from(std::io::ErrorKind::AddrNotAvailable);
    for addr in tokio::net::lookup_host((host, port)).await? {
        let socket = if addr.is_ipv4() {
            TcpSocket::new_v4()?
        } else {
            TcpSocket::new_v6()?
        };
        socket.set_recv_buffer_size(RECEIVE_BUFFER)?;
        match socket.connect(addr).await {
            Ok(tcp) => return Ok(tcp),
            Err(e) => last = e,
        }
    }
    Err(last)
}

async fn greeting(client: &mut Client<Guarded>, within: Duration) -> Result<()> {
    use async_imap::imap_proto::{Response, Status};
    const DURING: &str = "greeting";
    let greeting = timeout(within, client.read_response())
        .await
        .map_err(|_| Error::new(Kind::DeadLink, DURING))?
        .map_err(|e| library_error(e.into(), client.get_ref(), false, DURING))?
        .ok_or(Error::new(Kind::Closed, DURING))?;
    match greeting.parsed() {
        Response::Data {
            status: Status::Ok, ..
        } => Ok(()),
        Response::Data {
            status: Status::Bye,
            outcome,
        } => Err(Error::new(
            crate::session::bye_kind(outcome.information.as_deref().unwrap_or("")),
            DURING,
        )),
        // PREAUTH and anything else: not a server we sign in to.
        _ => Err(Error::new(Kind::Unreadable, DURING)),
    }
}

/// XOAUTH2: the token at the server's first `+`; on a refusal Gmail sends a
/// JSON challenge, answered with an empty line, then `NO` (copy.md
/// section 5).
struct XOAuth2 {
    response: Option<String>,
}

impl Authenticator for XOAuth2 {
    type Response = String;

    fn process(&mut self, _challenge: &[u8]) -> String {
        self.response.take().unwrap_or_default()
    }
}

/// One TLS configuration for the process: the system's certificates, read
/// once.
fn tls_config() -> Result<Arc<ClientConfig>> {
    static CONFIG: OnceLock<Option<Arc<ClientConfig>>> = OnceLock::new();
    CONFIG
        .get_or_init(|| {
            let found = rustls_native_certs::load_native_certs();
            let mut roots = RootCertStore::empty();
            let (added, _ignored) = roots.add_parsable_certificates(found.certs);
            if added == 0 {
                tracing::warn!("no system certificate could be read: TLS cannot verify servers");
                return None;
            }
            let provider = Arc::new(rustls::crypto::ring::default_provider());
            let config = ClientConfig::builder_with_provider(provider)
                .with_safe_default_protocol_versions()
                .ok()?
                .with_root_certificates(roots)
                .with_no_client_auth();
            Some(Arc::new(config))
        })
        .clone()
        .ok_or(Error::new(Kind::Certificate, "connect"))
}

fn tls_kind(error: &std::io::Error) -> Kind {
    let rustls = error
        .get_ref()
        .and_then(|inner| inner.downcast_ref::<rustls::Error>());
    match rustls {
        Some(rustls::Error::InvalidCertificate(_)) => Kind::Certificate,
        Some(_) => Kind::Tls,
        None => Kind::Offline(error.kind()),
    }
}
