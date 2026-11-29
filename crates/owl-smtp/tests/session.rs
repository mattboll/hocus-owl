//! The SMTP session on the bench's responder (writing.md sections 6, 12
//! and 14; opening.md section 3.5), over TLS trusting its certificate
//! alone: a whole submission with `AUTH XOAUTH2` and with `AUTH PLAIN`, its
//! verbs counted, and on 587 after `STARTTLS`; a 587 without `STARTTLS`,
//! refusing it, cut there or slipping an answer in clear: nothing after
//! `EHLO`; a server without `PLAIN` never asked; each form the guard
//! refuses never reaching the server, the session then done and its error
//! a bug (the account in `error`); the server's refusals with their words;
//! a cut or silence after the final dot told apart from one before it
//! (SYNC-20); another certificate refused.

use std::time::Duration;

use owl_bench::{Act, Fate, GMAIL_SIZE, PASSWORD, Smtp, SmtpSetup, SmtpTls, Step, Tokens, USER};
use owl_smtp::{
    Credentials, Kind, Security, Server, SmtpSession, Submission, Timeouts, connect, probe,
};
use owl_types::{BlobHash, Wire};
use sha2::{Digest, Sha256};

/// Long enough under load; a test that waits this long has failed.
const PATIENCE: Duration = Duration::from_secs(10);

const ADA: &str = "ada@example.com";
const BOB: &str = "bob@example.org";
const CAROL: &str = "carol@example.net";
const MESSAGE: &[u8] = b"From: Ada <ada@example.com>\r\nTo: bob@example.org\r\nSubject: Compte rendu\r\nMessage-ID: <2b8f@example.com>\r\n\r\n.Le point d'abord.\r\nFin.\r\n";

fn record(from: &str) -> Submission {
    Submission {
        from: from.to_owned(),
        recipients: vec![BOB.to_owned(), CAROL.to_owned()],
        size: MESSAGE.len() as u64,
        blob: BlobHash(Sha256::digest(MESSAGE).into()),
    }
}

fn server(smtp: &Smtp<'_>) -> Server {
    let mut server = Server::tls("localhost", smtp.port()).trusting(smtp.certificate_der());
    server.timeouts = Timeouts {
        connect: PATIENCE,
        answer: PATIENCE,
        dot: PATIENCE,
    };
    server
}

/// The responder, and a token it takes for Ada.
fn responder() -> (Smtp<'static>, String) {
    let tokens = Tokens::default();
    let token = tokens.issue(ADA, Duration::from_secs(3600));
    let smtp = Smtp::start(SmtpSetup {
        tokens,
        ..SmtpSetup::default()
    });
    (smtp, token)
}

async fn signed_in(smtp: &Smtp<'_>, token: &str, wire: &Wire) -> SmtpSession {
    connect(
        &server(smtp),
        &Credentials::XOAuth2 { user: ADA, token },
        record(ADA),
        wire,
    )
    .await
    .expect("signed in")
}

/// MAIL, both RCPT, DATA, the message, QUIT.
async fn submit(mut session: SmtpSession) {
    assert_eq!(session.size_limit(), Some(GMAIL_SIZE));
    let size = Some(MESSAGE.len() as u64);
    assert_eq!(session.mail(ADA, size).await.unwrap().code, 250);
    assert_eq!(session.rcpt(BOB).await.unwrap().code, 250);
    assert_eq!(session.rcpt(CAROL).await.unwrap().code, 250);
    assert_eq!(session.data().await.unwrap().code, 354);
    let sent = session.message(MESSAGE).await.unwrap();
    assert_eq!(sent.code, 250);
    assert!(sent.words.contains("queued"), "{sent:?}");
    session.quit().await.unwrap();
}

