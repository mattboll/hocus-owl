//! One connection to the responder: its exchange, step by step, as an
//! explicit state, each step answered as a server would unless the test
//! scripted it.

use std::io::{BufRead, BufReader, Read, Write};
use std::net::TcpStream;
use std::sync::Arc;
use std::time::Instant;

use rustls::pki_types::{CertificateDer, PrivateKeyDer, PrivatePkcs8KeyDer};
use rustls::{ServerConfig, ServerConnection, StreamOwned};

use super::{Act, Fate, Filing, Received, Shared, SmtpSetup, SmtpTls, Step, write_line};
use crate::dovecot::{PASSWORD, USER};
use crate::gmail_layer::{XOAUTH2_CHALLENGE, base64_decode, base64_encode, xoauth2_identity};

/// The responder's certificate, made at its start: no system trusts it.
pub(super) struct Certificate {
    der: Vec<u8>,
    config: Arc<ServerConfig>,
}

impl std::fmt::Debug for Certificate {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.write_str("Certificate { localhost, 127.0.0.1 }")
    }
}

impl Certificate {
    pub(super) fn new() -> Certificate {
        let made = rcgen::generate_simple_self_signed(vec![
            "localhost".to_owned(),
            "127.0.0.1".to_owned(),
        ])
        .expect("a certificate for the SMTP responder");
        let key = PrivateKeyDer::Pkcs8(PrivatePkcs8KeyDer::from(made.signing_key.serialize_der()));
        let provider = Arc::new(rustls::crypto::ring::default_provider());
        let config = ServerConfig::builder_with_provider(provider)
            .with_safe_default_protocol_versions()
            .expect("rustls's default versions")
            .with_no_client_auth()
            .with_single_cert(vec![CertificateDer::from(made.cert.der().to_vec())], key)
            .expect("the responder's certificate and key");
        Certificate {
            der: made.cert.der().to_vec(),
            config: Arc::new(config),
        }
    }

    pub(super) fn der(&self) -> Vec<u8> {
        self.der.clone()
    }

    pub(super) fn config(&self) -> Arc<ServerConfig> {
        Arc::clone(&self.config)
    }
}

/// What every connection shares: the test's setup, TLS, where kept
/// messages go.
#[derive(Clone)]
pub(super) struct Server {
    pub(super) setup: SmtpSetup,
    pub(super) tls: Arc<ServerConfig>,
    pub(super) filing: Option<Filing>,
}

/// The connection's bytes, in clear or in TLS.
enum Wire {
    Plain(TcpStream),
    Tls(Box<StreamOwned<ServerConnection, TcpStream>>),
}

impl Wire {
    fn tls(config: &Arc<ServerConfig>, stream: TcpStream) -> Option<Wire> {
        let connection = ServerConnection::new(Arc::clone(config)).ok()?;
        Some(Wire::Tls(Box::new(StreamOwned::new(connection, stream))))
    }
}

impl Read for Wire {
    fn read(&mut self, buf: &mut [u8]) -> std::io::Result<usize> {
        match self {
            Wire::Plain(s) => s.read(buf),
            Wire::Tls(s) => s.read(buf),
        }
    }
}

impl Write for Wire {
    fn write(&mut self, buf: &[u8]) -> std::io::Result<usize> {
        match self {
            Wire::Plain(s) => s.write(buf),
            Wire::Tls(s) => s.write(buf),
        }
    }

    fn flush(&mut self) -> std::io::Result<()> {
        match self {
            Wire::Plain(s) => s.flush(),
            Wire::Tls(s) => s.flush(),
        }
    }
}

/// Where the exchange is.
enum Phase {
    /// Before `EHLO`, and again after `STARTTLS`.
    Connected,
    /// `EHLO` answered; no message under way.
    Hello,
    /// `MAIL FROM` accepted, with the recipients accepted so far.
    Transaction { from: String, to: Vec<String> },
}

/// Whether the connection goes on.
enum Next {
    Go,
    Stop,
}

/// What a step's script makes of it.
enum Turn {
    /// The server's own answer.
    Normal,
    Answer(String),
    Cut {
        kept: bool,
    },
}

