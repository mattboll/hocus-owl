//! One submission's session (writing.md section 6, opening.md section 3.2):
//! TCP, TLS from the first byte (465) or after `STARTTLS` (587), lettre's
//! `AsyncSmtpConnection` over the guarded stream, `AUTH`, then the steps
//! the sender drives one by one, each within its time. One message per
//! session, closed by `QUIT`.
//!
//! lettre's own `STARTTLS` needs one of its TLS features, which are not
//! ours: the session sends it as a command and does the handshake itself,
//! on the link under lettre, between two of its commands.

use std::future::Future;
use std::net::{Ipv4Addr, SocketAddr};
use std::time::Duration;

use base64::Engine as _;
use lettre::transport::smtp::client::AsyncSmtpConnection;
use lettre::transport::smtp::extension::ClientId;
use lettre::transport::smtp::response::Response;
use owl_types::Wire;
use rustls::pki_types::ServerName;
use tokio::net::TcpStream;
use tokio::time::{sleep_until, timeout};
use tokio_rustls::TlsConnector;

use crate::error::{Error, Kind, Result};
use crate::guard::{Guard, Submission};
use owl_net::Heard;

use crate::stream::{Guarded, Link, Shared, SharedLink};

/// How long each step may go without a byte moving before the link counts
/// as dead.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct Timeouts {
    /// TCP, TLS, the greeting and `EHLO`.
    pub connect: Duration,
    /// Every other answer (RFC 5321 section 4.5.3.2: 5 minutes).
    pub answer: Duration,
    /// The final dot's answer (RFC 5321: 10 minutes).
    pub dot: Duration,
}

impl Default for Timeouts {
    fn default() -> Timeouts {
        Timeouts {
            connect: Duration::from_secs(30),
            answer: Duration::from_secs(300),
            dot: Duration::from_secs(600),
        }
    }
}

/// How a submission server's TLS begins: never without it.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Security {
    /// From the first byte (465, RFC 8314).
    Implicit,
    /// After `STARTTLS` (587, RFC 3207): offered and done, or nothing is
    /// sent.
    StartTls,
}

/// The port submission over `STARTTLS` listens on (RFC 6409).
const SUBMISSION_PORT: u16 = 587;

/// Where a submission goes.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Server {
    host: String,
    port: u16,
    security: Security,
    /// Only this certificate (DER), instead of the system's: the bench's
    /// responder.
    only: Option<Vec<u8>>,
    /// Reached here instead of at the host's name, still verified as the
    /// host: the bench's fault proxy in front of a real server.
    through: Option<SocketAddr>,
    pub timeouts: Timeouts,
}

impl Server {
    /// A submission server over implicit TLS, verified by the system's
    /// certificates.
    pub fn tls(host: impl Into<String>, port: u16) -> Server {
        Server {
            host: host.into(),
            port,
            security: Security::Implicit,
            only: None,
            through: None,
            timeouts: Timeouts::default(),
        }
    }

    /// A submission server whose TLS begins with `STARTTLS`.
    pub fn starttls(host: impl Into<String>, port: u16) -> Server {
        Server {
            security: Security::StartTls,
            ..Server::tls(host, port)
        }
    }

    /// A plain account's `smtp = "host:port"` (opening.md section 3.2):
    /// `STARTTLS` on 587, TLS from the first byte on any other port, as RFC
    /// 8314 prefers.
    pub fn at(host: impl Into<String>, port: u16) -> Server {
        match port {
            SUBMISSION_PORT => Server::starttls(host, port),
            _ => Server::tls(host, port),
        }
    }

    /// Gmail's: `smtp.gmail.com:465`.
    pub fn gmail() -> Server {
        Server::tls("smtp.gmail.com", 465)
    }

    /// The same server and TLS, reached at `addr` instead, trusting
    /// `certificate` (DER) alone: the tests' responder, standing for it.
    pub fn standing_in(&self, addr: SocketAddr, certificate: Vec<u8>) -> Server {
        Server {
            host: addr.ip().to_string(),
            port: addr.port(),
            security: self.security,
            only: Some(certificate),
            through: None,
            timeouts: self.timeouts,
        }
    }

    pub fn security(&self) -> Security {
        self.security
    }

    /// Verified by `certificate` (DER) alone: the bench's responder.
    pub fn trusting(mut self, certificate: Vec<u8>) -> Server {
        self.only = Some(certificate);
        self
    }

    /// Reached at `addr`, its certificate still checked against its host:
    /// the Gmail tests' fault proxy in front of `smtp.gmail.com`.
    pub fn through(mut self, addr: SocketAddr) -> Server {
        self.through = Some(addr);
        self
    }

    /// Its host, as people read it ("smtp.gmail.com").
    pub fn host(&self) -> &str {
        &self.host
    }
}