#[tokio::test]
async fn a_whole_submission_goes_with_xoauth2_and_with_plain() {
    let (smtp, token) = responder();
    let wire = Wire::default();
    submit(signed_in(&smtp, &token, &wire).await).await;
    let plain = connect(
        &server(&smtp),
        &Credentials::Plain {
            user: USER,
            password: PASSWORD,
        },
        record(ADA),
        &wire,
    )
    .await
    .expect("signed in with PLAIN");
    submit(plain).await;

    let messages = smtp.messages();
    assert_eq!(messages.len(), 2);
    for message in &messages {
        assert_eq!(message.fate, Fate::Accepted);
        assert_eq!(message.from, ADA);
        assert_eq!(message.to, [BOB, CAROL]);
        assert_eq!(message.bytes, MESSAGE, "the exact bytes");
    }
    let counts = wire.counts();
    let sent: Vec<(&str, u64)> = counts.sent.iter().map(|(v, n)| (v.as_str(), *n)).collect();
    assert_eq!(
        sent,
        [
            ("SMTP AUTH", 2),
            ("SMTP DATA", 2),
            ("SMTP EHLO", 2),
            ("SMTP MAIL", 2),
            ("SMTP MESSAGE", 2),
            ("SMTP QUIT", 2),
            ("SMTP RCPT", 4),
        ]
    );
    assert!(counts.refused.is_empty());
    // Never the machine's name.
    assert!(smtp.lines().iter().any(|l| l.line == "EHLO [127.0.0.1]"));
    // SMTP is no IMAP connection (SYNC-51 counts those).
    assert_eq!(counts.most_open, 0);
}

/// What a form refused leaves: the error a bug, nothing more sent.
async fn refused(
    session: SmtpSession,
    error: owl_smtp::Error,
    verb: &str,
    during: &str,
    wire: &Wire,
) {
    assert_eq!(
        error.kind(),
        &Kind::Refused {
            verb: verb.to_owned()
        },
        "{error}"
    );
    assert!(error.is_bug());
    assert!(!error.after_dot());
    assert_eq!(error.during(), during);
    assert_eq!(wire.counts().refused.get(verb), Some(&1));
    assert!(session.quit().await.is_err(), "still sending after {verb}");
}

#[tokio::test]
async fn each_form_the_guard_refuses_never_reaches_the_server() {
    let (smtp, token) = responder();
    // Another sender.
    let wire = Wire::default();
    let mut session = signed_in(&smtp, &token, &wire).await;
    let error = session.mail("eve@example.com", None).await.unwrap_err();
    refused(session, error, "SMTP MAIL", "MAIL", &wire).await;
    // A recipient not in the record.
    let wire = Wire::default();
    let mut session = signed_in(&smtp, &token, &wire).await;
    session.mail(ADA, None).await.unwrap();
    let error = session.rcpt("eve@example.com").await.unwrap_err();
    refused(session, error, "SMTP RCPT", "RCPT", &wire).await;
    // Other bytes than the record's.
    let wire = Wire::default();
    let mut session = signed_in(&smtp, &token, &wire).await;
    session.mail(ADA, None).await.unwrap();
    session.rcpt(BOB).await.unwrap();
    session.data().await.unwrap();
    let error = session
        .message(b"Subject: autre\r\n\r\nBcc: eve@example.com\r\n")
        .await
        .unwrap_err();
    refused(session, error, "SMTP MESSAGE", "message", &wire).await;
    // Verbs a submission never sends.
    for (line, verb) in [
        ("VRFY bob@example.org", "SMTP VRFY"),
        ("EXPN staff", "SMTP EXPN"),
        ("BDAT 3 LAST", "SMTP BDAT"),
    ] {
        let wire = Wire::default();
        let mut session = signed_in(&smtp, &token, &wire).await;
        let error = session.raw(line).await.unwrap_err();
        refused(session, error, verb, "raw", &wire).await;
    }

    // What the server read: none of it, and no message.
    let lines = smtp.lines();
    for line in &lines {
        let upper = line.line.to_ascii_uppercase();
        assert!(
            !upper.contains("EVE@")
                && !["VRFY", "EXPN", "BDAT", "."].contains(&upper.split(' ').next().unwrap_or("")),
            "{:?} reached the server",
            line.line
        );
    }
    assert!(smtp.messages().is_empty(), "{:?}", smtp.messages());
}

