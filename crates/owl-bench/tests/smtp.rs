//! The bench's SMTP responder (ticket 4 of Sprint 7), shown by raw SMTP
//! exchanges over TLS: its sign-ins, its scripted steps, its cuts after the
//! final dot, its record, and in Gmail mode the copy it files in Sent, read
//! back through Dovecot and the Gmail layer's `FETCH`.

use std::io::{BufRead, BufReader, ErrorKind, Read, Write};
use std::net::{SocketAddr, TcpStream};
use std::sync::Arc;
use std::time::{Duration, Instant};

use owl_bench::{
    Act, Event, Fate, Gmail, Locale, PASSWORD, Proxy, Sandbox, Smtp, SmtpSetup, SmtpTls, Step,
    Tokens, USER, XOAUTH2_CHALLENGE, base64_decode, base64_encode,
};
use rustls::pki_types::{CertificateDer, ServerName};
use rustls::{ClientConfig, ClientConnection, RootCertStore, StreamOwned};

use crate::gmail_layer::{by_uid, ok};
use crate::raw::Raw;

/// Long enough under load; a test that waits this long has failed.
const PATIENCE: Duration = Duration::from_secs(10);

const ADA: &str = "ada@example.com";

/// A raw SMTP client, line by line, in clear or in TLS trusting the
/// responder's certificate alone.
struct RawSmtp {
    reader: BufReader<Wire>,
}

enum Wire {
    Plain(TcpStream),
    Tls(Box<StreamOwned<ClientConnection, TcpStream>>),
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

fn tls(stream: TcpStream, smtp: &Smtp<'_>) -> Wire {
    let mut roots = RootCertStore::empty();
    roots
        .add(CertificateDer::from(smtp.certificate_der()))
        .unwrap();
    let provider = Arc::new(rustls::crypto::ring::default_provider());
    let config = ClientConfig::builder_with_provider(provider)
        .with_safe_default_protocol_versions()
        .unwrap()
        .with_root_certificates(roots)
        .with_no_client_auth();
    let name = ServerName::try_from("localhost").unwrap();
    let connection = ClientConnection::new(Arc::new(config), name).unwrap();
    Wire::Tls(Box::new(StreamOwned::new(connection, stream)))
}

fn connect(addr: SocketAddr) -> TcpStream {
    let stream = TcpStream::connect(addr).unwrap_or_else(|e| panic!("cannot reach {addr}: {e}"));
    stream.set_read_timeout(Some(PATIENCE)).unwrap();
    stream
}

impl RawSmtp {
    /// TLS from the first byte, to `addr` (the responder, or a proxy in
    /// front of it); greeted.
    fn tls(addr: SocketAddr, smtp: &Smtp<'_>) -> RawSmtp {
        let mut raw = RawSmtp::tls_ungreeted(addr, smtp);
        let greeting = raw.answer();
        assert!(greeting[0].starts_with("220 "), "{greeting:?}");
        raw
    }

    fn tls_ungreeted(addr: SocketAddr, smtp: &Smtp<'_>) -> RawSmtp {
        RawSmtp {
            reader: BufReader::new(tls(connect(addr), smtp)),
        }
    }

    /// In clear, greeted.
    fn plain(addr: SocketAddr) -> RawSmtp {
        let mut raw = RawSmtp {
            reader: BufReader::new(Wire::Plain(connect(addr))),
        };
        let greeting = raw.answer();
        assert!(greeting[0].starts_with("220 "), "{greeting:?}");
        raw
    }

    /// `STARTTLS`, then the handshake.
    fn start_tls(&mut self, smtp: &Smtp<'_>) {
        let ready = self.command("STARTTLS");
        assert!(ready[0].starts_with("220 "), "{ready:?}");
        let Wire::Plain(stream) = self.reader.get_ref() else {
            panic!("TLS already")
        };
        let stream = stream.try_clone().unwrap();
        self.reader = BufReader::new(tls(stream, smtp));
    }

