//! The fault proxy (foundations.md, section 8): a TCP proxy in the test's
//! own process, between the client under test and the bench's Dovecot. It
//! reads enough of IMAP to know a command's tag and the server's tagged
//! answer, so it can let a command be done on the server and cut before the
//! client hears it (SYNC-14), which a byte-level proxy cannot.
//!
//! A test scripts it through its methods, at any moment, and reads back what
//! it did ([`Proxy::record`]). Plain threads and blocking sockets: it works
//! under any test, with or without a runtime.

use std::collections::BTreeMap;
use std::io::{ErrorKind, Read, Write};
use std::net::{Ipv4Addr, Shutdown, SocketAddr, TcpListener, TcpStream};
use std::sync::{Arc, Condvar, Mutex, MutexGuard};
use std::thread::JoinHandle;
use std::time::{Duration, Instant};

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
    /// Both ways ended.
    Closed {
        conn: u64,
    },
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
    /// The budget a new connection gets, while one is armed.
    budget: Option<u64>,
    next: u64,
    conns: BTreeMap<u64, Conn>,
    record: Vec<Event>,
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
        let listener =
            TcpListener::bind((Ipv4Addr::LOCALHOST, 0)).expect("a port on 127.0.0.1 for the proxy");
        let addr = listener.local_addr().expect("the proxy's address");
        let shared = Arc::new(Shared::default());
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

    /// What it did, so far.
    pub fn record(&self) -> Vec<Event> {
        self.shared.lock().record.clone()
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
            },
        );
        state.record.push(Event::Accepted { conn });
        shared.changed.notify_all();
        drop(state);

        let mut pumps = shared.pumps.lock().unwrap_or_else(|e| e.into_inner());
        for (direction, from, to) in [
            (Direction::ToServer, up_from, up_to),
            (Direction::ToClient, down_from, down_to),
        ] {
            let shared = Arc::clone(shared);
            let pump = std::thread::Builder::new()
                .name(format!("proxy-{conn}"))
                .spawn(move || pump(&shared, conn, direction, from, to))
                .expect("cannot start a proxy thread");
            pumps.push(pump);
        }
    }
}

/// What to do with a piece of the stream.
enum Verdict {
    /// Pass these bytes, then go on.
    Pass(Vec<u8>),
    /// Pass these bytes, then cut.
    PassThenStop(Vec<u8>),
    /// Pass nothing more.
    Stop,
}

/// One way of one connection.
fn pump(shared: &Shared, conn: u64, direction: Direction, mut from: TcpStream, mut to: TcpStream) {
    let mut framer = Framer::default();
    let mut buf = vec![0u8; 16 * 1024];
    let mut pieces = Vec::new();
    'read: loop {
        let n = match from.read(&mut buf) {
            Ok(0) => break,
            Ok(n) => n,
            Err(e) if e.kind() == ErrorKind::Interrupted => continue,
            Err(_) => break,
        };
        framer.push(&buf[..n], &mut pieces);
        for piece in pieces.drain(..) {
            let (verdict, delay) = judge(shared, conn, direction, piece);
            if !delay.is_zero() {
                std::thread::sleep(delay);
            }
            match verdict {
                Verdict::Pass(bytes) => {
                    if shared.lock().conns.get(&conn).is_none_or(|c| c.cut) {
                        break 'read;
                    }
                    if to.write_all(&bytes).is_err() {
                        break 'read;
                    }
                }
                Verdict::PassThenStop(bytes) => {
                    let _ = to.write_all(&bytes);
                    cut(shared, conn);
                    break 'read;
                }
                Verdict::Stop => {
                    cut(shared, conn);
                    break 'read;
                }
            }
        }
    }
    // One side gone, the connection is over: IMAP has no half-closed
    // connections. What was written still reaches the other side.
    let _ = to.shutdown(Shutdown::Write);
    let mut state = shared.lock();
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
        cut_after_answer,
        drop_command,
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
            (Verdict::Pass(piece.bytes), delay)
        }
        Direction::ToClient => {
            let delay = *delay_to_client;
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
                    let mut bytes = piece.bytes;
                    bytes.truncate(budget.left as usize);
                    record.push(Event::BudgetSpent {
                        conn,
                        bytes: budget.bytes,
                    });
                    return (Verdict::PassThenStop(bytes), delay);
                }
                budget.left -= len;
            }
            (Verdict::Pass(piece.bytes), delay)
        }
    }
}

/// A command line's tag and command, the command in capitals with `UID`'s
/// own: `("a3", "UID MOVE")`.
fn command(line: &[u8]) -> Option<(String, String)> {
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
struct Piece {
    bytes: Vec<u8>,
    /// A line that begins a command or an answer, not one that goes on
    /// after a literal, nor a literal's bytes.
    starts_line: bool,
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