#[tokio::test]
async fn the_server_s_refusals_keep_its_words() {
    let (smtp, token) = responder();
    let wire = Wire::default();
    let error = connect(
        &server(&smtp),
        &Credentials::XOAuth2 {
            user: ADA,
            token: "ya29.not-one-of-the-bench",
        },
        record(ADA),
        &wire,
    )
    .await
    .unwrap_err();
    assert_eq!(error.kind(), &Kind::SignIn { code: 535 }, "{error}");
    assert!(error.words().is_some_and(|w| w.contains("not accepted")));
    assert!(!error.is_bug());

    smtp.script(
        Step::Rcpt,
        Act::Answer("550 5.1.1 Adresse inconnue".to_owned()),
    );
    let mut session = signed_in(&smtp, &token, &wire).await;
    session.mail(ADA, None).await.unwrap();
    let error = session.rcpt(BOB).await.unwrap_err();
    assert_eq!(error.kind(), &Kind::Permanent { code: 550 });
    assert!(
        error
            .words()
            .is_some_and(|w| w.contains("Adresse inconnue"))
    );
    // Its words never in what logs print.
    assert!(!error.to_string().contains("inconnue"), "{error}");
    smtp.script(Step::Data, Act::Answer("451 4.3.0 Plus tard".to_owned()));
    session.rcpt(CAROL).await.unwrap();
    let error = session.data().await.unwrap_err();
    assert_eq!(error.kind(), &Kind::Transient { code: 451 });
    assert!(!error.after_dot());
    session.quit().await.unwrap();
    assert!(wire.counts().refused.is_empty());
}

async fn to_the_dot(smtp: &Smtp<'_>, token: &str, timeouts: Option<Timeouts>) -> owl_smtp::Error {
    let wire = Wire::default();
    let mut server = server(smtp);
    if let Some(timeouts) = timeouts {
        server.timeouts = timeouts;
    }
    let mut session = connect(
        &server,
        &Credentials::XOAuth2 { user: ADA, token },
        record(ADA),
        &wire,
    )
    .await
    .unwrap();
    session.mail(ADA, None).await.unwrap();
    session.rcpt(BOB).await.unwrap();
    session.data().await.unwrap();
    session.message(MESSAGE).await.unwrap_err()
}

#[tokio::test]
async fn a_cut_or_silence_after_the_final_dot_is_said_so() {
    let (smtp, token) = responder();
    // Cut once the message is kept: the server has it (SYNC-20).
    smtp.script(Step::Dot, Act::CutKept);
    let error = to_the_dot(&smtp, &token, None).await;
    assert_eq!(error.kind(), &Kind::Closed, "{error}");
    assert!(error.after_dot());
    assert_eq!(smtp.messages()[0].fate, Fate::CutKept);
    // No answer to the dot within its time.
    smtp.script(Step::Dot, Act::Delay(Duration::from_secs(5)));
    let short = Timeouts {
        connect: PATIENCE,
        answer: PATIENCE,
        dot: Duration::from_millis(500),
    };
    let error = to_the_dot(&smtp, &token, Some(short)).await;
    assert_eq!(error.kind(), &Kind::DeadLink, "{error}");
    assert!(error.after_dot());
    // Cut before the message: certainly not sent.
    smtp.script(Step::Data, Act::Cut);
    let wire = Wire::default();
    let mut session = signed_in(&smtp, &token, &wire).await;
    session.mail(ADA, None).await.unwrap();
    session.rcpt(BOB).await.unwrap();
    let error = session.data().await.unwrap_err();
    assert_eq!(error.kind(), &Kind::Closed, "{error}");
    assert!(!error.after_dot());
}

/// Port 587's responder, and the server that reaches it by `STARTTLS`.
fn on_587() -> (Smtp<'static>, Server) {
    let smtp = Smtp::start(SmtpSetup {
        tls: SmtpTls::StartTls,
        ..SmtpSetup::default()
    });
    let mut server = Server::starttls("localhost", smtp.port()).trusting(smtp.certificate_der());
    server.timeouts = Timeouts {
        connect: PATIENCE,
        answer: PATIENCE,
        dot: PATIENCE,
    };
    (smtp, server)
}

