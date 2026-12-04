//! The proxy's threads: each connection accepted, then pumped both ways,
//! each piece judged against what the test scripted, the Gmail layer
//! between.

use std::io::{ErrorKind, Read, Write};
use std::net::{Shutdown, SocketAddr, TcpListener, TcpStream};
use std::sync::{Arc, Mutex};
use std::time::{Duration, Instant};

use super::frame::{Framer, Piece, command, is_tagged};
use super::{Budget, Command, Conn, Direction, Event, Shared, State};
use crate::gmail_layer::{self, Job, Out};

pub(super) fn accept_loop(listener: &TcpListener, target: SocketAddr, shared: &Arc<Shared>) {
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
            .map(|_| gmail_layer::Session::new(conn));
        state.conns.insert(
            conn,
            Conn {
                client,
                server,
                frozen: false,
                held: None,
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

        // Both ways write to both ends: the layer's own answers go up the
        // way commands come, and its writes' commands down the way answers
        // do. One whole piece at a time.
        let client = Arc::new(Mutex::new(down_to));
        let server = Arc::new(Mutex::new(up_to));
        let mut pumps = shared.pumps.lock().unwrap_or_else(|e| e.into_inner());
        for (direction, from) in [
            (Direction::ToServer, up_from),
            (Direction::ToClient, down_from),
        ] {
            let shared = Arc::clone(shared);
            let ends = Ends {
                server: Arc::clone(&server),
                client: Arc::clone(&client),
                target,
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

/// Where a way writes, and the server the Gmail layer's own connection
/// reaches.
struct Ends {
    server: Arc<Mutex<TcpStream>>,
    client: Arc<Mutex<TcpStream>>,
    target: SocketAddr,
}

/// One way of one connection.
fn pump(shared: &Shared, conn: u64, direction: Direction, mut from: TcpStream, ends: Ends) {
    let mut framer = if shared.lock().opaque {
        Framer::opaque()
    } else {
        Framer::default()
    };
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
                Direction::ToServer => {
                    // A command answered here instead of passed: a literal
                    // it announced waits for a `+` that never comes, so
                    // none follows.
                    let literal = !piece.ends && synchronising(&piece.bytes);
                    let (go_on, answered) = to_server(shared, conn, piece, &ends);
                    if answered && literal {
                        framer.no_literal();
                    }
                    go_on
                }
                Direction::ToClient => {
                    let down = layer_down(shared, conn, piece);
                    down.pieces
                        .into_iter()
                        .all(|piece| to_client(shared, conn, piece, &ends.client))
                        && down.act.is_none_or(|job| act(shared, conn, job, &ends))
                }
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
            let server = ends.server.lock().unwrap_or_else(|e| e.into_inner());
            let _ = server.shutdown(Shutdown::Write);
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
            // An APPEND whose answer never came holds nothing any more.
            if let Some(settings) = state.gmail.as_mut() {
                settings.release_all(gmail_layer::Hold::Conn(conn));
            }
        }
    }
    shared.changed.notify_all();
}

/// Whether a command line announces a synchronising literal (`{N}`, not
/// `{N+}`): the client sends it only after the server's `+`.
fn synchronising(line: &[u8]) -> bool {
    let line = line.strip_suffix(b"\n").unwrap_or(line);
    let line = line.strip_suffix(b"\r").unwrap_or(line);
    line.strip_suffix(b"}")
        .and_then(|inner| {
            inner
                .iter()
                .rposition(|b| *b == b'{')
                .map(|o| &inner[o + 1..])
        })
        .is_some_and(|digits| !digits.is_empty() && digits.iter().all(u8::is_ascii_digit))
}

/// A piece of a command: the faults judge it as the client wrote it, then
/// the layer, if on, makes it what Dovecot gets and may answer itself.
/// Whether the way goes on, and whether the faults answered it instead of
/// the server.
fn to_server(shared: &Shared, conn: u64, piece: Piece, ends: &Ends) -> (bool, bool) {
    let (verdict, delay) = judge(shared, conn, Direction::ToServer, piece);
    if !delay.is_zero() {
        std::thread::sleep(delay);
    }
    let (piece, then_stop) = match verdict {
        Verdict::Pass(piece) => (piece, false),
        Verdict::PassThenStop(piece) => (piece, true),
        Verdict::Answer(bytes) => {
            return (
                to_client(shared, conn, Piece::whole(bytes), &ends.client),
                true,
            );
        }
        Verdict::Stop => {
            cut(shared, conn);
            return (false, false);
        }
    };
    for out in layer_up(shared, conn, piece) {
        let go_on = match out {
            Out::Server(bytes) => to_server_as_is(shared, conn, &bytes, &ends.server),
            Out::Client(bytes) => to_client(shared, conn, Piece::whole(bytes), &ends.client),
            Out::Act(job) => act(shared, conn, job, ends),
            Out::Resync(bytes) => {
                to_server_as_is(shared, conn, &bytes, &ends.server) && resynced(shared, conn)
            }
            Out::Close => {
                cut(shared, conn);
                false
            }
        };
        if !go_on {
            return (false, false);
        }
    }
    if then_stop {
        cut(shared, conn);
    }
    (!then_stop, false)
}

/// Once the layer's `NOOP` is answered ([`Out::Resync`]). Whether the way
/// goes on.
fn resynced(shared: &Shared, conn: u64) -> bool {
    let mut state = shared.lock();
    loop {
        let Some(c) = state.conns.get(&conn).filter(|c| !c.cut) else {
            return false;
        };
        if state.stopping
            || !c
                .gmail
                .as_ref()
                .is_some_and(gmail_layer::Session::resyncing)
        {
            return !state.stopping;
        }
        state = shared
            .changed
            .wait(state)
            .unwrap_or_else(|e| e.into_inner());
    }
}

/// Bytes the faults and the layer are done with, to the server. Whether
/// the way goes on.
fn to_server_as_is(shared: &Shared, conn: u64, bytes: &[u8], server: &Mutex<TcpStream>) -> bool {
    if shared.lock().conns.get(&conn).is_none_or(|c| c.cut) {
        return false;
    }
    let mut server = server.lock().unwrap_or_else(|e| e.into_inner());
    server.write_all(bytes).is_ok()
}

/// The Gmail layer's write, out of the lock (it waits on Dovecot): its
/// lines to the client, then its command to the server, the layer told
/// first how to read the answer. Whether the way goes on.
fn act(shared: &Shared, conn: u64, job: Job, ends: &Ends) -> bool {
    let moves = job.moves();
    if moves {
        let mut state = shared.lock();
        // One move at a time: each one whole to the other connections.
        while !state.stopping && state.gmail.as_ref().is_some_and(|s| s.moving_for(conn)) {
            state = shared
                .changed
                .wait(state)
                .unwrap_or_else(|e| e.into_inner());
        }
        if let Some(settings) = state.gmail.as_mut() {
            settings.set_moving(Some(conn));
        }
    }
    let acted = gmail_layer::act(job, ends.target);
    {
        let mut state = shared.lock();
        let State { conns, gmail, .. } = &mut *state;
        if moves {
            for (_, c) in conns.iter_mut().filter(|(c, _)| **c != conn) {
                if let Some(session) = c.gmail.as_mut() {
                    session.moved_elsewhere();
                }
            }
        }
        if let Some(settings) = gmail {
            if moves {
                settings.set_moving(None);
            }
            settings.moved(&acted.moved);
            if let Some((new, reference)) = acted.joined {
                settings.join(new, reference);
            }
            if acted.release {
                settings.release(gmail_layer::Hold::Conn(conn));
            }
        }
        shared.changed.notify_all();
        if let Some((tag, pending)) = acted.pending
            && let Some(session) = conns.get_mut(&conn).and_then(|c| c.gmail.as_mut())
        {
            session.expect(tag, pending);
        }
    }
    (acted.client.is_empty() || to_client(shared, conn, Piece::whole(acted.client), &ends.client))
        && (acted.server.is_empty() || to_server_as_is(shared, conn, &acted.server, &ends.server))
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
    // Another connection's write is moving messages under All Mail: the
    // command reaches Dovecot once the move is whole (#189).
    while !state.stopping
        && state.conns.get(&conn).is_some_and(|c| !c.cut)
        && state.gmail.as_ref().is_some_and(|s| s.moving_for(conn))
    {
        state = shared
            .changed
            .wait(state)
            .unwrap_or_else(|e| e.into_inner());
    }
    let State { conns, gmail, .. } = &mut *state;
    match (gmail, conns.get_mut(&conn).and_then(|c| c.gmail.as_mut())) {
        (Some(settings), Some(session)) => gmail_layer::up(settings, session, piece),
        _ => vec![Out::Server(piece.bytes)],
    }
}

/// The whole answers the Gmail layer makes of a piece from the server; the
/// piece as it is without the layer. While a new message's thread is being
/// set by another connection's APPEND or by the bench, the piece waits: no
/// answer tells of the message before its thread is right.
fn layer_down(shared: &Shared, conn: u64, piece: Piece) -> gmail_layer::Down {
    let mut state = shared.lock();
    while !state.stopping
        && state.conns.get(&conn).is_some_and(|c| !c.cut)
        && state.gmail.as_ref().is_some_and(|s| s.waits(conn))
    {
        state = shared
            .changed
            .wait(state)
            .unwrap_or_else(|e| e.into_inner());
    }
    let State { conns, gmail, .. } = &mut *state;
    let down = match (gmail, conns.get_mut(&conn).and_then(|c| c.gmail.as_mut())) {
        (Some(settings), Some(session)) => gmail_layer::down(settings, session, piece),
        _ => gmail_layer::Down {
            pieces: vec![piece],
            act: None,
        },
    };
    // An APPEND refused releases its hold here.
    shared.changed.notify_all();
    down
}

fn cut(shared: &Shared, conn: u64) {
    if let Some(c) = shared.lock().conns.get_mut(&conn) {
        c.cut();
    }
    shared.changed.notify_all();
}

/// Decides on a piece, under the lock, after waiting out a freeze and a
/// cue; gives the delay to keep before acting on it.
fn judge(shared: &Shared, conn: u64, direction: Direction, piece: Piece) -> (Verdict, Duration) {
    let mut state = shared.lock();
    let mut recorded = false;
    loop {
        match state.conns.get(&conn) {
            None => return (Verdict::Stop, Duration::ZERO),
            Some(c) if c.cut => return (Verdict::Stop, Duration::ZERO),
            Some(c) if c.frozen || (direction == Direction::ToServer && c.held.is_some()) => {
                state = shared
                    .changed
                    .wait(state)
                    .unwrap_or_else(|e| e.into_inner());
            }
            Some(_) if recorded => break,
            Some(_) => {
                // A command is recorded once, then may wait on cue.
                recorded = true;
                if direction == Direction::ToServer
                    && piece.starts_line
                    && let Some((tag, command)) = command(&piece.bytes)
                    && record_command(&mut state, conn, &piece.bytes, tag, command)
                {
                    shared.changed.notify_all();
                }
            }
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
                let upper = String::from_utf8_lossy(&piece.bytes).to_ascii_uppercase();
                if let Some(i) = answer_no
                    .iter()
                    .position(|(d, holding, _)| *d == command && upper.contains(holding.as_str()))
                {
                    let (_, _, words) = answer_no.remove(i);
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

/// Records a client's command as the connection's current one; holds it
/// when a cue names it. Whether it is held.
fn record_command(
    state: &mut State,
    conn: u64,
    bytes: &[u8],
    tag: String,
    command: String,
) -> bool {
    let State {
        conns,
        record,
        commands,
        hold,
        ..
    } = state;
    let Some(c) = conns.get_mut(&conn) else {
        return false;
    };
    let text = String::from_utf8_lossy(bytes);
    let line = if matches!(command.as_str(), "LOGIN" | "AUTHENTICATE") {
        format!("{tag} {command}")
    } else {
        text.trim_end().to_owned()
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
    let upper = text.to_ascii_uppercase();
    let Some(i) = hold
        .iter()
        .position(|(verb, words)| *verb == command && upper.contains(words.as_str()))
    else {
        return false;
    };
    hold.remove(i);
    c.held = c.current;
    record.push(Event::Held { conn, tag, command });
    true
}