    /// TLS, greeted, `EHLO`, signed in with `AUTH PLAIN`.
    fn signed_in(addr: SocketAddr, smtp: &Smtp<'_>) -> RawSmtp {
        let mut raw = RawSmtp::tls(addr, smtp);
        raw.command("EHLO client.example");
        let auth = raw.command(&format!("AUTH PLAIN {}", plain(USER, PASSWORD)));
        assert_eq!(auth, ["235 2.7.0 Accepted"]);
        raw
    }

    fn write(&mut self, bytes: &[u8]) {
        let wire = self.reader.get_mut();
        wire.write_all(bytes)
            .and_then(|()| wire.flush())
            .unwrap_or_else(|e| panic!("cannot send: {e}"));
    }

    fn send(&mut self, line: &str) {
        self.write(format!("{line}\r\n").as_bytes());
    }

    /// A whole reply: its lines up to the one whose code a space follows;
    /// empty when the connection ended first.
    fn answer(&mut self) -> Vec<String> {
        let mut lines = Vec::new();
        loop {
            let mut line = String::new();
            match self.reader.read_line(&mut line) {
                Ok(0) => return lines,
                Ok(_) => {}
                Err(e)
                    if matches!(
                        e.kind(),
                        ErrorKind::UnexpectedEof | ErrorKind::ConnectionReset
                    ) =>
                {
                    return lines;
                }
                Err(e) => panic!("nothing heard in {PATIENCE:?}: {e}"),
            }
            let line = line.trim_end().to_owned();
            let last = line.as_bytes().get(3) != Some(&b'-');
            lines.push(line);
            if last {
                return lines;
            }
        }
    }

    fn command(&mut self, line: &str) -> Vec<String> {
        self.send(line);
        self.answer()
    }

