//! The fault proxy (foundations.md, section 8): a TCP proxy in the test's
//! own process, between the client under test and the bench's Dovecot. It
//! reads enough of IMAP to know a command's tag and the server's tagged
//! answer, so it can let a command be done on the server and cut before the
//! client hears it (SYNC-14), which a byte-level proxy cannot.
//!
//! A test scripts it through its methods, at any moment, and reads back what
//! it did ([`Proxy::record`]). Plain threads and blocking sockets: it works
//! under any test, with or without a runtime.
//!
//! [`Proxy::gmail`] starts it with the Gmail layer ([`crate::gmail_layer`])
//! between its faults.

use std::collections::BTreeMap;
use std::io::{ErrorKind, Read, Write};
use std::net::{Ipv4Addr, Shutdown, SocketAddr, TcpListener, TcpStream};
use std::sync::{Arc, Condvar, Mutex, MutexGuard};
use std::thread::JoinHandle;
use std::time::{Duration, Instant};

use crate::gmail_layer::{self, Gmail, GmailControl, Out};

/// Which way bytes go.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Direction {
    /// From the client to the server: commands.
    ToServer,
    /// From the server to the client: answers.
    ToClient,
}

/// What the proxy did, in order. Connections are numbered from 1 in the
/// order they came, refused ones included.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum Event {
    Accepted {
        conn: u64,
    },
    /// Closed at once: new connections refused.
    Refused {
        conn: u64,
    },
    /// Closed at once: `limit` connections were open.
    OverLimit {
        conn: u64,
        limit: usize,
    },
    /// Cut by [`Proxy::cut`].
    Cut {
        conn: u64,
    },
    /// The server answered `tag`'s `command`; the client never got `answer`
    /// (its tagged line, without CRLF), and the connection was cut.
    CutAfterAnswer {
        conn: u64,
        tag: String,
        command: String,
        answer: String,
    },
    /// The command never reached the server, and the connection was cut.
    Dropped {
        conn: u64,
        tag: String,
        command: String,
    },
    Frozen {
        conn: u64,
    },
    Thawed {
        conn: u64,
    },
    /// The connection carried its budget of bytes from the server, then was
    /// cut.
    BudgetSpent {
        conn: u64,
        bytes: u64,
    },
    /// The client closed its side, or its socket died, while the server's
    /// was open.
    ClientClosed {
        conn: u64,
    },
    /// The command never reached the server: the proxy answered `NO` (see
    /// [`Proxy::answer_no`]).
    AnsweredNo {
        conn: u64,
        tag: String,
        command: String,
    },
    /// Both ways ended.
    Closed {
        conn: u64,
    },
}

/// A command a client wrote, as it wrote it (before the Gmail layer), and
/// the bytes the client was sent while it was the connection's last: our
/// client sends one command at a time, so they are its answer's.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Command {
    pub conn: u64,
    pub tag: String,
    /// `UID FETCH`, `EXAMINE`…
    pub verb: String,
    /// The line without its CRLF; a sign-in's verb only, never its
    /// secrets.
    pub line: String,
    /// When the proxy read it.
    pub at: Instant,
    pub to_client: u64,
}

/// The fault proxy. Stopped, its connections cut, when dropped.
#[derive(Debug)]
pub struct Proxy {
    addr: SocketAddr,
    shared: Arc<Shared>,
    accept: Option<JoinHandle<()>>,
}

#[derive(Debug, Default)]
struct Shared {
    state: Mutex<State>,
    changed: Condvar,
    pumps: Mutex<Vec<JoinHandle<()>>>,
}

#[derive(Debug, Default)]
struct State {
    stopping: bool,
    refuse: bool,
    limit: Option<usize>,
    delay_to_server: Duration,
    delay_to_client: Duration,
    /// Armed faults, each fired by the next matching command, on any
    /// connection.
    cut_after_answer: Vec<String>,
    drop_command: Vec<String>,
    /// Commands answered `NO` with these words, by the proxy.
    answer_no: Vec<(String, String)>,
    /// Untagged lines answering a command that hold these words, never
    /// passed on.
    hide: Vec<(String, String)>,
    /// The budget a new connection gets, while one is armed.
    budget: Option<u64>,
    /// The Gmail layer's settings, when it is on.
    gmail: Option<gmail_layer::Settings>,
    next: u64,
    conns: BTreeMap<u64, Conn>,
    record: Vec<Event>,
    commands: Vec<Command>,
}

