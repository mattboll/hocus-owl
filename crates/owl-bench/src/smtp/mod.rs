//! The bench's SMTP responder (writing.md, section 14): no fake server
//! exists for SMTP, so a small scripted one of ours, in the test's process,
//! on 127.0.0.1 with a certificate of its own ([`Smtp::certificate_der`]).
//! It delivers nowhere: no mail leaves the machine.
//!
//! - TLS from the first byte (465), or `STARTTLS` first (587)
//!   ([`SmtpTls`]); `EHLO` announces `SIZE`, and `AUTH PLAIN XOAUTH2` once
//!   in TLS.
//! - `AUTH XOAUTH2` against the bench's tokens ([`SmtpSetup::tokens`]),
//!   refused as Gmail does (its JSON challenge, then `535`); `AUTH PLAIN`
//!   against [`crate::USER`] and [`crate::PASSWORD`].
//! - Each step ([`Step`]: the greeting, `EHLO`, `AUTH`, `MAIL`, each
//!   `RCPT`, `DATA`, the final dot) answers as a server would, or as the
//!   test scripted ([`Smtp::script`]): another answer (`451 4.3.0 …`), a
//!   delay, a cut, and at the final dot a cut with the message kept or not.
//! - It records every line ([`Smtp::lines`], an `AUTH`'s secret never) and
//!   every message that reached its final dot ([`Smtp::messages`]).
//! - [`Smtp::gmail`] files each message it keeps into the Dovecot
//!   account's Sent, as Gmail's own copy (`ServerSaves`), threaded by its
//!   references through the Gmail layer; [`Smtp::filing`] does the same
//!   without the layer, a plain server that keeps its own copy too;
//!   [`Smtp::start`] keeps nothing (a plain server, whose client appends
//!   its own copy).
//!
//! Plain threads and blocking sockets, as the fault proxy, which can sit in
//! front of it ([`crate::Proxy::smtp`]). The test's handle, its script and
//! its record are here; one connection's exchange is in `session`.

use std::collections::BTreeMap;
use std::io::Write;
use std::marker::PhantomData;
use std::net::{Ipv4Addr, Shutdown, SocketAddr, TcpListener, TcpStream};
use std::sync::{Arc, Condvar, Mutex, MutexGuard};
use std::thread::JoinHandle;
use std::time::{Duration, Instant};

use crate::dovecot::{Doveadm, Dovecot};
use crate::proxy::{Layer, Proxy};
use crate::tokens::Tokens;

mod session;

/// The `SIZE` Gmail's submission server announces.
pub const GMAIL_SIZE: u64 = 35_882_577;

/// How the responder speaks TLS.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum SmtpTls {
    /// TLS from the first byte, as on port 465 (Gmail's).
    Implicit,
    /// Plain text until `STARTTLS`, as on port 587; `AUTH` and `MAIL`
    /// refused before it.
    StartTls,
}

/// How a test wants its responder.
#[derive(Debug, Clone)]
pub struct SmtpSetup {
    pub tls: SmtpTls,
    /// The `SIZE` announced: a larger `MAIL FROM … SIZE=` or message is
    /// refused `552 5.3.4`.
    pub size: u64,
    /// The tokens `AUTH XOAUTH2` takes: a [`crate::FakeGoa`]'s, or the
    /// Gmail layer's.
    pub tokens: Tokens,
}

impl Default for SmtpSetup {
    fn default() -> Self {
        SmtpSetup {
            tls: SmtpTls::Implicit,
            size: GMAIL_SIZE,
            tokens: Tokens::default(),
        }
    }
}

/// A step of the exchange a script can change.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Step {
    /// The server's first line, on connecting.
    Greeting,
    /// `EHLO` or `HELO`.
    Ehlo,
    /// `STARTTLS`, before its `220` (port 587's way): another answer
    /// refuses it, a cut ends the connection before the handshake.
    StartTls,
    /// `AUTH`, whatever its mechanism: scripted, its answer replaces the
    /// whole exchange, credentials unchecked.
    Auth,
    Mail,
    /// Each `RCPT TO` is one.
    Rcpt,
    /// `DATA`, before its `354`.
    Data,
    /// The message's final dot: the message has been received.
    Dot,
}

/// What a script does at its step.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum Act {
    /// This line instead of the server's own (`"451 4.3.0 Try again
    /// later"`, a `250` to a step that would be refused); CRLF added. The
    /// step goes on as its code says: a 2xx or 3xx as accepted, else as
    /// refused (a greeting refused closes the connection).
    Answer(String),
    /// Waits, then answers as the server would.
    Delay(Duration),
    /// Waits for [`Smtp::release`], then answers as the server would: a
    /// step kept in flight until the test has seen what it waits for, at
    /// whatever speed the machine runs.
    Hold,
    /// Closes the connection, unanswered. At the final dot, the message is
    /// not kept.
    Cut,
    /// At the final dot: the message is kept (filed in Gmail mode), then
    /// the connection closed, unanswered: the client cannot know it was
    /// sent (SYNC-20). At any other step, as [`Act::Cut`].
    CutKept,
}

