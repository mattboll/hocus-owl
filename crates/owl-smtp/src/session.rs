//! One submission's session (writing.md section 6): TCP, TLS from the first
//! byte (465), lettre's `AsyncSmtpConnection` over the guarded stream,
//! `AUTH`, then the steps the sender drives one by one, each within its
//! time. One message per session, closed by `QUIT`.

use std::future::Future;
use std::net::{Ipv4Addr, SocketAddr};
use std::sync::{Arc, OnceLock};
use std::time::Duration;

use base64::Engine as _;
use lettre::transport::smtp::client::AsyncSmtpConnection;
use lettre::transport::smtp::extension::ClientId;
use lettre::transport::smtp::response::Response;
use owl_types::Wire;
use rustls::pki_types::{CertificateDer, ServerName};
use rustls::{ClientConfig, RootCertStore};
use tokio::net::TcpStream;
use tokio::time::{sleep_until, timeout};
use tokio_rustls::TlsConnector;

use crate::error::{Error, Kind, Result};
use crate::guard::{Guard, Submission};
use crate::stream::{Guarded, Progress, Shared};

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

/// Where a submission goes: implicit TLS, never without.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Server {
    host: String,
    port: u16,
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
            only: None,
            through: None,
            timeouts: Timeouts::default(),
        }
    }

    /// Gmail's: `smtp.gmail.com:465`.
    pub fn gmail() -> Server {
        Server::tls("smtp.gmail.com", 465)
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
    progress: Progress,
    timeouts: Timeouts,
}

impl std::fmt::Debug for SmtpSession {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_struct("SmtpSession")
            .field("refusal", &self.guard.lock().refusal())
            .finish_non_exhaustive()
    }
}

/// Connects over implicit TLS, reads the greeting, says `EHLO` and signs
/// in: a session for `record` alone, its guard counting in `wire`.
pub async fn connect(
    server: &Server,
    credentials: &Credentials<'_>,
    record: Submission,
    wire: &Wire,
) -> Result<SmtpSession> {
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
    let config = match &server.only {
        Some(der) => only(der)?,
        None => system()?,
    };
    let tls = timeout(within, TlsConnector::from(config).connect(name, tcp))
        .await
        .map_err(|_| Error::new(Kind::DeadLink, DURING))?
        .map_err(|e| Error::new(tls_kind(&e), DURING))?;
    let guard = Shared::new(Guard::new(wire.clone(), record, true));
    let progress = Progress::new();
    let stream = Guarded::new(tls, guard.clone(), progress.clone());
    // Never the machine's name (CONT-39): the address literal every
    // client may use.
    let hello = ClientId::Ipv4(Ipv4Addr::LOCALHOST);
    let conn = within_time(
        &progress,
        within,
        AsyncSmtpConnection::connect_with_transport(Box::new(stream), &hello),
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
    session.sign_in(credentials).await?;
    Ok(session)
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

    async fn sign_in(&mut self, credentials: &Credentials<'_>) -> Result<()> {
        const DURING: &str = "AUTH";
        let base64 = |text: String| base64::engine::general_purpose::STANDARD.encode(text);
        let line = match credentials {
            Credentials::XOAuth2 { user, token } => format!(
                "AUTH XOAUTH2 {}",
                base64(format!("user={user}\x01auth=Bearer {token}\x01\x01"))
            ),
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
    progress: &Progress,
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
    let rustls = error
        .get_ref()
        .and_then(|inner| inner.downcast_ref::<rustls::Error>());
    match rustls {
        Some(rustls::Error::InvalidCertificate(_)) => Kind::Certificate,
        Some(_) => Kind::Tls,
        None => Kind::Offline(error.kind()),
    }
}

fn config(roots: RootCertStore) -> Option<Arc<ClientConfig>> {
    let provider = Arc::new(rustls::crypto::ring::default_provider());
    let config = ClientConfig::builder_with_provider(provider)
        .with_safe_default_protocol_versions()
        .ok()?
        .with_root_certificates(roots)
        .with_no_client_auth();
    Some(Arc::new(config))
}

/// The system's certificates, read once for the process.
fn system() -> Result<Arc<ClientConfig>> {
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
            config(roots)
        })
        .clone()
        .ok_or(Error::new(Kind::Certificate, "connect"))
}

/// One certificate alone.
fn only(der: &[u8]) -> Result<Arc<ClientConfig>> {
    let mut roots = RootCertStore::empty();
    roots
        .add(CertificateDer::from(der.to_vec()))
        .ok()
        .and_then(|()| config(roots))
        .ok_or(Error::new(Kind::Certificate, "connect"))
}