#[derive(Debug)]
struct Conn {
    client: TcpStream,
    server: TcpStream,
    frozen: bool,
    cut: bool,
    /// Tags whose tagged answer must not reach the client, with their
    /// command.
    watched: Vec<(String, String)>,
    budget: Option<Budget>,
    /// Ways still running, of two.
    ways: u8,
    /// Its state in the Gmail layer, when it is on.
    gmail: Option<gmail_layer::Session>,
    /// Its last command, in [`State::commands`].
    current: Option<usize>,
}

/// Bytes from the server a connection may carry.
#[derive(Debug, Clone, Copy)]
struct Budget {
    bytes: u64,
    left: u64,
}

impl Budget {
    fn new(bytes: Option<u64>) -> Option<Budget> {
        bytes.map(|bytes| Budget { bytes, left: bytes })
    }
}

impl Conn {
    fn cut(&mut self) {
        self.cut = true;
        let _ = self.client.shutdown(Shutdown::Both);
        let _ = self.server.shutdown(Shutdown::Both);
    }
}

impl Proxy {
    /// A proxy on a free port of 127.0.0.1, to `target`.
    pub fn start(target: SocketAddr) -> Proxy {
        Proxy::launch(target, None)
    }

    /// A proxy to `target`, the Dovecot of [`crate::Sandbox::gmail_dovecot`],
    /// that speaks as Gmail does.
    pub fn gmail(target: SocketAddr, layer: Gmail) -> Proxy {
        Proxy::launch(target, Some(layer.settings()))
    }

    fn launch(target: SocketAddr, gmail: Option<gmail_layer::Settings>) -> Proxy {
        let listener =
            TcpListener::bind((Ipv4Addr::LOCALHOST, 0)).expect("a port on 127.0.0.1 for the proxy");
        let addr = listener.local_addr().expect("the proxy's address");
        let shared = Arc::new(Shared::default());
        shared.lock().gmail = gmail;
        let accept = {
            let shared = Arc::clone(&shared);
            std::thread::Builder::new()
                .name("proxy-accept".into())
                .spawn(move || accept_loop(&listener, target, &shared))
                .expect("cannot start the proxy's thread")
        };
        Proxy {
            addr,
            shared,
            accept: Some(accept),
        }
    }

    /// Where the client connects.
    pub fn addr(&self) -> SocketAddr {
        self.addr
    }

    pub fn port(&self) -> u16 {
        self.addr.port()
    }

    /// Cuts every open connection, now.
    pub fn cut(&self) {
        let mut state = self.shared.lock();
        let ids: Vec<u64> = state.open().collect();
        for conn in ids {
            state.conns.get_mut(&conn).expect("open").cut();
            state.record.push(Event::Cut { conn });
        }
        self.shared.changed.notify_all();
    }

    /// The next `command` (`"UID MOVE"`, `"APPEND"`…) is let through; once
    /// the server has answered it, its tagged answer is held back and the
    /// connection cut: the client cannot know it was done (SYNC-14).
    pub fn cut_after_answer(&self, command: &str) {
        self.shared
            .lock()
            .cut_after_answer
            .push(command.to_ascii_uppercase());
    }

    /// The next `command` never reaches the server; the connection is cut
    /// instead.
    pub fn drop_command(&self, command: &str) {
        self.shared
            .lock()
            .drop_command
            .push(command.to_ascii_uppercase());
    }

    /// The next `times` `command`s, on any connection, never reach the
    /// server: the proxy answers each `tag NO words` (`[UNAVAILABLE]…`,
    /// SYNC-52), and the connection goes on.
    pub fn answer_no(&self, command: &str, words: &str, times: usize) {
        let mut state = self.shared.lock();
        for _ in 0..times {
            state
                .answer_no
                .push((command.to_ascii_uppercase(), words.to_owned()));
        }
    }