struct Session<'a> {
    shared: &'a Shared,
    server: &'a Server,
    conn: u64,
    reader: BufReader<Wire>,
    tls: bool,
    phase: Phase,
    /// Who signed in.
    signed_in: Option<String>,
    /// The lines so far, in capitals, that a script's `holding` is looked
    /// for in.
    transcript: String,
}

/// Serves one connection until it ends.
pub(super) fn serve(shared: &Shared, server: &Server, conn: u64, stream: TcpStream) {
    let (wire, tls) = match server.setup.tls {
        SmtpTls::Implicit => match Wire::tls(&server.tls, stream) {
            Some(wire) => (wire, true),
            None => return,
        },
        SmtpTls::StartTls => (Wire::Plain(stream), false),
    };
    let mut session = Session {
        shared,
        server,
        conn,
        reader: BufReader::new(wire),
        tls,
        phase: Phase::Connected,
        signed_in: None,
        transcript: String::new(),
    };
    session.run();
}

impl Session<'_> {
    fn run(&mut self) {
        let text = match self.turn(Step::Greeting) {
            Turn::Cut { .. } => return,
            Turn::Answer(text) => text,
            Turn::Normal => "220 owl-bench ESMTP ready".to_owned(),
        };
        if self.reply(None, &text) != Some(true) {
            return;
        }
        while let Some(line) = self.read_line() {
            let line = String::from_utf8_lossy(&line).trim_end().to_owned();
            let words: Vec<&str> = line.split_ascii_whitespace().collect();
            let verb = words
                .first()
                .map(|w| w.to_ascii_uppercase())
                .unwrap_or_default();
            let next = match verb.as_str() {
                "EHLO" | "HELO" => self.hello(&line, verb == "EHLO"),
                "STARTTLS" => self.start_tls(&line),
                "AUTH" => self.auth(&words),
                "MAIL" => self.mail(&line),
                "RCPT" => self.rcpt(&line),
                "DATA" => self.data(&line),
                "RSET" => {
                    if let Phase::Transaction { .. } = self.phase {
                        self.phase = Phase::Hello;
                    }
                    self.simple(&line, "250 2.1.5 Flushed")
                }
                "NOOP" => self.simple(&line, "250 2.0.0 OK"),
                "QUIT" => {
                    self.simple(&line, "221 2.0.0 closing connection");
                    Next::Stop
                }
                _ => self.simple(&line, "502 5.5.1 Unrecognized command."),
            };
            if let Next::Stop = next {
                return;
            }
        }
    }

    /// A line of the client's, `None` once the connection ended.
    fn read_line(&mut self) -> Option<Vec<u8>> {
        let mut line = Vec::new();
        match self.reader.read_until(b'\n', &mut line) {
            Ok(0) | Err(_) => None,
            Ok(_) => Some(line),
        }
    }

    /// Records `line` as the client's; its index in the record.
    fn record(&mut self, line: &str) -> usize {
        self.transcript.push_str(&line.to_ascii_uppercase());
        self.transcript.push('\n');
        self.shared.record_line(self.conn, line.to_owned())
    }

    /// The script armed for `step`, if any, taken; a delay waited out here.
    fn turn(&self, step: Step) -> Turn {
        match self.shared.take_script(step, &self.transcript) {
            None => Turn::Normal,
            Some(Act::Answer(text)) => Turn::Answer(text),
            Some(Act::Delay(delay)) => {
                if self.shared.pause(delay) {
                    Turn::Normal
                } else {
                    Turn::Cut { kept: false }
                }
            }
            Some(Act::Hold) => {
                if self.shared.hold() {
                    Turn::Normal
                } else {
                    Turn::Cut { kept: false }
                }
            }
            Some(Act::Cut) => Turn::Cut { kept: false },
            Some(Act::CutKept) => Turn::Cut { kept: true },
        }
    }

    /// Writes `text` as the answer to the line recorded at `index`:
    /// whether it accepted (2xx or 3xx); `None` once the connection ended.
    fn reply(&mut self, index: Option<usize>, text: &str) -> Option<bool> {
        if !write_line(self.reader.get_mut(), text) {
            return None;
        }
        if let Some(index) = index {
            self.shared.record_answer(index, text);
        }
        Some(text.starts_with(['2', '3']))
    }

    /// A step's answer: the script's, else `normal`; whether it accepted,
    /// `None` when the connection is over.
    fn answer(&mut self, step: Step, index: usize, normal: &str) -> Option<bool> {
        match self.turn(step) {
            Turn::Cut { .. } => None,
            Turn::Answer(text) => self.reply(Some(index), &text),
            Turn::Normal => self.reply(Some(index), normal),
        }
    }

    /// A line no script changes.
    fn simple(&mut self, line: &str, answer: &str) -> Next {
        let index = self.record(line);
        match self.reply(Some(index), answer) {
            Some(_) => Next::Go,
            None => Next::Stop,
        }
    }

    fn hello(&mut self, line: &str, extended: bool) -> Next {
        let index = self.record(line);
        let normal = if extended {
            let mut lines = vec![
                "owl-bench at your service".to_owned(),
                format!("SIZE {}", self.server.setup.size),
                "8BITMIME".to_owned(),
            ];
            if self.tls {
                lines.push("AUTH PLAIN XOAUTH2".to_owned());
            } else {
                lines.push("STARTTLS".to_owned());
            }
            lines.push("ENHANCEDSTATUSCODES".to_owned());
            lines.push("PIPELINING".to_owned());
            let last = lines.len() - 1;
            lines
                .iter()
                .enumerate()
                .map(|(i, l)| format!("250{}{l}", if i == last { ' ' } else { '-' }))
                .collect::<Vec<_>>()
                .join("\r\n")
        } else {
            "250 owl-bench at your service".to_owned()
        };
        match self.answer(Step::Ehlo, index, &normal) {
            None => Next::Stop,
            Some(accepted) => {
                if accepted {
                    self.phase = Phase::Hello;
                }
                Next::Go
            }
        }
    }

    fn start_tls(&mut self, line: &str) -> Next {
        if self.tls {
            return self.simple(line, "503 5.5.1 TLS already active.");
        }
        let index = self.record(line);
        match self.answer(Step::StartTls, index, "220 2.0.0 Ready to start TLS") {
            None => return Next::Stop,
            Some(false) => return Next::Go,
            Some(true) => {}
        }
        // Bytes sent before the handshake would be read as if in TLS.
        if !self.reader.buffer().is_empty() {
            return Next::Stop;
        }
        let Wire::Plain(stream) = self.reader.get_ref() else {
            return Next::Stop;
        };
        let Some(wire) = stream
            .try_clone()
            .ok()
            .and_then(|stream| Wire::tls(&self.server.tls, stream))
        else {
            return Next::Stop;
        };
        self.reader = BufReader::new(wire);
        self.tls = true;
        self.phase = Phase::Connected;
        self.signed_in = None;
        Next::Go
    }

    fn auth(&mut self, words: &[&str]) -> Next {
        // The secret, if any, never recorded.
        let shown: Vec<&str> = words.iter().take(2).copied().collect();
        let index = self.record(&shown.join(" "));
        let refusal = if matches!(self.phase, Phase::Connected) {
            Some("503 5.5.1 EHLO/HELO first.")
        } else if !self.tls {
            Some("530 5.7.0 Must issue a STARTTLS command first.")
        } else if self.signed_in.is_some() {
            Some("503 5.5.1 Already authenticated.")
        } else {
            None
        };
        let mechanism = words.get(1).map(|m| m.to_ascii_uppercase());
        match self.turn(Step::Auth) {
            Turn::Cut { .. } => return Next::Stop,
            Turn::Answer(text) => {
                let accepted = self.reply(Some(index), &text);
                if accepted == Some(true) {
                    self.signed_in = Some("(scripted)".to_owned());
                }
                return if accepted.is_some() {
                    Next::Go
                } else {
                    Next::Stop
                };
            }
            Turn::Normal => {}
        }
        if let Some(refusal) = refusal {
            return self.reply_go(index, refusal);
        }
        let Some(initial) = (match words.get(2) {
            Some(initial) => Some((*initial).to_owned()),
            None => self.sasl_response(),
        }) else {
            return Next::Stop;
        };
        let refused = "535 5.7.8 Username and Password not accepted.";
        match mechanism.as_deref() {
            Some("XOAUTH2") => {
                let identity = xoauth2_identity(&initial)
                    .filter(|(user, token)| self.server.setup.tokens.accepts(user, token));
                match identity {
                    Some((user, _)) => {
                        self.signed_in = Some(user);
                        self.reply_go(index, "235 2.7.0 Accepted")
                    }
                    None => {
                        // Gmail's challenge, which the client answers with
                        // an empty line, then the refusal.
                        let challenge = base64_encode(XOAUTH2_CHALLENGE.as_bytes());
                        if !write_line(self.reader.get_mut(), &format!("334 {challenge}"))
                            || self.read_line().is_none()
                        {
                            return Next::Stop;
                        }
                        self.reply_go(index, refused)
                    }
                }
            }
            Some("PLAIN") => {
                let plain = base64_decode(&initial).unwrap_or_default();
                let fields: Vec<&[u8]> = plain.split(|b| *b == 0).collect();
                if fields.len() == 3
                    && fields[1] == USER.as_bytes()
                    && fields[2] == PASSWORD.as_bytes()
                {
                    self.signed_in = Some(USER.to_owned());
                    self.reply_go(index, "235 2.7.0 Accepted")
                } else {
                    self.reply_go(index, refused)
                }
            }
            _ => self.reply_go(index, "504 5.7.4 Unrecognized authentication type."),
        }
    }

    /// `334 ` and the client's answer, an `AUTH` without its initial
    /// response; `None` once the connection ended.
    fn sasl_response(&mut self) -> Option<String> {
        if !write_line(self.reader.get_mut(), "334 ") {
            return None;
        }
        let line = self.read_line()?;
        Some(String::from_utf8_lossy(&line).trim().to_owned())
    }

    fn reply_go(&mut self, index: usize, text: &str) -> Next {
        match self.reply(Some(index), text) {
            Some(_) => Next::Go,
            None => Next::Stop,
        }
    }

    fn mail(&mut self, line: &str) -> Next {
        let index = self.record(line);
        let parsed = path(line, "FROM:");
        let size = parameter(line, "SIZE=").and_then(|s| s.parse::<u64>().ok());
        let normal = match (&self.phase, parsed.as_ref()) {
            (Phase::Connected, _) => "503 5.5.1 EHLO/HELO first.",
            _ if !self.tls => "530 5.7.0 Must issue a STARTTLS command first.",
            _ if self.signed_in.is_none() => "530 5.7.0 Authentication Required.",
            (Phase::Transaction { .. }, _) => "503 5.5.1 Nested MAIL command.",
            (_, None) => "555 5.5.2 Syntax error.",
            _ if size.is_some_and(|s| s > self.server.setup.size) => {
                "552 5.3.4 Message size exceeds fixed limit."
            }
            _ => "250 2.1.0 OK",
        };
        match self.answer(Step::Mail, index, normal) {
            None => Next::Stop,
            Some(accepted) => {
                if accepted {
                    self.phase = Phase::Transaction {
                        from: parsed.unwrap_or_default(),
                        to: Vec::new(),
                    };
                }
                Next::Go
            }
        }
    }

    fn rcpt(&mut self, line: &str) -> Next {
        let index = self.record(line);
        let parsed = path(line, "TO:");
        let normal = match (&self.phase, parsed.as_ref()) {
            (Phase::Transaction { .. }, Some(_)) => "250 2.1.5 OK",
            (Phase::Transaction { .. }, None) => "555 5.5.2 Syntax error.",
            _ => "503 5.5.1 MAIL first.",
        };
        match self.answer(Step::Rcpt, index, normal) {
            None => Next::Stop,
            Some(accepted) => {
                if accepted
                    && let (Phase::Transaction { to, .. }, Some(address)) =
                        (&mut self.phase, parsed)
                {
                    to.push(address);
                }
                Next::Go
            }
        }
    }

    fn data(&mut self, line: &str) -> Next {
        let index = self.record(line);
        let normal = match &self.phase {
            Phase::Transaction { to, .. } if !to.is_empty() => "354 Go ahead",
            _ => "503 5.5.1 RCPT first.",
        };
        match self.answer(Step::Data, index, normal) {
            None => Next::Stop,
            Some(false) => Next::Go,
            Some(true) => self.message(),
        }
    }

    /// The message, up to its final dot, then the dot's answer: the dot is
    /// a line of the record, `.`.
    fn message(&mut self) -> Next {
        let mut bytes = Vec::new();
        loop {
            let Some(line) = self.read_line() else {
                return Next::Stop;
            };
            if line == b".\r\n" || line == b".\n" {
                break;
            }
            let unstuffed = if line.starts_with(b"..") {
                &line[1..]
            } else {
                &line[..]
            };
            bytes.extend_from_slice(unstuffed);
        }
        let at = Instant::now();
        let (from, to) = match std::mem::replace(&mut self.phase, Phase::Hello) {
            Phase::Transaction { from, to } => (from, to),
            _ => (String::new(), Vec::new()),
        };
        self.transcript
            .push_str(&String::from_utf8_lossy(&bytes).to_ascii_uppercase());
        let index = self.record(".");
        let normal = if bytes.len() as u64 > self.server.setup.size {
            "552 5.3.4 Message size exceeds fixed limit."
        } else {
            "250 2.0.0 OK: queued"
        };
        let (mut text, cut) = match self.turn(Step::Dot) {
            Turn::Cut { kept } => (String::new(), Some(kept)),
            Turn::Answer(text) => (text, None),
            Turn::Normal => (normal.to_owned(), None),
        };
        let kept = cut.unwrap_or_else(|| text.starts_with('2'));
        let mut filed = None;
        let mut fate = match cut {
            Some(true) => Fate::CutKept,
            Some(false) => Fate::CutLost,
            None if kept => Fate::Accepted,
            None => Fate::Refused(text.clone()),
        };
        if kept && let Some(filing) = &self.server.filing {
            let filed_as = match filing {
                Filing::Gmail {
                    layer,
                    doveadm,
                    dovecot,
                } => {
                    let filed = self.shared.as_gmail_files(bytes.clone());
                    crate::gmail_layer::file(layer, doveadm, *dovecot, "Sent", &filed, "\\Seen")
                }
                Filing::Plain { doveadm } => doveadm
                    .save("Sent", &bytes)
                    .and_then(|uid| doveadm.flag("Sent", uid, "\\Seen").map(|()| uid)),
            };
            match filed_as {
                Ok(uid) => filed = Some(uid),
                Err(why) => {
                    eprintln!("the SMTP responder could not file a message into Sent: {why}");
                    if cut.is_none() {
                        text = format!("451 4.3.0 The bench could not file the message: {why}");
                        fate = Fate::Refused(text.clone());
                    }
                }
            }
        }
        // Recorded before it is answered: a client that heard it finds it.
        self.shared.record_message(Received {
            conn: self.conn,
            from,
            to,
            bytes,
            fate,
            at,
            filed,
        });
        if cut.is_some() {
            return Next::Stop;
        }
        self.reply_go(index, &text)
    }
}