/// How to sign in (decision 0006). Never logged.
pub enum Credentials<'a> {
    /// `AUTH XOAUTH2` with an access token (GOA's, spike 12).
    XOAuth2 { user: &'a str, token: &'a str },
    /// `AUTH PLAIN` with an app password.
    Plain { user: &'a str, password: &'a str },
}

/// A positive answer: its code and the server's words.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Reply {
    pub code: u16,
    pub words: String,
}

impl Reply {
    fn of(response: &Response) -> Reply {
        Reply {
            code: response.code().into(),
            words: response.message().collect::<Vec<_>>().join(" "),
        }
    }
}

/// A signed-in submission session for one outbox record, whose guard
/// checks every line against it.
pub struct SmtpSession {
    conn: AsyncSmtpConnection,
    guard: Shared,
    progress: Heard,
    timeouts: Timeouts,
}

impl std::fmt::Debug for SmtpSession {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_struct("SmtpSession")
            .field("refusal", &self.guard.lock().refusal())
            .finish_non_exhaustive()
    }
}

/// Connects, reads the greeting, says `EHLO`, has TLS (from the first byte,
/// or by `STARTTLS` and `EHLO` again) and signs in: a session for `record`
/// alone, its guard counting in `wire`.
pub async fn connect(
    server: &Server,
    credentials: &Credentials<'_>,
    record: Submission,
    wire: &Wire,
) -> Result<SmtpSession> {
    let tls_now = server.security == Security::Implicit;
    let mut session = open(server, Guard::new(wire.clone(), record, tls_now)).await?;
    session.sign_in(credentials).await?;
    Ok(session)
}

/// What a submission server offers once TLS is up, as a probe read it.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Offered {
    /// `AUTH PLAIN`: what an app password signs in by.
    pub plain: bool,
    /// The `SIZE` it announced.
    pub size: Option<u64>,
}

/// Tries `server` before it shows or is kept (opening.md section 3.3):
/// the greeting, `EHLO`, TLS as `server` says it begins, `EHLO` again,
/// then `QUIT`. Nothing signed in, nothing given: its guard lets no `AUTH`
/// nor transaction through. What it offers once TLS is up; an error as
/// [`connect`]'s would be (`NoStartTls`, `Certificate`, `Tls`…).
pub async fn probe(server: &Server, wire: &Wire) -> Result<Offered> {
    let tls_now = server.security == Security::Implicit;
    let session = open(server, Guard::probing(wire.clone(), tls_now)).await?;
    let offered = {
        let guard = session.guard.lock();
        Offered {
            plain: guard.offers_auth("PLAIN"),
            size: guard.size(),
        }
    };
    // Told goodbye; what it offered is known either way.
    let _ = session.quit().await;
    Ok(offered)
}

/// Connects, reads the greeting, says `EHLO` and has TLS, `guard` reading
/// every line: a session not signed in yet.
async fn open(server: &Server, guard: Guard) -> Result<SmtpSession> {
    const DURING: &str = "connect";
    let within = server.timeouts.connect;
    let reach = async {
        match server.through {
            Some(addr) => TcpStream::connect(addr).await,
            None => TcpStream::connect((server.host.as_str(), server.port)).await,
        }
    };
    let tcp = timeout(within, reach)
        .await
        .map_err(|_| Error::new(Kind::DeadLink, DURING))?
        .map_err(|e| Error::new(Kind::Offline(e.kind()), DURING))?;
    // Commands are short and each waits for its answer.
    tcp.set_nodelay(true)
        .map_err(|e| Error::new(Kind::Offline(e.kind()), DURING))?;
    let name = ServerName::try_from(server.host.clone())
        .map_err(|_| Error::new(Kind::Misuse("a host name that is not one"), DURING))?;
    // The system's certificates are the process's, read once and shared
    // with IMAP's connections.
    let config = match &server.only {
        Some(der) => owl_net::trusting(der),
        None => owl_net::system(),
    }
    .ok_or(Error::new(Kind::Certificate, DURING))?;
    let connector = TlsConnector::from(config);
    let link = match server.security {
        Security::Implicit => Link::Tls(Box::new(
            handshake(&connector, name.clone(), tcp, within).await?,
        )),
        Security::StartTls => Link::Plain(tcp),
    };
    let link = SharedLink::new(link);
    let guard = Shared::new(guard);
    let progress = Heard::new();
    let stream = Guarded::new(link.clone(), guard.clone(), progress.clone());
    let conn = within_time(
        &progress,
        within,
        AsyncSmtpConnection::connect_with_transport(Box::new(stream), &HELLO),
    )
    .await
    .ok_or(Error::new(Kind::DeadLink, DURING))?
    .map_err(|e| failure(&guard, e, DURING))?;
    let mut session = SmtpSession {
        conn,
        guard,
        progress,
        timeouts: server.timeouts,
    };
    if server.security == Security::StartTls {
        session.start_tls(&link, &connector, name, within).await?;
    }
    Ok(session)
}