    /// From now on, an untagged line answering `command` (`"EXAMINE"`…)
    /// that holds `words` (`"[UIDVALIDITY "`) never reaches the client, on
    /// any connection: a server that leaves out what it must. Until
    /// [`Proxy::show_all`].
    pub fn hide_in_answers(&self, command: &str, words: &str) {
        self.shared
            .lock()
            .hide
            .push((command.to_ascii_uppercase(), words.to_owned()));
    }

    /// Every answer passed whole again.
    pub fn show_all(&self) {
        self.shared.lock().hide.clear();
    }

    /// Holds each piece of what goes `direction` for `by` before passing
    /// it on; zero for none.
    pub fn delay(&self, direction: Direction, by: Duration) {
        let mut state = self.shared.lock();
        match direction {
            Direction::ToServer => state.delay_to_server = by,
            Direction::ToClient => state.delay_to_client = by,
        }
    }

    /// Every open connection stays open and passes nothing, either way,
    /// until [`Proxy::thaw`] (SYNC-60).
    pub fn freeze(&self) {
        self.set_frozen(true);
    }

    pub fn thaw(&self) {
        self.set_frozen(false);
    }

    fn set_frozen(&self, frozen: bool) {
        let mut state = self.shared.lock();
        let ids: Vec<u64> = state.open().collect();
        for conn in ids {
            let c = state.conns.get_mut(&conn).expect("open");
            if c.frozen != frozen {
                c.frozen = frozen;
                state.record.push(if frozen {
                    Event::Frozen { conn }
                } else {
                    Event::Thawed { conn }
                });
            }
        }
        self.shared.changed.notify_all();
    }

    /// New connections are closed at once while `refuse` holds.
    pub fn refuse(&self, refuse: bool) {
        self.shared.lock().refuse = refuse;
    }

    /// A new connection is closed at once while `limit` are open (SYNC-51);
    /// `None` for no limit.
    pub fn limit(&self, limit: Option<usize>) {
        self.shared.lock().limit = limit;
    }

    /// Each connection, open or to come, is cut once it has carried `bytes`
    /// more from the server (SYNC-50); `None` for no budget.
    pub fn cut_after_bytes(&self, bytes: Option<u64>) {
        let mut state = self.shared.lock();
        state.budget = bytes;
        let ids: Vec<u64> = state.open().collect();
        for conn in ids {
            state.conns.get_mut(&conn).expect("open").budget = Budget::new(bytes);
        }
    }