/// A line a client wrote, and the server's answer.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct SmtpLine {
    /// The connection, numbered from 1 in the order they came.
    pub conn: u64,
    /// The line without its CRLF; an `AUTH` line's verb and mechanism
    /// only, never its secret; `.` for a message's final dot. The lines of
    /// an `AUTH` exchange and the message's are not lines here.
    pub line: String,
    /// When it was read.
    pub at: Instant,
    /// What the server wrote back, without CRLF; `None` when it wrote
    /// nothing (a cut).
    pub answer: Option<String>,
}

/// What became of a message received whole.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum Fate {
    /// Answered 2xx: kept.
    Accepted,
    /// Answered 4xx or 5xx, these words: not kept.
    Refused(String),
    /// Kept, then the connection cut before any answer ([`Act::CutKept`]).
    CutKept,
    /// The connection cut before any answer, not kept ([`Act::Cut`]).
    CutLost,
}

/// A message that reached its final dot.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Received {
    pub conn: u64,
    /// `MAIL FROM`'s address, without its angle brackets.
    pub from: String,
    /// Each accepted `RCPT TO`'s, in order.
    pub to: Vec<String>,
    /// The message as sent: dot-stuffing undone, ending with the CRLF
    /// before the final dot.
    pub bytes: Vec<u8>,
    pub fate: Fate,
    /// When its final dot was read.
    pub at: Instant,
    /// Its UID in Dovecot's Sent, when [`Smtp::gmail`] filed it.
    pub filed: Option<u32>,
}

impl Received {
    /// The server has it: Gmail would deliver it and file its copy.
    pub fn kept(&self) -> bool {
        matches!(self.fate, Fate::Accepted | Fate::CutKept)
    }
}

/// The responder. Stopped, its connections cut, when dropped.
#[derive(Debug)]
pub struct Smtp<'d> {
    addr: SocketAddr,
    shared: Arc<Shared>,
    accept: Option<JoinHandle<()>>,
    certificate: session::Certificate,
    _filing: PhantomData<&'d ()>,
}

#[derive(Debug, Default)]
struct Shared {
    state: Mutex<State>,
    changed: Condvar,
    threads: Mutex<Vec<JoinHandle<()>>>,
}

#[derive(Debug, Default)]
struct State {
    stopping: bool,
    next: u64,
    /// Each open connection's socket, to cut it.
    conns: BTreeMap<u64, TcpStream>,
    scripts: Vec<Script>,
    /// [`Smtp::release`]s not yet taken by an [`Act::Hold`].
    releases: usize,
    lines: Vec<SmtpLine>,
    messages: Vec<Received>,
    /// Gmail's send-as: the account's address and the aliases it verified.
    send_as: Option<(String, Vec<String>)>,
}

/// An act armed for the next `step`, on any connection, whose session so
/// far (its lines, and at the final dot its message) holds `holding`.
#[derive(Debug)]
struct Script {
    step: Step,
    holding: String,
    act: Act,
}

/// Where kept messages go: Dovecot's Sent.
#[derive(Debug, Clone)]
enum Filing {
    /// Gmail's own copy, threaded through the Gmail layer.
    Gmail {
        layer: Layer,
        doveadm: Doveadm,
        dovecot: SocketAddr,
    },
    /// A plain server that keeps its own copy too (SYNC-11).
    Plain { doveadm: Doveadm },
}

impl Smtp<'static> {
    /// A responder that keeps no copy of what it takes, as a plain
    /// server's.
    pub fn start(setup: SmtpSetup) -> Smtp<'static> {
        Smtp::launch(setup, None)
    }
}

impl<'d> Smtp<'d> {
    /// A responder that files each message it keeps into `dovecot`'s Sent,
    /// `\Seen`, as Gmail files its own copy, threaded by its references in
    /// `proxy`'s Gmail layer ([`crate::Proxy::gmail`] in front of
    /// `dovecot`).
    pub fn gmail(setup: SmtpSetup, proxy: &'d Proxy, dovecot: &'d Dovecot<'_>) -> Smtp<'d> {
        assert!(
            proxy.has_gmail_layer(),
            "Smtp::gmail threads through a Gmail layer: start the proxy with Proxy::gmail"
        );
        Smtp::launch(
            setup,
            Some(Filing::Gmail {
                layer: proxy.layer(),
                doveadm: dovecot.doveadm_handle(),
                dovecot: dovecot.addr(),
            }),
        )
    }

    /// A plain server that files each message it keeps into `dovecot`'s
    /// Sent, `\Seen`, before it answers: the copy a client appends then
    /// makes two (SYNC-11).
    pub fn filing(setup: SmtpSetup, dovecot: &'d Dovecot<'_>) -> Smtp<'d> {
        Smtp::launch(
            setup,
            Some(Filing::Plain {
                doveadm: dovecot.doveadm_handle(),
            }),
        )
    }