/// The address in `<…>` after `MAIL FROM:` or `RCPT TO:` (`what`), in any
/// case.
fn path(line: &str, what: &str) -> Option<String> {
    let upper = line.to_ascii_uppercase();
    let at = upper.find(what)? + what.len();
    let rest = line[at..].trim_start();
    let inner = rest.strip_prefix('<')?;
    let end = inner.find('>')?;
    Some(inner[..end].to_owned())
}

/// The value of a `MAIL FROM` parameter (`SIZE=`), in any case.
fn parameter<'l>(line: &'l str, name: &str) -> Option<&'l str> {
    let upper = line.to_ascii_uppercase();
    let at = upper.find(&format!(" {name}"))? + 1 + name.len();
    line[at..].split_ascii_whitespace().next()
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn paths_and_parameters() {
        assert_eq!(
            path("MAIL FROM:<ada@example.com> SIZE=120", "FROM:").as_deref(),
            Some("ada@example.com")
        );
        assert_eq!(
            path("rcpt to: <bob@example.org>", "TO:").as_deref(),
            Some("bob@example.org")
        );
        assert_eq!(path("MAIL FROM:<>", "FROM:").as_deref(), Some(""));
        assert_eq!(path("MAIL FROM:ada@example.com", "FROM:"), None);
        assert_eq!(
            parameter("MAIL FROM:<a@example.com> BODY=8BITMIME size=42", "SIZE="),
            Some("42")
        );
        assert_eq!(parameter("MAIL FROM:<a@example.com>", "SIZE="), None);
    }
}