    /// The Gmail layer, to script; the test fails if the proxy has none.
    pub fn gmail_layer(&self) -> GmailControl<'_> {
        assert!(
            self.shared.lock().gmail.is_some(),
            "this proxy has no Gmail layer: start it with Proxy::gmail"
        );
        GmailControl { proxy: self }
    }

    pub(crate) fn with_gmail(&self, f: impl FnOnce(&mut gmail_layer::Settings)) {
        f(self.shared.lock().gmail.as_mut().expect("a Gmail layer"));
    }

    /// Cuts each open connection whose Gmail layer's session `cut` names;
    /// how many.
    pub(crate) fn cut_where(
        &self,
        cut: impl Fn(&gmail_layer::Settings, &gmail_layer::Session) -> bool,
    ) -> usize {
        let mut state = self.shared.lock();
        let State {
            conns,
            gmail,
            record,
            ..
        } = &mut *state;
        let Some(settings) = gmail.as_ref() else {
            return 0;
        };
        let mut n = 0;
        for (id, c) in conns.iter_mut() {
            if !c.cut
                && c.gmail
                    .as_ref()
                    .is_some_and(|session| cut(settings, session))
            {
                c.cut();
                record.push(Event::Cut { conn: *id });
                n += 1;
            }
        }
        self.shared.changed.notify_all();
        n
    }

    /// What it did, so far.
    pub fn record(&self) -> Vec<Event> {
        self.shared.lock().record.clone()
    }

    /// The commands clients wrote, so far, with what each was answered.
    pub fn commands(&self) -> Vec<Command> {
        self.shared.lock().commands.clone()
    }

    /// Waits until the record satisfies `done`, and gives it; fails the test
    /// after 10 s.
    pub fn wait_for(&self, done: impl Fn(&[Event]) -> bool) -> Vec<Event> {
        let deadline = Instant::now() + Duration::from_secs(10);
        let mut state = self.shared.lock();
        loop {
            if done(&state.record) {
                return state.record.clone();
            }
            let left = deadline.saturating_duration_since(Instant::now());
            assert!(
                !left.is_zero(),
                "the proxy's record did not come to what the test waits for: {:#?}",
                state.record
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

impl Drop for Proxy {
    fn drop(&mut self) {
        {
            let mut state = self.shared.lock();
            state.stopping = true;
            for conn in state.conns.values_mut() {
                conn.cut();
            }
        }
        self.shared.changed.notify_all();
        // Wakes the accepting thread, which then sees it must stop.
        let _ = TcpStream::connect(self.addr);
        if let Some(accept) = self.accept.take() {
            let _ = accept.join();
        }
        let pumps =
            std::mem::take(&mut *self.shared.pumps.lock().unwrap_or_else(|e| e.into_inner()));
        for pump in pumps {
            let _ = pump.join();
        }
    }
}

impl Shared {
    fn lock(&self) -> MutexGuard<'_, State> {
        self.state.lock().unwrap_or_else(|e| e.into_inner())
    }
}

impl State {
    fn open(&self) -> impl Iterator<Item = u64> + '_ {
        self.conns.iter().filter(|(_, c)| !c.cut).map(|(id, _)| *id)
    }
}

fn accept_loop(listener: &TcpListener, target: SocketAddr, shared: &Arc<Shared>) {
    for client in listener.incoming() {
        let Ok(client) = client else { continue };
        let mut state = shared.lock();
        if state.stopping {
            return;
        }
        state.next += 1;
        let conn = state.next;
        if state.refuse {
            state.record.push(Event::Refused { conn });
            shared.changed.notify_all();
            continue;
        }
        if let Some(limit) = state.limit
            && state.conns.len() >= limit
        {
            state.record.push(Event::OverLimit { conn, limit });
            shared.changed.notify_all();
            continue;
        }
        let Ok(server) = TcpStream::connect(target) else {
            // The server is gone: the client sees its connection end, as it
            // would without the proxy.
            continue;
        };
        let _ = client.set_nodelay(true);
        // What the proxy counts as sent is what it wrote: little may wait
        // in its own socket, so a client killed costs what it had been
        // sent, near enough (S30's tests).
        let _ = rustix::net::sockopt::set_socket_send_buffer_size(&client, 16 * 1024);
        let _ = server.set_nodelay(true);
        let streams = (|| {
            Some((
                client.try_clone().ok()?,
                server.try_clone().ok()?,
                client.try_clone().ok()?,
                server.try_clone().ok()?,
            ))
        })();
        let Some((up_from, up_to, down_to, down_from)) = streams else {
            continue;
        };
        let budget = Budget::new(state.budget);
        let gmail = state
            .gmail
            .as_ref()
            .map(|_| gmail_layer::Session::default());
        state.conns.insert(
            conn,
            Conn {
                client,
                server,
                frozen: false,
                cut: false,
                watched: Vec::new(),
                budget,
                ways: 2,
                gmail,
                current: None,
            },
        );
        state.record.push(Event::Accepted { conn });
        shared.changed.notify_all();
        drop(state);

        // Both ways write to the client: the layer's own answers go up the
        // way commands come. One whole piece at a time.
        let client = Arc::new(Mutex::new(down_to));
        let mut pumps = shared.pumps.lock().unwrap_or_else(|e| e.into_inner());
        for (direction, from) in [
            (Direction::ToServer, up_from),
            (Direction::ToClient, down_from),
        ] {
            let shared = Arc::clone(shared);
            let ends = Ends {
                server: up_to.try_clone().ok(),
                client: Arc::clone(&client),
            };
            let pump = std::thread::Builder::new()
                .name(format!("proxy-{conn}"))
                .spawn(move || pump(&shared, conn, direction, from, ends))
                .expect("cannot start a proxy thread");
            pumps.push(pump);
        }
    }
}

/// What to do with a piece of the stream.
enum Verdict {
    /// Pass it, then go on.
    Pass(Piece),
    /// Pass nothing: answer the client this instead, then go on.
    Answer(Vec<u8>),
    /// Pass it, then cut.
    PassThenStop(Piece),
    /// Pass nothing more.
    Stop,
}

/// Where a way writes.
struct Ends {
    server: Option<TcpStream>,
    client: Arc<Mutex<TcpStream>>,
}

/// One way of one connection.
fn pump(shared: &Shared, conn: u64, direction: Direction, mut from: TcpStream, mut ends: Ends) {
    let mut framer = Framer::default();
    let mut buf = vec![0u8; 16 * 1024];
    let mut pieces = Vec::new();
    let mut ended_by_client = false;
    'read: loop {
        let n = match from.read(&mut buf) {
            Ok(0) => {
                ended_by_client = direction == Direction::ToServer;
                break;
            }
            Ok(n) => n,
            Err(e) if e.kind() == ErrorKind::Interrupted => continue,
            Err(_) => {
                ended_by_client = direction == Direction::ToServer;
                break;
            }
        };
        framer.push(&buf[..n], &mut pieces);
        for piece in pieces.drain(..) {
            let go_on = match direction {
                Direction::ToServer => to_server(shared, conn, piece, &mut ends),
                Direction::ToClient => layer_down(shared, conn, piece)
                    .into_iter()
                    .all(|piece| to_client(shared, conn, piece, &ends.client)),
            };
            if !go_on {
                break 'read;
            }
        }
    }
    // One side gone, the connection is over: IMAP has no half-closed
    // connections. What was written still reaches the other side.
    match direction {
        Direction::ToServer => {
            if let Some(server) = &ends.server {
                let _ = server.shutdown(Shutdown::Write);
            }
        }
        Direction::ToClient => {
            let client = ends.client.lock().unwrap_or_else(|e| e.into_inner());
            let _ = client.shutdown(Shutdown::Write);
        }
    }
    let mut state = shared.lock();
    // Only when the client went first: after the server's end, its close
    // is the answer to it.
    if ended_by_client
        && state
            .conns
            .get(&conn)
            .is_some_and(|c| !c.cut && c.ways == 2)
    {
        state.record.push(Event::ClientClosed { conn });
    }
    if let Some(c) = state.conns.get_mut(&conn) {
        let _ = c.client.shutdown(Shutdown::Both);
        let _ = c.server.shutdown(Shutdown::Both);
        c.ways -= 1;
        if c.ways == 0 {
            state.conns.remove(&conn);
            state.record.push(Event::Closed { conn });
        }
    }
    shared.changed.notify_all();
}

