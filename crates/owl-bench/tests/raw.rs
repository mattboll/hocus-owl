//! A raw IMAP exchange, line by line, for the bench's own tests: the bench
//! needs no IMAP client, and its tests show what goes over the wire.

use std::io::{BufRead, BufReader, ErrorKind, Read, Write};
use std::net::{SocketAddr, TcpStream};
use std::time::{Duration, Instant};

use owl_bench::{PASSWORD, USER};

/// Long enough under load; a test that waits this long has failed.
const PATIENCE: Duration = Duration::from_secs(10);

pub struct Raw {
    writer: TcpStream,
    reader: BufReader<TcpStream>,
}

/// What a read found.
#[derive(Debug, PartialEq, Eq)]
pub enum Heard {
    Line(String),
    /// The connection ended.
    End,
}

impl Raw {
    pub fn connect(addr: SocketAddr) -> Raw {
        let writer =
            TcpStream::connect(addr).unwrap_or_else(|e| panic!("cannot reach {addr}: {e}"));
        writer.set_read_timeout(Some(PATIENCE)).unwrap();
        let reader = BufReader::new(writer.try_clone().unwrap());
        Raw { writer, reader }
    }

    /// Connected, greeted and logged in.
    pub fn login(addr: SocketAddr) -> Raw {
        let mut raw = Raw::connect(addr);
        let greeting = raw.line();
        assert!(greeting.starts_with("* OK"), "{greeting}");
        let answer = raw.command("l1", &format!("LOGIN {USER} {PASSWORD}"));
        assert!(answer.last().unwrap().starts_with("l1 OK"), "{answer:?}");
        raw
    }

    pub fn send(&mut self, line: &str) {
        self.writer
            .write_all(format!("{line}\r\n").as_bytes())
            .unwrap_or_else(|e| panic!("cannot send `{line}`: {e}"));
    }

    pub fn send_bytes(&mut self, bytes: &[u8]) {
        self.writer
            .write_all(bytes)
            .unwrap_or_else(|e| panic!("cannot send {} bytes: {e}", bytes.len()));
    }

    /// The next line, or the connection's end.
    pub fn hear(&mut self) -> Heard {
        let mut line = String::new();
        match self.reader.read_line(&mut line) {
            Ok(0) => Heard::End,
            Ok(_) => Heard::Line(line.trim_end().to_owned()),
            Err(e) if e.kind() == ErrorKind::ConnectionReset => Heard::End,
            Err(e) => panic!("nothing heard in {PATIENCE:?}: {e}"),
        }
    }

    /// The next line; the connection must not have ended.
    pub fn line(&mut self) -> String {
        match self.hear() {
            Heard::Line(line) => line,
            Heard::End => panic!("the connection ended"),
        }
    }

    /// Sends `tag text`, and gives every line up to its tagged answer, that
    /// one included.
    pub fn command(&mut self, tag: &str, text: &str) -> Vec<String> {
        self.send(&format!("{tag} {text}"));
        let mut lines = Vec::new();
        loop {
            let line = self.line();
            let done = line.starts_with(&format!("{tag} "));
            lines.push(line);
            if done {
                return lines;
            }
        }
    }

    /// `tag APPEND mailbox (flags) {N}` with `message` as its synchronizing
    /// literal, sent once the server asked for it: every line up to its
    /// tagged answer, the continuation left out.
    pub fn append(&mut self, tag: &str, mailbox: &str, flags: &str, message: &[u8]) -> Vec<String> {
        self.send(&format!(
            "{tag} APPEND \"{mailbox}\" ({flags}) {{{}}}",
            message.len()
        ));
        let go = self.line();
        assert!(go.starts_with('+'), "no continuation for the APPEND: {go}");
        self.send_bytes(message);
        self.send_bytes(b"\r\n");
        let mut lines = Vec::new();
        loop {
            let line = self.line();
            let done = line.starts_with(&format!("{tag} "));
            lines.push(line);
            if done {
                return lines;
            }
        }
    }

    /// Every line until the connection ends.
    pub fn until_end(&mut self) -> Vec<String> {
        let mut lines = Vec::new();
        while let Heard::Line(line) = self.hear() {
            lines.push(line);
        }
        lines
    }

    /// Every byte until the connection ends.
    pub fn bytes_until_end(&mut self) -> Vec<u8> {
        let mut bytes = Vec::new();
        match self.reader.read_to_end(&mut bytes) {
            Ok(_) => bytes,
            Err(e) if e.kind() == ErrorKind::ConnectionReset => bytes,
            Err(e) => panic!("the connection did not end in {PATIENCE:?}: {e}"),
        }
    }

    /// Whether nothing at all came for `quiet`, the connection still open.
    pub fn silent_for(&mut self, quiet: Duration) -> bool {
        self.writer.set_read_timeout(Some(quiet)).unwrap();
        let start = Instant::now();
        let heard = self.reader.fill_buf().map(|b| b.len());
        self.writer.set_read_timeout(Some(PATIENCE)).unwrap();
        match heard {
            Err(e) if matches!(e.kind(), ErrorKind::WouldBlock | ErrorKind::TimedOut) => {
                start.elapsed() >= quiet
            }
            _ => false,
        }
    }
}