const PLAIN: Credentials<'static> = Credentials::Plain {
    user: USER,
    password: PASSWORD,
};

/// The lines a server read, without their answers.
fn lines(smtp: &Smtp<'_>) -> Vec<String> {
    smtp.lines().into_iter().map(|l| l.line).collect()
}

#[tokio::test]
async fn on_587_starttls_then_auth_plain_then_the_whole_submission() {
    let (smtp, server) = on_587();
    assert_eq!(server.security(), Security::StartTls);
    assert_eq!(
        Server::at("smtp.example.com", 587).security(),
        Security::StartTls
    );
    assert_eq!(
        Server::at("smtp.example.com", 465).security(),
        Security::Implicit
    );
    let wire = Wire::default();
    let session = connect(&server, &PLAIN, record(ADA), &wire)
        .await
        .expect("signed in after STARTTLS");
    submit(session).await;
    assert_eq!(
        lines(&smtp)[..4],
        [
            "EHLO [127.0.0.1]",
            "STARTTLS",
            "EHLO [127.0.0.1]",
            "AUTH PLAIN"
        ]
    );
    let messages = smtp.messages();
    assert_eq!(messages.len(), 1);
    assert_eq!(messages[0].bytes, MESSAGE);
    let counts = wire.counts();
    assert_eq!(counts.sent.get("SMTP STARTTLS"), Some(&1));
    assert_eq!(counts.sent.get("SMTP EHLO"), Some(&2));
    assert!(counts.refused.is_empty(), "{counts:?}");
}

/// What a session that ended before signing in left the server: its
/// lines, none of them an `AUTH` or a transaction.
fn nothing_signed(smtp: &Smtp<'_>, read: &[&str]) {
    assert_eq!(lines(smtp), read);
    assert!(smtp.messages().is_empty());
}

#[tokio::test]
async fn on_587_without_starttls_or_with_its_upgrade_cut_nothing_goes_after_ehlo() {
    // No STARTTLS offered: nothing after EHLO, not even QUIT.
    let (smtp, server) = on_587();
    smtp.script(
        Step::Ehlo,
        Act::Answer("250-owl-bench at your service\r\n250 AUTH PLAIN".to_owned()),
    );
    let wire = Wire::default();
    let error = connect(&server, &PLAIN, record(ADA), &wire)
        .await
        .unwrap_err();
    assert_eq!(error.kind(), &Kind::NoStartTls, "{error}");
    assert!(!error.is_bug());
    nothing_signed(&smtp, &["EHLO [127.0.0.1]"]);

    // STARTTLS refused: in the server's words, nothing after it.
    let (smtp, server) = on_587();
    smtp.script(
        Step::StartTls,
        Act::Answer("454 4.7.0 TLS not available".to_owned()),
    );
    let error = connect(&server, &PLAIN, record(ADA), &wire)
        .await
        .unwrap_err();
    assert_eq!(error.kind(), &Kind::NoStartTls, "{error}");
    assert!(
        error
            .words()
            .is_some_and(|w| w.contains("TLS not available"))
    );
    nothing_signed(&smtp, &["EHLO [127.0.0.1]", "STARTTLS"]);

    // The upgrade cut.
    let (smtp, server) = on_587();
    smtp.script(Step::StartTls, Act::Cut);
    let error = connect(&server, &PLAIN, record(ADA), &wire)
        .await
        .unwrap_err();
    assert_eq!(error.kind(), &Kind::Closed, "{error}");
    nothing_signed(&smtp, &["EHLO [127.0.0.1]", "STARTTLS"]);

    // An answer slipped in, in clear, behind the go-ahead: no TLS on it.
    let (smtp, server) = on_587();
    smtp.script(
        Step::StartTls,
        Act::Answer("220 2.0.0 Ready to start TLS\r\n250 2.0.0 slipped in".to_owned()),
    );
    let error = connect(&server, &PLAIN, record(ADA), &wire)
        .await
        .unwrap_err();
    assert_eq!(error.kind(), &Kind::Tls, "{error}");
    nothing_signed(&smtp, &["EHLO [127.0.0.1]", "STARTTLS"]);
    assert!(wire.counts().refused.is_empty());
    assert!(
        !wire.counts().sent.contains_key("SMTP AUTH"),
        "{:?}",
        wire.counts()
    );
}