    fn launch(setup: SmtpSetup, filing: Option<Filing>) -> Smtp<'d> {
        let listener = TcpListener::bind((Ipv4Addr::LOCALHOST, 0))
            .expect("a port on 127.0.0.1 for the SMTP responder");
        let addr = listener.local_addr().expect("the responder's address");
        let certificate = session::Certificate::new();
        let shared = Arc::new(Shared::default());
        let accept = {
            let shared = Arc::clone(&shared);
            let server = session::Server {
                setup,
                tls: certificate.config(),
                filing,
            };
            std::thread::Builder::new()
                .name("smtp-accept".into())
                .spawn(move || accept_loop(&listener, &shared, &server))
                .expect("cannot start the responder's thread")
        };
        Smtp {
            addr,
            shared,
            accept: Some(accept),
            certificate,
            _filing: PhantomData,
        }
    }

    /// Where the client connects.
    pub fn addr(&self) -> SocketAddr {
        self.addr
    }

    pub fn port(&self) -> u16 {
        self.addr.port()
    }

    /// The responder's certificate, DER: a client trusts it alone. Its
    /// names: `localhost` and `127.0.0.1`.
    pub fn certificate_der(&self) -> Vec<u8> {
        self.certificate.der()
    }

    /// The next `step`, on any connection, does `act`. Scripts for a step
    /// are taken in the order they were armed, one a step.
    pub fn script(&self, step: Step, act: Act) {
        self.script_where(step, "", act);
    }

    /// As [`Smtp::script`], for the next `step` of a session whose lines
    /// so far (that step's included, and at the final dot its message)
    /// hold `holding`, in any case (`"bob@example.com"`): one message of
    /// several refused, the others not.
    pub fn script_where(&self, step: Step, holding: &str, act: Act) {
        self.shared.lock().scripts.push(Script {
            step,
            holding: holding.to_ascii_uppercase(),
            act,
        });
    }

    /// Lets the step an [`Act::Hold`] keeps (or the next one it will) go
    /// on.
    pub fn release(&self) {
        self.shared.lock().releases += 1;
        self.shared.changed.notify_all();
    }

    /// The lines clients wrote, so far, with their answers.
    pub fn lines(&self) -> Vec<SmtpLine> {
        self.shared.lock().lines.clone()
    }

    /// From now on the Gmail filing behaves as Gmail does with a `From:`
    /// it does not send from (SYNC-24): rewritten to `account`, unless it
    /// is `account` or one of `verified` (case aside).
    pub fn send_as(&self, account: &str, verified: &[&str]) {
        self.shared.lock().send_as = Some((
            account.to_owned(),
            verified.iter().map(|v| v.to_lowercase()).collect(),
        ));
    }

    /// The messages that reached their final dot, so far.
    pub fn messages(&self) -> Vec<Received> {
        self.shared.lock().messages.clone()
    }

    /// Waits until the lines and messages satisfy `done`; fails the test
    /// after 10 s.
    pub fn wait_for(&self, done: impl Fn(&[SmtpLine], &[Received]) -> bool) {
        let deadline = Instant::now() + Duration::from_secs(10);
        let mut state = self.shared.lock();
        while !done(&state.lines, &state.messages) {
            let left = deadline.saturating_duration_since(Instant::now());
            assert!(
                !left.is_zero(),
                "the responder's record did not come to what the test waits for: {:#?}",
                state.lines
            );
            state = self
                .shared
                .changed
                .wait_timeout(state, left)
                .unwrap_or_else(|e| e.into_inner())
                .0;
        }
    }
}

impl Drop for Smtp<'_> {
    fn drop(&mut self) {
        {
            let mut state = self.shared.lock();
            state.stopping = true;
            for stream in state.conns.values() {
                let _ = stream.shutdown(Shutdown::Both);
            }
        }
        self.shared.changed.notify_all();
        // Wakes the accepting thread, which then sees it must stop.
        let _ = TcpStream::connect(self.addr);
        if let Some(accept) = self.accept.take() {
            let _ = accept.join();
        }
        let threads = std::mem::take(
            &mut *self
                .shared
                .threads
                .lock()
                .unwrap_or_else(|e| e.into_inner()),
        );
        for thread in threads {
            let _ = thread.join();
        }
    }
}