/// A piece of a command: the faults judge it as the client wrote it, then
/// the layer, if on, makes it what Dovecot gets and may answer itself.
/// Whether the way goes on.
fn to_server(shared: &Shared, conn: u64, piece: Piece, ends: &mut Ends) -> bool {
    let (verdict, delay) = judge(shared, conn, Direction::ToServer, piece);
    if !delay.is_zero() {
        std::thread::sleep(delay);
    }
    let (piece, then_stop) = match verdict {
        Verdict::Pass(piece) => (piece, false),
        Verdict::PassThenStop(piece) => (piece, true),
        Verdict::Answer(bytes) => {
            return to_client(shared, conn, Piece::whole(bytes), &ends.client);
        }
        Verdict::Stop => {
            cut(shared, conn);
            return false;
        }
    };
    for out in layer_up(shared, conn, piece) {
        match out {
            Out::Server(bytes) => {
                if shared.lock().conns.get(&conn).is_none_or(|c| c.cut) {
                    return false;
                }
                let Some(server) = &mut ends.server else {
                    return false;
                };
                if server.write_all(&bytes).is_err() {
                    return false;
                }
            }
            Out::Client(bytes) => {
                if !to_client(shared, conn, Piece::whole(bytes), &ends.client) {
                    return false;
                }
            }
            Out::Close => {
                cut(shared, conn);
                return false;
            }
        }
    }
    if then_stop {
        cut(shared, conn);
    }
    !then_stop
}

