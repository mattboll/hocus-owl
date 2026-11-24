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
//! between its faults. [`Proxy::smtp`] starts it in front of the bench's
//! SMTP responder ([`crate::Smtp`]): it reads nothing of what passes (TLS
//! from the first byte), so only the faults on bytes and connections
//! apply there.
//!
//! The test's handle and its script are here; the threads that pump and
//! judge are in `pump`, the reading of IMAP's lines in `frame`.

use std::collections::BTreeMap;
use std::net::{Ipv4Addr, Shutdown, SocketAddr, TcpListener, TcpStream};
use std::sync::{Arc, Condvar, Mutex, MutexGuard};
use std::thread::JoinHandle;
use std::time::{Duration, Instant};

use crate::gmail_layer::{self, Gmail, GmailControl};

mod frame;
mod pump;

pub(crate) use frame::{Piece, command, is_tagged};
use pump::accept_loop;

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
    /// The command waits before the server, on cue ([`Proxy::hold`]).
    Held {
        conn: u64,
        tag: String,
        command: String,
    },
    /// The command held goes on ([`Proxy::release`]).
    Released {
        conn: u64,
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
    /// Commands answered `NO` with these words, by the proxy: the verb,
    /// what its line holds (`""` for any), the words.
    answer_no: Vec<(String, String, String)>,
    /// Untagged lines answering a command that hold these words, never
    /// passed on.
    hide: Vec<(String, String)>,
    /// Cues: a command, and words its line holds.
    hold: Vec<(String, String)>,
    /// The budget a new connection gets, while one is armed.
    budget: Option<u64>,
    /// The Gmail layer's settings, when it is on.
    gmail: Option<gmail_layer::Settings>,
    /// Bytes passed as they come, never read as IMAP ([`Proxy::smtp`]).
    opaque: bool,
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
    /// Its command waits on cue, until released: its index in
    /// [`State::commands`].
    held: Option<usize>,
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
        Proxy::launch(target, None, false)
    }

    /// A proxy to `target`, the Dovecot of [`crate::Sandbox::gmail_dovecot`],
    /// that speaks as Gmail does.
    pub fn gmail(target: SocketAddr, layer: Gmail) -> Proxy {
        Proxy::launch(target, Some(layer.settings()), false)
    }

    /// A proxy to `target`, the bench's SMTP responder ([`crate::Smtp`]),
    /// that reads nothing of what passes: [`Proxy::cut`], [`Proxy::delay`],
    /// [`Proxy::freeze`], [`Proxy::refuse`], [`Proxy::limit`] and
    /// [`Proxy::cut_after_bytes`] apply; the faults that name an IMAP
    /// command never fire, and [`Proxy::commands`] stays empty. The
    /// responder scripts SMTP's own steps.
    pub fn smtp(target: SocketAddr) -> Proxy {
        Proxy::launch(target, None, true)
    }

    fn launch(target: SocketAddr, gmail: Option<gmail_layer::Settings>, opaque: bool) -> Proxy {
        let listener =
            TcpListener::bind((Ipv4Addr::LOCALHOST, 0)).expect("a port on 127.0.0.1 for the proxy");
        let addr = listener.local_addr().expect("the proxy's address");
        let shared = Arc::new(Shared::default());
        {
            let mut state = shared.lock();
            state.gmail = gmail;
            state.opaque = opaque;
        }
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
        self.answer_no_where(command, "", words, times);
    }

    /// As [`Proxy::answer_no`], for the next `times` `command`s whose line
    /// holds `holding` (`"UID STORE 7 "`), in any case: one message of a
    /// gesture refused, the others not.
    pub fn answer_no_where(&self, command: &str, holding: &str, words: &str, times: usize) {
        let mut state = self.shared.lock();
        for _ in 0..times {
            state.answer_no.push((
                command.to_ascii_uppercase(),
                holding.to_ascii_uppercase(),
                words.to_owned(),
            ));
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

    /// A cue: the next `command` (`"UID STORE"`…), on any connection,
    /// whose line holds `words` (`"X-GM-LABELS"`, `""` for any), waits
    /// before it reaches the server, until [`Proxy::release`]. Meanwhile
    /// "the phone" acts: between two commands of a gesture, the first
    /// answered, the second not yet sent on ([`Proxy::held`]). The
    /// faults armed for that command meet it once released.
    pub fn hold(&self, command: &str, words: &str) {
        self.shared
            .lock()
            .hold
            .push((command.to_ascii_uppercase(), words.to_ascii_uppercase()));
    }

    /// Waits until a command is held on cue, and gives it; fails the test
    /// after 10 s.
    pub fn held(&self) -> Command {
        self.wait_until(|state| {
            let held = state.conns.values().find_map(|c| c.held)?;
            Some(state.commands[held].clone())
        })
    }

    /// Every command held on cue goes on.
    pub fn release(&self) {
        let mut state = self.shared.lock();
        let State { conns, record, .. } = &mut *state;
        for (conn, c) in conns.iter_mut() {
            if c.held.take().is_some() {
                record.push(Event::Released { conn: *conn });
            }
        }
        self.shared.changed.notify_all();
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

    pub(crate) fn has_gmail_layer(&self) -> bool {
        self.shared.lock().gmail.is_some()
    }

    /// The Gmail layer, to script; the test fails if the proxy has none.
    pub fn gmail_layer(&self) -> GmailControl<'_> {
        assert!(
            self.shared.lock().gmail.is_some(),
            "this proxy has no Gmail layer: start it with Proxy::gmail"
        );
        GmailControl { proxy: self }
    }

    pub(crate) fn with_gmail<R>(&self, f: impl FnOnce(&mut gmail_layer::Settings) -> R) -> R {
        self.layer().with_gmail(f)
    }

    /// The Gmail layer, for the bench's parts that outlive a borrow of the
    /// proxy (the SMTP responder's filing).
    pub(crate) fn layer(&self) -> Layer {
        Layer {
            shared: Arc::clone(&self.shared),
        }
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
        self.wait_until(|state| done(&state.record).then(|| state.record.clone()))
    }

    /// Waits until `found` finds something in the proxy's state; fails the
    /// test after 10 s.
    fn wait_until<T>(&self, found: impl Fn(&State) -> Option<T>) -> T {
        let deadline = Instant::now() + Duration::from_secs(10);
        let mut state = self.shared.lock();
        loop {
            if let Some(found) = found(&state) {
                return found;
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

/// A proxy's Gmail layer, held beyond a borrow of the proxy.
#[derive(Debug, Clone)]
pub(crate) struct Layer {
    shared: Arc<Shared>,
}

impl Layer {
    pub(crate) fn with_gmail<R>(&self, f: impl FnOnce(&mut gmail_layer::Settings) -> R) -> R {
        let mut state = self.shared.lock();
        let out = f(state.gmail.as_mut().expect("a Gmail layer"));
        self.shared.changed.notify_all();
        out
    }

    /// Answers wait, on every connection, until the guard is dropped: a
    /// message the bench files ([`crate::Smtp`], "the phone") is not told
    /// of before its thread is set ([`gmail_layer::Hold`]).
    pub(crate) fn hold(&self) -> HoldGuard {
        self.with_gmail(|s| s.hold(gmail_layer::Hold::Bench));
        HoldGuard {
            layer: self.clone(),
        }
    }
}

/// The bench's hold on a Gmail layer's answers ([`Layer::hold`]).
#[derive(Debug)]
pub(crate) struct HoldGuard {
    layer: Layer,
}

impl Drop for HoldGuard {
    fn drop(&mut self) {
        self.layer
            .with_gmail(|s| s.release(gmail_layer::Hold::Bench));
    }
}

impl State {
    fn open(&self) -> impl Iterator<Item = u64> + '_ {
        self.conns.iter().filter(|(_, c)| !c.cut).map(|(id, _)| *id)
    }
}