impl Shared {
    /// `bytes` as Gmail files them: their `From:` rewritten to the
    /// account's when it is not an address it sends from.
    fn as_gmail_files(&self, bytes: Vec<u8>) -> Vec<u8> {
        let Some((account, verified)) = self.lock().send_as.clone() else {
            return bytes;
        };
        let text = String::from_utf8_lossy(&bytes).into_owned();
        let Some(end) = text.find("\r\n\r\n") else {
            return bytes;
        };
        let (head, body) = text.split_at(end);
        let mut out: Vec<String> = Vec::new();
        for line in head.split("\r\n") {
            if line.len() > 5 && line[..5].eq_ignore_ascii_case("from:") {
                let value = &line[5..];
                let address = value
                    .rsplit_once('<')
                    .and_then(|(_, a)| a.split_once('>'))
                    .map_or(value.trim(), |(a, _)| a)
                    .to_lowercase();
                if address != account.to_lowercase() && !verified.contains(&address) {
                    out.push(format!("From: <{account}>"));
                    continue;
                }
            }
            out.push(line.to_owned());
        }
        let mut rewritten = out.join("\r\n");
        rewritten.push_str(body);
        rewritten.into_bytes()
    }

    fn lock(&self) -> MutexGuard<'_, State> {
        self.state.lock().unwrap_or_else(|e| e.into_inner())
    }

    /// Waits for a [`Smtp::release`], taken, or less when the responder
    /// stops; whether it still runs.
    fn hold(&self) -> bool {
        let mut state = self.lock();
        while !state.stopping && state.releases == 0 {
            state = self.changed.wait(state).unwrap_or_else(|e| e.into_inner());
        }
        if state.stopping {
            return false;
        }
        state.releases -= 1;
        true
    }

    /// Waits `delay`, or less when the responder stops; whether it still
    /// runs.
    fn pause(&self, delay: Duration) -> bool {
        let deadline = Instant::now() + delay;
        let mut state = self.lock();
        loop {
            let left = deadline.saturating_duration_since(Instant::now());
            if state.stopping || left.is_zero() {
                return !state.stopping;
            }
            state = self
                .changed
                .wait_timeout(state, left)
                .unwrap_or_else(|e| e.into_inner())
                .0;
        }
    }

    /// The act armed for `step` in a session whose lines so far are
    /// `transcript` (in capitals), taken.
    fn take_script(&self, step: Step, transcript: &str) -> Option<Act> {
        let mut state = self.lock();
        let i = state
            .scripts
            .iter()
            .position(|s| s.step == step && transcript.contains(&s.holding))?;
        Some(state.scripts.remove(i).act)
    }

    /// Records a line; its index, for its answer.
    fn record_line(&self, conn: u64, line: String) -> usize {
        let mut state = self.lock();
        state.lines.push(SmtpLine {
            conn,
            line,
            at: Instant::now(),
            answer: None,
        });
        self.changed.notify_all();
        state.lines.len() - 1
    }

    fn record_answer(&self, index: usize, answer: &str) {
        let mut state = self.lock();
        if let Some(line) = state.lines.get_mut(index) {
            line.answer = Some(answer.trim_end().to_owned());
        }
        self.changed.notify_all();
    }

    fn record_message(&self, message: Received) {
        self.lock().messages.push(message);
        self.changed.notify_all();
    }
}

fn accept_loop(listener: &TcpListener, shared: &Arc<Shared>, server: &session::Server) {
    for stream in listener.incoming() {
        let Ok(stream) = stream else { continue };
        let mut state = shared.lock();
        if state.stopping {
            return;
        }
        state.next += 1;
        let conn = state.next;
        let _ = stream.set_nodelay(true);
        let Ok(kept) = stream.try_clone() else {
            continue;
        };
        state.conns.insert(conn, kept);
        drop(state);
        let shared_for_session = Arc::clone(shared);
        let server = server.clone();
        let thread = std::thread::Builder::new()
            .name(format!("smtp-{conn}"))
            .spawn(move || {
                session::serve(&shared_for_session, &server, conn, stream);
                let mut state = shared_for_session.lock();
                if let Some(stream) = state.conns.remove(&conn) {
                    let _ = stream.shutdown(Shutdown::Both);
                }
                shared_for_session.changed.notify_all();
            })
            .expect("cannot start a responder thread");
        shared
            .threads
            .lock()
            .unwrap_or_else(|e| e.into_inner())
            .push(thread);
    }
}

/// Writes `answer` and CRLF, flushed; whether it was written.
fn write_line(to: &mut impl Write, answer: &str) -> bool {
    to.write_all(format!("{answer}\r\n").as_bytes()).is_ok() && to.flush().is_ok()
}