/// A piece of an answer, the layer's or the server's past the layer: the
/// faults judge it as the client would read it. Whether the way goes on.
fn to_client(shared: &Shared, conn: u64, piece: Piece, client: &Mutex<TcpStream>) -> bool {
    let (verdict, delay) = judge(shared, conn, Direction::ToClient, piece);
    if !delay.is_zero() {
        std::thread::sleep(delay);
    }
    match verdict {
        Verdict::Pass(piece) => {
            if shared.lock().conns.get(&conn).is_none_or(|c| c.cut) {
                return false;
            }
            let mut client = client.lock().unwrap_or_else(|e| e.into_inner());
            client.write_all(&piece.bytes).is_ok()
        }
        Verdict::PassThenStop(piece) => {
            let mut client = client.lock().unwrap_or_else(|e| e.into_inner());
            let _ = client.write_all(&piece.bytes);
            drop(client);
            cut(shared, conn);
            false
        }
        Verdict::Answer(bytes) => {
            let mut client = client.lock().unwrap_or_else(|e| e.into_inner());
            client.write_all(&bytes).is_ok()
        }
        Verdict::Stop => {
            cut(shared, conn);
            false
        }
    }
}

/// What the Gmail layer makes of a piece of a command; the piece as it is
/// without the layer.
fn layer_up(shared: &Shared, conn: u64, piece: Piece) -> Vec<Out> {
    let mut state = shared.lock();
    let State { conns, gmail, .. } = &mut *state;
    match (gmail, conns.get_mut(&conn).and_then(|c| c.gmail.as_mut())) {
        (Some(settings), Some(session)) => gmail_layer::up(settings, session, piece),
        _ => vec![Out::Server(piece.bytes)],
    }
}

/// The whole answers the Gmail layer makes of a piece from the server; the
/// piece as it is without the layer.
fn layer_down(shared: &Shared, conn: u64, piece: Piece) -> Vec<Piece> {
    let mut state = shared.lock();
    let State { conns, gmail, .. } = &mut *state;
    match (gmail, conns.get_mut(&conn).and_then(|c| c.gmail.as_mut())) {
        (Some(settings), Some(session)) => gmail_layer::down(settings, session, piece),
        _ => vec![piece],
    }
}

fn cut(shared: &Shared, conn: u64) {
    if let Some(c) = shared.lock().conns.get_mut(&conn) {
        c.cut();
    }
    shared.changed.notify_all();
}

/// Decides on a piece, under the lock, after waiting out a freeze; gives
/// the delay to keep before acting on it.
fn judge(shared: &Shared, conn: u64, direction: Direction, piece: Piece) -> (Verdict, Duration) {
    let mut state = shared.lock();
    loop {
        match state.conns.get(&conn) {
            None => return (Verdict::Stop, Duration::ZERO),
            Some(c) if c.cut => return (Verdict::Stop, Duration::ZERO),
            Some(c) if c.frozen => {
                state = shared
                    .changed
                    .wait(state)
                    .unwrap_or_else(|e| e.into_inner());
            }
            Some(_) => break,
        }
    }
    let State {
        conns,
        record,
        commands,
        cut_after_answer,
        drop_command,
        answer_no,
        hide,
        delay_to_server,
        delay_to_client,
        ..
    } = &mut *state;
    let c = conns.get_mut(&conn).expect("checked above");
    match direction {
        Direction::ToServer => {
            let delay = *delay_to_server;
            if piece.starts_line
                && let Some((tag, command)) = command(&piece.bytes)
            {
                let line = if matches!(command.as_str(), "LOGIN" | "AUTHENTICATE") {
                    format!("{tag} {command}")
                } else {
                    String::from_utf8_lossy(&piece.bytes).trim_end().to_owned()
                };
                c.current = Some(commands.len());
                commands.push(Command {
                    conn,
                    tag: tag.clone(),
                    verb: command.clone(),
                    line,
                    at: Instant::now(),
                    to_client: 0,
                });
                if let Some(i) = answer_no.iter().position(|(d, _)| *d == command) {
                    let (_, words) = answer_no.remove(i);
                    record.push(Event::AnsweredNo {
                        conn,
                        tag: tag.clone(),
                        command,
                    });
                    return (
                        Verdict::Answer(format!("{tag} NO {words}\r\n").into_bytes()),
                        delay,
                    );
                }
                if let Some(i) = drop_command.iter().position(|d| *d == command) {
                    drop_command.remove(i);
                    record.push(Event::Dropped { conn, tag, command });
                    return (Verdict::Stop, Duration::ZERO);
                }
                if let Some(i) = cut_after_answer.iter().position(|d| *d == command) {
                    cut_after_answer.remove(i);
                    // Watched before the command leaves: its answer cannot
                    // come first.
                    c.watched.push((tag, command));
                }
            }
            (Verdict::Pass(piece), delay)
        }
        Direction::ToClient => {
            let delay = *delay_to_client;
            if piece.starts_line
                && piece.ends
                && piece.bytes.starts_with(b"* ")
                && let Some(current) = c.current
                && hide.iter().any(|(command, words)| {
                    commands[current].verb == *command
                        && piece
                            .bytes
                            .windows(words.len())
                            .any(|w| w == words.as_bytes())
                })
            {
                return (Verdict::Answer(Vec::new()), delay);
            }
            if let Some(current) = c.current {
                commands[current].to_client += piece.bytes.len() as u64;
            }
            if piece.starts_line
                && let Some(i) = c
                    .watched
                    .iter()
                    .position(|(tag, _)| is_tagged(&piece.bytes, tag))
            {
                let (tag, command) = c.watched.remove(i);
                let answer = String::from_utf8_lossy(&piece.bytes).trim_end().to_owned();
                record.push(Event::CutAfterAnswer {
                    conn,
                    tag,
                    command,
                    answer,
                });
                return (Verdict::Stop, Duration::ZERO);
            }
            if let Some(budget) = &mut c.budget {
                let len = piece.bytes.len() as u64;
                if len >= budget.left {
                    let mut piece = piece;
                    piece.bytes.truncate(budget.left as usize);
                    record.push(Event::BudgetSpent {
                        conn,
                        bytes: budget.bytes,
                    });
                    return (Verdict::PassThenStop(piece), delay);
                }
                budget.left -= len;
            }
            (Verdict::Pass(piece), delay)
        }
    }
}