/// Never the machine's name (CONT-39): the address literal every client
/// may use.
const HELLO: ClientId = ClientId::Ipv4(Ipv4Addr::LOCALHOST);

/// TLS over `tcp`, within `within`.
async fn handshake(
    connector: &TlsConnector,
    name: ServerName<'static>,
    tcp: TcpStream,
    within: Duration,
) -> Result<tokio_rustls::client::TlsStream<TcpStream>> {
    const DURING: &str = "connect";
    timeout(within, connector.connect(name, tcp))
        .await
        .map_err(|_| Error::new(Kind::DeadLink, DURING))?
        .map_err(|e| Error::new(tls_kind(&e), DURING))
}

impl SmtpSession {
    /// The `SIZE` the server announced: a larger message is refused before
    /// it goes (CONT-27).
    pub fn size_limit(&self) -> Option<u64> {
        self.guard.lock().size()
    }

    /// `MAIL FROM:<from>`, with `SIZE=` when given.
    pub async fn mail(&mut self, from: &str, size: Option<u64>) -> Result<Reply> {
        let mut line = format!("MAIL FROM:<{from}>");
        if let Some(size) = size {
            line.push_str(&format!(" SIZE={size}"));
        }
        self.command("MAIL", &line).await
    }

    /// One `RCPT TO:<to>`.
    pub async fn rcpt(&mut self, to: &str) -> Result<Reply> {
        self.command("RCPT", &format!("RCPT TO:<{to}>")).await
    }

    /// `DATA`: `354` lets the message go.
    pub async fn data(&mut self) -> Result<Reply> {
        self.command("DATA", "DATA").await
    }

    /// The message's exact bytes, dot-stuffed by lettre, then its final
    /// dot, and the answer to it, within the dot's time. An error after the
    /// dot says so ([`Error::after_dot`]): the server may have it.
    pub async fn message(&mut self, bytes: &[u8]) -> Result<Reply> {
        const DURING: &str = "message";
        let answered =
            within_time(&self.progress, self.timeouts.dot, self.conn.message(bytes)).await;
        let dot = self.guard.lock().dot_written();
        match answered {
            None => Err(Error::new(Kind::DeadLink, DURING).after(dot)),
            Some(Ok(response)) => Ok(Reply::of(&response)),
            Some(Err(e)) => Err(failure(&self.guard, e, DURING).after(dot)),
        }
    }

    /// `QUIT`, and the connection's end.
    pub async fn quit(mut self) -> Result<()> {
        self.command("QUIT", "QUIT").await.map(drop)
    }

    /// Sends `line` as a command, whatever it is, and reads its answer:
    /// for the crate's own tests of the guard, which alone stands between
    /// it and the server.
    #[cfg(feature = "raw")]
    pub async fn raw(&mut self, line: &str) -> Result<Reply> {
        self.command("raw", line).await
    }

    /// `STARTTLS`, offered and answered `220`, then the handshake on the
    /// link under lettre, then `EHLO` again (RFC 3207), what the server
    /// offered in clear forgotten. Anything else ends the session: nothing
    /// is sent without TLS.
    async fn start_tls(
        &mut self,
        link: &SharedLink,
        connector: &TlsConnector,
        name: ServerName<'static>,
        within: Duration,
    ) -> Result<()> {
        const DURING: &str = "STARTTLS";
        if !self.guard.lock().offers_starttls() {
            return Err(Error::new(Kind::NoStartTls, DURING));
        }
        let go = match self.command(DURING, "STARTTLS").await {
            Ok(reply) => reply,
            Err(e) => {
                return Err(match e.kind() {
                    Kind::Transient { .. } | Kind::Permanent { .. } => {
                        let words = e.words().map(str::to_owned);
                        Error::new(Kind::NoStartTls, DURING).with_words(words)
                    }
                    _ => e,
                });
            }
        };
        if go.code != 220 {
            return Err(Error::new(Kind::NoStartTls, DURING).with_words(Some(go.words)));
        }
        if !self.guard.lock().tls_up() {
            // Bytes in clear after the go-ahead: never taken as TLS's.
            return Err(Error::new(Kind::Tls, DURING));
        }
        let tcp = link.take_plain().ok_or(Error::new(
            Kind::Misuse("STARTTLS on a link not in clear"),
            DURING,
        ))?;
        let tls = handshake(connector, name, tcp, within).await?;
        link.set_tls(tls);
        let hello = format!("EHLO {HELLO}");
        let reply = self.command("EHLO", &hello).await?;
        if !(200..300).contains(&reply.code) {
            return Err(Error::new(Kind::Unreadable, "EHLO"));
        }
        Ok(())
    }