#[tokio::test]
async fn a_server_offering_no_plain_is_said_so_and_never_asked() {
    let (smtp, _) = responder();
    smtp.script(
        Step::Ehlo,
        Act::Answer("250-owl-bench at your service\r\n250 AUTH XOAUTH2".to_owned()),
    );
    let error = connect(&server(&smtp), &PLAIN, record(ADA), &Wire::default())
        .await
        .unwrap_err();
    assert_eq!(error.kind(), &Kind::NoMechanism("PLAIN"), "{error}");
    assert_eq!(error.to_string(), "AUTH: the server offers no AUTH PLAIN");
    nothing_signed(&smtp, &["EHLO [127.0.0.1]"]);
}

#[tokio::test]
async fn another_certificate_is_refused_before_anything() {
    let (smtp, token) = responder();
    let other = Smtp::start(SmtpSetup::default());
    let wire = Wire::default();
    let error = connect(
        &Server::tls("localhost", smtp.port()).trusting(other.certificate_der()),
        &Credentials::XOAuth2 {
            user: ADA,
            token: &token,
        },
        record(ADA),
        &wire,
    )
    .await
    .unwrap_err();
    assert_eq!(error.kind(), &Kind::Certificate, "{error}");
    assert!(smtp.lines().is_empty());
    assert!(wire.counts().sent.is_empty());
}

#[tokio::test]
async fn a_probe_reads_what_the_server_offers_and_gives_it_nothing() {
    // TLS from the first byte: EHLO, then QUIT.
    let (smtp, _) = responder();
    let wire = Wire::default();
    let offered = probe(&server(&smtp), &wire).await.expect("it answers");
    assert!(offered.plain);
    assert_eq!(offered.size, Some(GMAIL_SIZE));
    assert_eq!(lines(&smtp), ["EHLO [127.0.0.1]", "QUIT"]);

    // After STARTTLS.
    let (smtp, server_587) = on_587();
    let offered = probe(&server_587, &wire)
        .await
        .expect("it answers after STARTTLS");
    assert!(offered.plain);
    assert_eq!(
        lines(&smtp),
        ["EHLO [127.0.0.1]", "STARTTLS", "EHLO [127.0.0.1]", "QUIT"]
    );

    // No PLAIN: read, and still nothing asked.
    let (smtp, _) = responder();
    smtp.script(
        Step::Ehlo,
        Act::Answer("250-owl-bench at your service\r\n250 AUTH XOAUTH2".to_owned()),
    );
    let offered = probe(&server(&smtp), &wire).await.expect("it answers");
    assert!(!offered.plain);
    assert_eq!(lines(&smtp), ["EHLO [127.0.0.1]", "QUIT"]);

    // TLS from the first byte at a server that greets in clear: no TLS,
    // no command but the handshake's bytes.
    let (smtp, _) = on_587();
    let error = probe(&server(&smtp), &wire).await.unwrap_err();
    assert_eq!(error.kind(), &Kind::Tls, "{error}");
    assert!(
        !lines(&smtp).iter().any(|l| l.starts_with("EHLO")),
        "{:?}",
        lines(&smtp)
    );

    // On 587 without STARTTLS: said, nothing after EHLO.
    let (smtp, server_587) = on_587();
    smtp.script(
        Step::Ehlo,
        Act::Answer("250-owl-bench at your service\r\n250 AUTH PLAIN".to_owned()),
    );
    let error = probe(&server_587, &wire).await.unwrap_err();
    assert_eq!(error.kind(), &Kind::NoStartTls, "{error}");
    nothing_signed(&smtp, &["EHLO [127.0.0.1]"]);

    let counts = wire.counts();
    assert!(!counts.sent.contains_key("SMTP AUTH"), "{counts:?}");
    assert!(!counts.sent.contains_key("SMTP MAIL"), "{counts:?}");
    assert!(counts.refused.is_empty(), "{counts:?}");
}