/// A command line's tag and command, the command in capitals with `UID`'s
/// own: `("a3", "UID MOVE")`.
pub(crate) fn command(line: &[u8]) -> Option<(String, String)> {
    let line = std::str::from_utf8(line).ok()?;
    let mut words = line.split_ascii_whitespace();
    let tag = words.next()?.to_owned();
    let mut command = words.next()?.to_ascii_uppercase();
    if command == "UID" {
        command.push(' ');
        command.push_str(&words.next()?.to_ascii_uppercase());
    }
    Some((tag, command))
}

/// Whether a line from the server is `tag`'s tagged answer.
fn is_tagged(line: &[u8], tag: &str) -> bool {
    line.strip_prefix(tag.as_bytes())
        .is_some_and(|rest| rest.first() == Some(&b' '))
}

/// A piece of one way's stream: a whole line, or a part of a literal.
#[derive(Debug, PartialEq, Eq)]
pub(crate) struct Piece {
    pub(crate) bytes: Vec<u8>,
    /// A line that begins a command or an answer, not one that goes on
    /// after a literal, nor a literal's bytes.
    pub(crate) starts_line: bool,
    /// A literal's bytes.
    pub(crate) literal: bool,
    /// A line that announces no literal: the command or answer ends with
    /// it.
    pub(crate) ends: bool,
}

impl Piece {
    /// A whole command or answer, literals and all.
    pub(crate) fn whole(bytes: Vec<u8>) -> Piece {
        Piece {
            bytes,
            starts_line: true,
            literal: false,
            ends: true,
        }
    }
}

/// Cuts a way's stream into lines and literals (`{N}`, `{N+}`, `~{N}`), so
/// that a tag is looked for at the start of lines only, never in a
/// message's bytes.
#[derive(Debug)]
struct Framer {
    line: Vec<u8>,
    starts_line: bool,
    literal: u64,
}

impl Default for Framer {
    fn default() -> Self {
        Framer {
            line: Vec::new(),
            starts_line: true,
            literal: 0,
        }
    }
}