    async fn sign_in(&mut self, credentials: &Credentials<'_>) -> Result<()> {
        const DURING: &str = "AUTH";
        let mechanism = match credentials {
            Credentials::XOAuth2 { .. } => "XOAUTH2",
            Credentials::Plain { .. } => "PLAIN",
        };
        if !self.guard.lock().offers_auth(mechanism) {
            // Never tried: a refusal would say the password is wrong.
            return Err(Error::new(Kind::NoMechanism(mechanism), DURING));
        }
        let base64 = |text: String| base64::engine::general_purpose::STANDARD.encode(text);
        let line = match credentials {
            Credentials::XOAuth2 { user, token } => {
                format!("AUTH XOAUTH2 {}", base64(owl_net::xoauth2(user, token)))
            }
            Credentials::Plain { user, password } => {
                format!("AUTH PLAIN {}", base64(format!("\0{user}\0{password}")))
            }
        };
        let signed = match self.command(DURING, &line).await {
            // Gmail refuses XOAUTH2 with a challenge first, answered with
            // an empty line, then its `535` (copy.md section 5).
            Ok(reply) if reply.code == 334 => self.command(DURING, "").await,
            other => other,
        };
        match signed {
            Ok(reply) if (200..300).contains(&reply.code) => Ok(()),
            Ok(reply) => {
                Err(Error::new(Kind::SignIn { code: reply.code }, DURING)
                    .with_words(Some(reply.words)))
            }
            Err(e) => Err(match e.kind() {
                Kind::Transient { code } | Kind::Permanent { code } => {
                    let words = e.words().map(str::to_owned);
                    Error::new(Kind::SignIn { code: *code }, DURING).with_words(words)
                }
                _ => e,
            }),
        }
    }

    /// One command line (its CRLF added) and its answer, within the
    /// answer's time.
    async fn command(&mut self, during: &'static str, line: &str) -> Result<Reply> {
        let written = format!("{line}\r\n");
        let answered = within_time(
            &self.progress,
            self.timeouts.answer,
            self.conn.command(written),
        )
        .await;
        match answered {
            None => Err(Error::new(Kind::DeadLink, during)),
            Some(Ok(response)) => Ok(Reply::of(&response)),
            Some(Err(e)) => Err(failure(&self.guard, e, during)),
        }
    }
}

/// `step`'s output, or `None` once `limit` passed with no byte moving.
async fn within_time<T>(
    progress: &Heard,
    limit: Duration,
    step: impl Future<Output = T>,
) -> Option<T> {
    tokio::pin!(step);
    loop {
        let deadline = tokio::time::Instant::from_std(progress.last() + limit);
        tokio::select! {
            out = &mut step => return Some(out),
            () = sleep_until(deadline) => {
                if progress.last().elapsed() >= limit {
                    return None;
                }
            }
        }
    }
}

/// What lettre's error was: the guard's refusal first, else the server's
/// answer, else the network's.
fn failure(guard: &Shared, error: lettre::transport::smtp::Error, during: &'static str) -> Error {
    if let Some(refusal) = guard.lock().refusal() {
        return Error::new(
            Kind::Refused {
                verb: refusal.verb.clone(),
            },
            during,
        );
    }
    let source = std::error::Error::source(&error);
    if let Some(code) = error.status() {
        let code: u16 = code.into();
        let kind = if error.is_transient() {
            Kind::Transient { code }
        } else {
            Kind::Permanent { code }
        };
        return Error::new(kind, during).with_words(source.map(ToString::to_string));
    }
    if let Some(io) = source.and_then(|s| s.downcast_ref::<std::io::Error>()) {
        use std::io::ErrorKind as K;
        let kind = match io.kind() {
            K::UnexpectedEof | K::ConnectionReset | K::ConnectionAborted | K::BrokenPipe => {
                Kind::Closed
            }
            kind => Kind::Offline(kind),
        };
        return Error::new(kind, during);
    }
    if error.is_response() {
        // lettre's words for an answer cut short: the connection ended.
        let cut = source.is_some_and(|s| s.to_string() == "incomplete response");
        return Error::new(if cut { Kind::Closed } else { Kind::Unreadable }, during);
    }
    Error::new(Kind::Unreadable, during)
}

fn tls_kind(error: &std::io::Error) -> Kind {
    match owl_net::TlsFailure::of(error) {
        owl_net::TlsFailure::Certificate => Kind::Certificate,
        owl_net::TlsFailure::Tls => Kind::Tls,
        owl_net::TlsFailure::Io(kind) => Kind::Offline(kind),
    }
}