    /// `MAIL FROM`, each `RCPT TO`, `DATA`, the message dot-stuffed and its
    /// final dot: the final dot's answer, empty when the connection ended.
    fn send_mail(&mut self, from: &str, to: &[&str], message: &[u8]) -> Vec<String> {
        let mail = self.command(&format!("MAIL FROM:<{from}> SIZE={}", message.len()));
        assert_eq!(mail, ["250 2.1.0 OK"]);
        for rcpt in to {
            let answer = self.command(&format!("RCPT TO:<{rcpt}>"));
            assert_eq!(answer, ["250 2.1.5 OK"]);
        }
        let data = self.command("DATA");
        assert_eq!(data, ["354 Go ahead"]);
        self.write(&stuffed(message));
        self.command(".")
    }
}

/// `AUTH PLAIN`'s initial response.
fn plain(user: &str, password: &str) -> String {
    base64_encode(format!("\0{user}\0{password}").as_bytes())
}

fn xoauth2(user: &str, token: &str) -> String {
    base64_encode(format!("user={user}\x01auth=Bearer {token}\x01\x01").as_bytes())
}

/// A message's lines with a leading dot doubled, as SMTP sends them.
fn stuffed(message: &[u8]) -> Vec<u8> {
    let mut out = Vec::with_capacity(message.len() + 8);
    let mut at_line_start = true;
    for byte in message {
        if at_line_start && *byte == b'.' {
            out.push(b'.');
        }
        out.push(*byte);
        at_line_start = *byte == b'\n';
    }
    out
}

fn mail(subject: &str, message_id: &str, extra: &str, body: &str) -> Vec<u8> {
    format!(
        "From: Ada <{ADA}>\r\nTo: bob@example.org\r\nSubject: {subject}\r\n\
         Message-ID: {message_id}\r\n{extra}Date: Thu, 26 Nov 2026 08:31:00 +0100\r\n\
         MIME-Version: 1.0\r\nContent-Type: text/plain; charset=utf-8\r\n\r\n{body}\r\n"
    )
    .into_bytes()
}

/// TLS from the first byte: EHLO with SIZE and both mechanisms; XOAUTH2
/// refused as Gmail does, then taken; PLAIN; a message with a leading dot
/// received as written, Bcc in the envelope only; every line recorded, no
/// secret.
#[test]
fn a_message_is_received_whole_and_recorded() {
    let tokens = Tokens::default();
    let token = tokens.issue(ADA, Duration::from_secs(3600));
    let smtp = Smtp::start(SmtpSetup {
        tokens: tokens.clone(),
        ..SmtpSetup::default()
    });
    let mut raw = RawSmtp::tls(smtp.addr(), &smtp);
    let ehlo = raw.command("EHLO client.example");
    assert_eq!(ehlo[0], "250-owl-bench at your service");
    assert!(ehlo.contains(&"250-SIZE 35882577".to_owned()), "{ehlo:?}");
    assert!(
        ehlo.contains(&"250-AUTH PLAIN XOAUTH2".to_owned()),
        "{ehlo:?}"
    );
    assert!(!ehlo.iter().any(|l| l.contains("STARTTLS")), "{ehlo:?}");

    // A token not issued: Gmail's challenge, the client's empty line, 535.
    let challenge = raw.command(&format!("AUTH XOAUTH2 {}", xoauth2(ADA, "nope")));
    let json = base64_decode(challenge[0].strip_prefix("334 ").unwrap()).unwrap();
    assert_eq!(json, XOAUTH2_CHALLENGE.as_bytes());
    let refused = raw.command("");
    assert_eq!(refused, ["535 5.7.8 Username and Password not accepted."]);
    let refused = raw.command("MAIL FROM:<ada@example.com>");
    assert_eq!(refused, ["530 5.7.0 Authentication Required."]);
    let taken = raw.command(&format!("AUTH XOAUTH2 {}", xoauth2(ADA, &token)));
    assert_eq!(taken, ["235 2.7.0 Accepted"]);

    let message = mail(
        "Compte rendu",
        "<cr-1@example.com>",
        "",
        "Bonjour,\r\n.Une ligne qui commence par un point.\r\n..",
    );
    let done = raw.send_mail(ADA, &["bob@example.org", "carol@example.net"], &message);
    assert_eq!(done, ["250 2.0.0 OK: queued"]);
    assert_eq!(raw.command("QUIT"), ["221 2.0.0 closing connection"]);
    assert!(raw.answer().is_empty(), "the connection ends");

    let messages = smtp.messages();
    assert_eq!(messages.len(), 1, "{messages:#?}");
    let received = &messages[0];
    assert_eq!(received.from, ADA);
    assert_eq!(received.to, ["bob@example.org", "carol@example.net"]);
    assert_eq!(received.bytes, message, "the bytes as sent, unstuffed");
    assert_eq!(received.fate, Fate::Accepted);
    assert!(received.kept() && received.filed.is_none());

    let lines: Vec<(String, Option<String>)> = smtp
        .lines()
        .into_iter()
        .map(|l| (l.line, l.answer))
        .collect();
    let said = |a: &str| Some(a.to_owned());
    assert_eq!(lines[0].0, "EHLO client.example");
    assert_eq!(
        lines[0].1,
        Some(ehlo.join("\r\n")),
        "a reply's lines recorded whole"
    );
    assert_eq!(
        lines[1..],
        [
            (
                "AUTH XOAUTH2".to_owned(),
                said("535 5.7.8 Username and Password not accepted.")
            ),
            (
                "MAIL FROM:<ada@example.com>".to_owned(),
                said("530 5.7.0 Authentication Required.")
            ),
            ("AUTH XOAUTH2".to_owned(), said("235 2.7.0 Accepted")),
            (
                format!("MAIL FROM:<{ADA}> SIZE={}", message.len()),
                said("250 2.1.0 OK")
            ),
            ("RCPT TO:<bob@example.org>".to_owned(), said("250 2.1.5 OK")),
            (
                "RCPT TO:<carol@example.net>".to_owned(),
                said("250 2.1.5 OK")
            ),
            ("DATA".to_owned(), said("354 Go ahead")),
            (".".to_owned(), said("250 2.0.0 OK: queued")),
            ("QUIT".to_owned(), said("221 2.0.0 closing connection")),
        ]
    );
    assert!(
        lines.iter().all(|(l, _)| !l.contains(&token)),
        "no secret recorded"
    );

    // PLAIN against the bench's user; anyone else refused.
    let mut raw = RawSmtp::tls(smtp.addr(), &smtp);
    raw.command("EHLO client.example");
    let refused = raw.command(&format!("AUTH PLAIN {}", plain(USER, "wrong")));
    assert_eq!(refused, ["535 5.7.8 Username and Password not accepted."]);
    raw.send("AUTH PLAIN");
    assert_eq!(raw.answer(), ["334"]);
    assert_eq!(raw.command(&plain(USER, PASSWORD)), ["235 2.7.0 Accepted"]);
}

/// Port 587's way: nothing but STARTTLS before TLS, then the same
/// exchange; a SIZE over the limit refused at MAIL, a message over it at
/// its final dot.
#[test]
fn starttls_first_and_the_size_limit() {
    let smtp = Smtp::start(SmtpSetup {
        tls: SmtpTls::StartTls,
        size: 2_000,
        ..SmtpSetup::default()
    });
    let mut raw = RawSmtp::plain(smtp.addr());
    let ehlo = raw.command("EHLO client.example");
    assert!(ehlo.contains(&"250-STARTTLS".to_owned()), "{ehlo:?}");
    assert!(!ehlo.iter().any(|l| l.contains("AUTH")), "{ehlo:?}");
    let refused = raw.command(&format!("AUTH PLAIN {}", plain(USER, PASSWORD)));
    assert_eq!(refused, ["530 5.7.0 Must issue a STARTTLS command first."]);
    raw.start_tls(&smtp);
    let refused = raw.command("MAIL FROM:<ada@example.com>");
    assert_eq!(
        refused,
        ["503 5.5.1 EHLO/HELO first."],
        "EHLO again after TLS"
    );
    let ehlo = raw.command("EHLO client.example");
    assert!(
        ehlo.contains(&"250-AUTH PLAIN XOAUTH2".to_owned()),
        "{ehlo:?}"
    );
    assert!(ehlo.contains(&"250-SIZE 2000".to_owned()), "{ehlo:?}");
    let auth = raw.command(&format!("AUTH PLAIN {}", plain(USER, PASSWORD)));
    assert_eq!(auth, ["235 2.7.0 Accepted"]);

    let refused = raw.command("MAIL FROM:<ada@example.com> SIZE=2001");
    assert_eq!(refused, ["552 5.3.4 Message size exceeds fixed limit."]);
    let big = mail("Gros", "<big@example.com>", "", &"x".repeat(2_500));
    assert_eq!(raw.command(&format!("MAIL FROM:<{ADA}>")), ["250 2.1.0 OK"]);
    assert_eq!(raw.command("RCPT TO:<bob@example.org>"), ["250 2.1.5 OK"]);
    assert_eq!(raw.command("DATA"), ["354 Go ahead"]);
    raw.write(&stuffed(&big));
    let refused = raw.command(".");
    assert_eq!(refused, ["552 5.3.4 Message size exceeds fixed limit."]);
    let small = mail("Petit", "<small@example.com>", "", "Court.");
    assert_eq!(
        raw.send_mail(ADA, &["bob@example.org"], &small),
        ["250 2.0.0 OK: queued"]
    );

    let fates: Vec<Fate> = smtp.messages().into_iter().map(|m| m.fate).collect();
    assert_eq!(
        fates,
        [
            Fate::Refused("552 5.3.4 Message size exceeds fixed limit.".to_owned()),
            Fate::Accepted
        ]
    );
}

/// Each step scripted: a greeting refused, a delay, one recipient of two
/// refused (by its address), a temporary refusal at the final dot and the
/// same message taken the next time, a cut at DATA.
#[test]
fn each_step_answers_as_scripted() {
    let smtp = Smtp::start(SmtpSetup::default());

    smtp.script(
        Step::Greeting,
        Act::Answer("421 4.7.0 Try again later, closing connection.".into()),
    );
    let mut raw = RawSmtp::tls_ungreeted(smtp.addr(), &smtp);
    assert_eq!(
        raw.answer(),
        ["421 4.7.0 Try again later, closing connection."]
    );
    assert!(raw.answer().is_empty(), "a greeting refused closes");

    let delay = Duration::from_millis(300);
    smtp.script(Step::Mail, Act::Delay(delay));
    smtp.script_where(
        Step::Rcpt,
        "carol@",
        Act::Answer("550 5.1.1 No such user".into()),
    );
    smtp.script(
        Step::Dot,
        Act::Answer("451 4.3.0 Mail server temporarily rejected message.".into()),
    );
    let mut raw = RawSmtp::signed_in(smtp.addr(), &smtp);
    let start = Instant::now();
    assert_eq!(raw.command(&format!("MAIL FROM:<{ADA}>")), ["250 2.1.0 OK"]);
    assert!(start.elapsed() >= delay, "the answer waited");
    assert_eq!(
        raw.command("RCPT TO:<carol@example.net>"),
        ["550 5.1.1 No such user"]
    );
    assert_eq!(raw.command("RCPT TO:<bob@example.org>"), ["250 2.1.5 OK"]);
    assert_eq!(raw.command("DATA"), ["354 Go ahead"]);
    let message = mail("Encore", "<again@example.com>", "", "Une fois.");
    raw.write(&message);
    assert_eq!(
        raw.command("."),
        ["451 4.3.0 Mail server temporarily rejected message."]
    );
    // The same bytes again, on the same connection: taken.
    assert_eq!(
        raw.send_mail(ADA, &["bob@example.org"], &message),
        ["250 2.0.0 OK: queued"]
    );

    smtp.script(Step::Data, Act::Cut);
    assert_eq!(raw.command(&format!("MAIL FROM:<{ADA}>")), ["250 2.1.0 OK"]);
    assert_eq!(raw.command("RCPT TO:<bob@example.org>"), ["250 2.1.5 OK"]);
    assert!(raw.command("DATA").is_empty(), "cut, unanswered");

    let messages = smtp.messages();
    assert_eq!(messages.len(), 2, "{messages:#?}");
    assert_eq!(messages[0].to, ["bob@example.org"], "carol refused");
    assert!(!messages[0].kept() && messages[1].kept());
    assert_eq!(messages[0].bytes, messages[1].bytes);
    let data = smtp
        .lines()
        .into_iter()
        .rfind(|l| l.line == "DATA")
        .unwrap();
    assert_eq!(data.answer, None, "the cut DATA has no answer");
    // A command the guard must never write is answered, and recorded.
    let mut raw = RawSmtp::signed_in(smtp.addr(), &smtp);
    assert_eq!(
        raw.command("VRFY bob@example.org"),
        ["502 5.5.1 Unrecognized command."]
    );
    smtp.wait_for(|lines, _| lines.iter().any(|l| l.line == "VRFY bob@example.org"));
}

/// SYNC-20's two cuts after the final dot, in Gmail mode: kept, the copy
/// is in Sent (Gmail's `\Sent`, read back through the layer) and threaded
/// with the mail it answers; not kept, Sent has nothing. The client hears
/// no answer either way.
#[test]
fn a_cut_after_the_final_dot_keeps_the_message_or_not() {
    let sandbox = Sandbox::new();
    let dovecot = sandbox.gmail_dovecot();
    let original = dovecot.seed(
        "INBOX",
        &mail("Réunion", "<reunion@example.org>", "", "Jeudi ?"),
    );
    let proxy = Proxy::gmail(dovecot.addr(), Gmail::new(Locale::French));
    let smtp = Smtp::gmail(SmtpSetup::default(), &proxy, &dovecot);

    let reply = mail(
        "Re: Réunion",
        "<reply-1@example.com>",
        "In-Reply-To: <reunion@example.org>\r\nReferences: <reunion@example.org>\r\n",
        "Oui.",
    );
    smtp.script(Step::Dot, Act::CutKept);
    let mut raw = RawSmtp::signed_in(smtp.addr(), &smtp);
    assert!(raw.send_mail(ADA, &["bob@example.org"], &reply).is_empty());
    let lost = mail("Perdu", "<lost-1@example.com>", "", "Jamais reçu.");
    smtp.script(Step::Dot, Act::Cut);
    let mut raw = RawSmtp::signed_in(smtp.addr(), &smtp);
    assert!(raw.send_mail(ADA, &["bob@example.org"], &lost).is_empty());

    let messages = smtp.messages();
    assert_eq!(messages[0].fate, Fate::CutKept);
    assert_eq!(messages[1].fate, Fate::CutLost);
    let filed = messages[0].filed.expect("the kept one filed");
    assert_eq!(messages[1].filed, None);
    assert_eq!(dovecot.uids("Sent"), [filed], "the lost one is nowhere");
    assert_eq!(dovecot.message_id("Sent", filed), "<reply-1@example.com>");
    assert!(
        dovecot
            .flags("Sent", filed)
            .unwrap()
            .contains(&"\\Seen".to_owned())
    );

    let mut imap = Raw::login(proxy.addr());
    let all_mail = Locale::French.all_mail();
    ok(
        &imap.command("e1", &format!("EXAMINE \"{all_mail}\"")),
        "e1",
    );
    let found = imap.command(
        "s1",
        "UID SEARCH X-GM-RAW \"rfc822msgid:<reply-1@example.com>\"",
    );
    ok(&found, "s1");
    let uid: u32 = found[0]
        .strip_prefix("* SEARCH ")
        .unwrap_or_else(|| panic!("{found:?}"))
        .parse()
        .unwrap();
    let fetched = imap.command("f1", "UID FETCH 1:* (UID X-GM-LABELS X-GM-THRID)");
    ok(&fetched, "f1");
    assert_eq!(by_uid(&fetched, "X-GM-LABELS")[&uid], "(\"\\\\Sent\")");
    let thread = by_uid(&fetched, "X-GM-THRID");
    assert_eq!(
        thread[&uid],
        dovecot.msgid("INBOX", original).to_string(),
        "the reply sent joins the conversation it answers"
    );
}

/// The fault proxy in front: TLS passes through it untouched, and its cut
/// ends a session before the message's end (nothing received).
#[test]
fn the_fault_proxy_sits_in_front() {
    let smtp = Smtp::start(SmtpSetup::default());
    let proxy = Proxy::smtp(smtp.addr());
    let message = mail("Par le proxy", "<proxied@example.com>", "", "Bonjour.");
    let mut raw = RawSmtp::signed_in(proxy.addr(), &smtp);
    assert_eq!(
        raw.send_mail(ADA, &["bob@example.org"], &message),
        ["250 2.0.0 OK: queued"]
    );
    assert!(
        proxy.commands().is_empty(),
        "the proxy reads nothing of SMTP"
    );

    let mut raw = RawSmtp::signed_in(proxy.addr(), &smtp);
    assert_eq!(raw.command(&format!("MAIL FROM:<{ADA}>")), ["250 2.1.0 OK"]);
    assert_eq!(raw.command("RCPT TO:<bob@example.org>"), ["250 2.1.5 OK"]);
    assert_eq!(raw.command("DATA"), ["354 Go ahead"]);
    raw.write(b"Subject: half\r\n");
    proxy.cut();
    proxy.wait_for(|r| r.iter().any(|e| matches!(e, Event::Cut { conn: 2 })));
    assert!(
        raw.answer().is_empty(),
        "the client sees its connection end"
    );
    smtp.wait_for(|lines, _| lines.iter().filter(|l| l.line == "DATA").count() == 2);
    // Its end reached the responder: nothing more came of that session.
    let messages = smtp.messages();
    assert_eq!(messages.len(), 1, "{messages:#?}");
    assert_eq!(messages[0].bytes, message);
}