impl Framer {
    fn push(&mut self, mut data: &[u8], out: &mut Vec<Piece>) {
        while !data.is_empty() {
            if self.literal > 0 {
                let take = data.len().min(self.literal as usize);
                out.push(Piece {
                    bytes: data[..take].to_vec(),
                    starts_line: false,
                    literal: true,
                    ends: false,
                });
                self.literal -= take as u64;
                data = &data[take..];
                continue;
            }
            match data.iter().position(|b| *b == b'\n') {
                Some(end) => {
                    self.line.extend_from_slice(&data[..=end]);
                    data = &data[end + 1..];
                    let line = std::mem::take(&mut self.line);
                    let literal = literal_len(&line);
                    out.push(Piece {
                        bytes: line,
                        starts_line: self.starts_line,
                        literal: false,
                        ends: literal.is_none(),
                    });
                    match literal {
                        Some(len) => {
                            self.literal = len;
                            self.starts_line = false;
                        }
                        None => self.starts_line = true,
                    }
                }
                None => {
                    self.line.extend_from_slice(data);
                    data = &[];
                }
            }
        }
    }
}

/// The length of the literal a line announces at its end, if it does.
fn literal_len(line: &[u8]) -> Option<u64> {
    let line = line.strip_suffix(b"\n")?;
    let line = line.strip_suffix(b"\r").unwrap_or(line);
    let inner = line.strip_suffix(b"}")?;
    let open = inner.iter().rposition(|b| *b == b'{')?;
    let digits = &inner[open + 1..];
    let digits = digits
        .strip_suffix(b"+")
        .or_else(|| digits.strip_suffix(b"-"))
        .unwrap_or(digits);
    if digits.is_empty() || !digits.iter().all(u8::is_ascii_digit) {
        return None;
    }
    std::str::from_utf8(digits).ok()?.parse().ok()
}

#[cfg(test)]
mod tests {
    use super::*;

    fn frame(chunks: &[&[u8]]) -> Vec<(String, bool)> {
        let mut framer = Framer::default();
        let mut out = Vec::new();
        for chunk in chunks {
            framer.push(chunk, &mut out);
        }
        out.into_iter()
            .map(|p| (String::from_utf8(p.bytes).unwrap(), p.starts_line))
            .collect()
    }

    #[test]
    fn a_tag_inside_a_literal_is_not_a_line() {
        let pieces = frame(&[
            b"* 1 FETCH (BODY[] {12}\r\na3 OK fake\r\n",
            b")\r\na3 O",
            b"K done\r\n",
        ]);
        assert_eq!(
            pieces,
            [
                ("* 1 FETCH (BODY[] {12}\r\n".to_owned(), true),
                ("a3 OK fake\r\n".to_owned(), false),
                (")\r\n".to_owned(), false),
                ("a3 OK done\r\n".to_owned(), true),
            ]
        );
    }

    #[test]
    fn literals_of_every_kind() {
        assert_eq!(literal_len(b"a1 APPEND INBOX {310}\r\n"), Some(310));
        assert_eq!(literal_len(b"a1 APPEND INBOX {310+}\r\n"), Some(310));
        assert_eq!(literal_len(b"a1 APPEND INBOX ~{7}\r\n"), Some(7));
        assert_eq!(literal_len(b"a1 APPEND INBOX {0}\r\n"), Some(0));
        assert_eq!(literal_len(b"a1 NOOP\r\n"), None);
        assert_eq!(literal_len(b"a1 LOGIN {x}\r\n"), None);
        // An empty literal: what follows goes on with the same line.
        assert_eq!(
            frame(&[b"a1 X {0}\r\n rest\r\na2 NOOP\r\n"]),
            [
                ("a1 X {0}\r\n".to_owned(), true),
                (" rest\r\n".to_owned(), false),
                ("a2 NOOP\r\n".to_owned(), true),
            ]
        );
    }

    #[test]
    fn commands_and_tagged_answers() {
        assert_eq!(
            command(b"a3 uid move 1:3 Archive\r\n"),
            Some(("a3".to_owned(), "UID MOVE".to_owned()))
        );
        assert_eq!(
            command(b"a4 NOOP\r\n"),
            Some(("a4".to_owned(), "NOOP".to_owned()))
        );
        assert!(is_tagged(b"a3 OK Move completed\r\n", "a3"));
        assert!(!is_tagged(b"a30 OK\r\n", "a3"));
        assert!(!is_tagged(b"* OK [COPYUID 1 1 1]\r\n", "a3"));
    }
}
