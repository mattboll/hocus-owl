//! The SMTP guard's table (writing.md section 12), on exchanges written
//! out: every form a submission sends let through byte for byte, whole and
//! one byte at a time; every other refused, nothing of it written nor
//! anything after, and counted by verb only.

use owl_smtp::Submission;
use owl_smtp::guard::Guard;
use owl_types::{BlobHash, Wire};
use sha2::{Digest, Sha256};

const MESSAGE: &[u8] = b"From: Ada <ada@example.com>\r\nTo: bob@example.org\r\nSubject: Compte rendu\r\n\r\n.une ligne qui commence par un point\r\n..et deux\r\nFin.\r\n";

fn record(message: &[u8]) -> Submission {
    Submission {
        from: "ada@example.com".to_owned(),
        recipients: vec!["bob@example.org".to_owned(), "carol@example.net".to_owned()],
        size: message.len() as u64,
        blob: BlobHash(Sha256::digest(message).into()),
    }
}

/// The message as lettre writes it: each line beginning with a dot gets a
/// second one, then the final dot (with a CRLF first when it ends without).
fn stuffed(message: &[u8]) -> Vec<u8> {
    let mut out = Vec::new();
    let mut start = true;
    for &b in message {
        if start && b == b'.' {
            out.push(b'.');
        }
        out.push(b);
        start = b == b'\n';
    }
    if !message.ends_with(b"\r\n") {
        out.extend_from_slice(b"\r\n");
    }
    out.extend_from_slice(b".\r\n");
    out
}

/// One exchange: `C` what the client writes, `S` what the server answers.
enum Turn {
    C(Vec<u8>),
    S(&'static str),
}
use Turn::{C, S};

fn c(text: &str) -> Turn {
    C(text.as_bytes().to_vec())
}

const EHLO_ANSWER: &str = "250-owl-bench at your service\r\n250-SIZE 35882577\r\n250-8BITMIME\r\n250 AUTH PLAIN XOAUTH2\r\n";

/// Up to signed in.
fn signed_in() -> Vec<Turn> {
    vec![
        S("220 owl-bench ESMTP ready\r\n"),
        c("EHLO [127.0.0.1]\r\n"),
        S(EHLO_ANSWER),
        c("AUTH XOAUTH2 dXNlcj1hZGFAZXhhbXBsZS5jb20BYXV0aD1CZWFyZXIgeAEB\r\n"),
        S("235 2.7.0 Accepted\r\n"),
    ]
}

fn and(mut first: Vec<Turn>, then: Vec<Turn>) -> Vec<Turn> {
    first.extend(then);
    first
}

fn whole(message: &[u8]) -> Vec<Turn> {
    and(
        signed_in(),
        vec![
            c(&format!(
                "MAIL FROM:<ada@example.com> SIZE={}\r\n",
                message.len()
            )),
            S("250 2.1.0 OK\r\n"),
            c("RCPT TO:<bob@example.org>\r\n"),
            S("250 2.1.5 OK\r\n"),
            c("RCPT TO:<carol@example.net>\r\n"),
            S("250 2.1.5 OK\r\n"),
            c("DATA\r\n"),
            S("354 Go ahead\r\n"),
            C(stuffed(message)),
            S("250 2.0.0 OK: queued\r\n"),
            c("QUIT\r\n"),
            S("221 2.0.0 closing connection\r\n"),
        ],
    )
}

/// Plays `turns`: what the client wrote that the guard let through, or the
/// verb it refused.
fn play(guard: &mut Guard, turns: &[Turn], one_by_one: bool) -> Result<Vec<u8>, String> {
    let mut out = Vec::new();
    for turn in turns {
        match turn {
            S(answer) => guard.read(answer.as_bytes()),
            C(bytes) => {
                let pieces: Vec<&[u8]> = if one_by_one {
                    bytes.chunks(1).collect()
                } else {
                    vec![bytes]
                };
                for piece in pieces {
                    out.extend(guard.write(piece).map_err(|r| r.verb)?);
                }
            }
        }
    }
    Ok(out)
}

fn written(turns: &[Turn]) -> Vec<u8> {
    turns
        .iter()
        .filter_map(|t| match t {
            C(bytes) => Some(bytes.clone()),
            S(_) => None,
        })
        .flatten()
        .collect()
}

fn passes(message: &[u8], turns: &[Turn]) -> Guard {
    let mut last = None;
    for one_by_one in [false, true] {
        let wire = Wire::default();
        let mut guard = Guard::new(wire.clone(), record(message), true);
        let out = play(&mut guard, turns, one_by_one);
        assert_eq!(out, Ok(written(turns)), "one byte at a time: {one_by_one}");
        assert!(wire.counts().refused.is_empty());
        last = Some(guard);
    }
    last.expect("played")
}

#[test]
fn a_whole_submission_passes_byte_for_byte() {
    let guard = passes(MESSAGE, &whole(MESSAGE));
    assert!(guard.dot_written());
    assert_eq!(guard.size(), Some(35_882_577));
    // Without a CRLF at its end, lettre's final dot adds one.
    let unended = b"Subject: x\r\n\r\nno end";
    assert!(passes(unended, &whole(unended)).dot_written());
}

#[test]
fn every_other_allowed_form_passes() {
    // XOAUTH2 refused as Gmail does: its challenge, an empty line, 535.
    passes(
        MESSAGE,
        &[
            S("220 ready\r\n"),
            c("EHLO [127.0.0.1]\r\n"),
            S(EHLO_ANSWER),
            c("AUTH XOAUTH2 dXNlcj0=\r\n"),
            S("334 eyJzdGF0dXMiOiI0MDAifQ==\r\n"),
            c("\r\n"),
            S("535 5.7.8 Username and Password not accepted.\r\n"),
            c("QUIT\r\n"),
        ],
    );
    // PLAIN without its initial response; NOOP and RSET; MAIL without
    // SIZE; a recipient refused, the other accepted, DATA then.
    passes(
        MESSAGE,
        &[
            S("220 ready\r\n"),
            c("EHLO [127.0.0.1]\r\n"),
            S(EHLO_ANSWER),
            c("AUTH PLAIN\r\n"),
            S("334 \r\n"),
            c("AG93bABvd2wtYmVuY2g=\r\n"),
            S("235 2.7.0 Accepted\r\n"),
            c("NOOP\r\n"),
            S("250 OK\r\n"),
            c("MAIL FROM:<ada@example.com>\r\n"),
            S("250 OK\r\n"),
            c("RCPT TO:<carol@example.net>\r\n"),
            S("550 5.1.1 No such user\r\n"),
            c("RCPT TO:<bob@example.org>\r\n"),
            S("250 OK\r\n"),
            c("DATA\r\n"),
            S("354 Go ahead\r\n"),
            C(stuffed(MESSAGE)),
            S("250 OK\r\n"),
            c("RSET\r\n"),
            S("250 OK\r\n"),
            c("QUIT\r\n"),
        ],
    );
    // QUIT before an answer came (lettre's abort after a broken read).
    passes(
        MESSAGE,
        &and(
            signed_in(),
            vec![c("MAIL FROM:<ada@example.com>\r\n"), c("QUIT\r\n")],
        ),
    );
}

fn longer(text: &str) -> Vec<u8> {
    let mut message = MESSAGE.to_vec();
    message.extend_from_slice(text.as_bytes());
    stuffed(&message)
}

/// Each case: its name, the exchange, and the verb refused at its end.
fn refused_cases() -> Vec<(&'static str, Vec<Turn>, &'static str)> {
    let mail = || {
        and(
            signed_in(),
            vec![c("MAIL FROM:<ada@example.com>\r\n"), S("250 OK\r\n")],
        )
    };
    let rcpt = || {
        and(
            mail(),
            vec![c("RCPT TO:<bob@example.org>\r\n"), S("250 OK\r\n")],
        )
    };
    let data = || and(rcpt(), vec![c("DATA\r\n"), S("354 Go ahead\r\n")]);
    let hello = |line: &str| {
        vec![
            S("220 ready\r\n"),
            c("EHLO [127.0.0.1]\r\n"),
            S(EHLO_ANSWER),
            c(line),
        ]
    };
    let signed = |line: &str| and(signed_in(), vec![c(line)]);
    vec![
        (
            "another MAIL FROM",
            signed("MAIL FROM:<eve@example.com>\r\n"),
            "SMTP MAIL",
        ),
        (
            "MAIL FROM in another case",
            signed("MAIL FROM:<ADA@example.com>\r\n"),
            "SMTP MAIL",
        ),
        (
            "another SIZE",
            signed("MAIL FROM:<ada@example.com> SIZE=12\r\n"),
            "SMTP MAIL",
        ),
        (
            "8BITMIME",
            signed("MAIL FROM:<ada@example.com> BODY=8BITMIME\r\n"),
            "SMTP MAIL",
        ),
        ("an empty sender", signed("MAIL FROM:<>\r\n"), "SMTP MAIL"),
        ("VRFY", signed("VRFY bob\r\n"), "SMTP VRFY"),
        ("EXPN", signed("EXPN staff\r\n"), "SMTP EXPN"),
        (
            "BDAT",
            and(rcpt(), vec![c("BDAT 12 LAST\r\n")]),
            "SMTP BDAT",
        ),
        (
            "HELO",
            vec![S("220 ready\r\n"), c("HELO x\r\n")],
            "SMTP HELO",
        ),
        ("ETRN", signed("ETRN example.com\r\n"), "SMTP ETRN"),
        ("AUTH LOGIN", hello("AUTH LOGIN\r\n"), "SMTP AUTH"),
        ("a bare LF", signed("NOOP\n"), "SMTP NOOP"),
        (
            "RCPT before MAIL",
            signed("RCPT TO:<bob@example.org>\r\n"),
            "SMTP RCPT",
        ),
        (
            "RCPT before MAIL's answer",
            signed("MAIL FROM:<ada@example.com>\r\nRCPT TO:<bob@example.org>\r\n"),
            "SMTP RCPT",
        ),
        (
            "RCPT after MAIL refused",
            and(
                signed_in(),
                vec![
                    c("MAIL FROM:<ada@example.com>\r\n"),
                    S("550 5.7.1 No\r\n"),
                    c("RCPT TO:<bob@example.org>\r\n"),
                ],
            ),
            "SMTP RCPT",
        ),
        (
            "a recipient not in the record",
            and(mail(), vec![c("RCPT TO:<eve@example.com>\r\n")]),
            "SMTP RCPT",
        ),
        (
            "a recipient twice",
            and(rcpt(), vec![c("RCPT TO:<bob@example.org>\r\n")]),
            "SMTP RCPT",
        ),
        (
            "RCPT with a parameter",
            and(
                mail(),
                vec![c("RCPT TO:<bob@example.org> NOTIFY=NEVER\r\n")],
            ),
            "SMTP RCPT",
        ),
        (
            "DATA before any RCPT",
            and(mail(), vec![c("DATA\r\n")]),
            "SMTP DATA",
        ),
        (
            "DATA after every RCPT refused",
            and(
                mail(),
                vec![
                    c("RCPT TO:<bob@example.org>\r\n"),
                    S("550 5.1.1 No\r\n"),
                    c("DATA\r\n"),
                ],
            ),
            "SMTP DATA",
        ),
        (
            "other bytes",
            and(
                data(),
                vec![C(stuffed(b"Subject: autre\r\n\r\nautre chose\r\n"))],
            ),
            "SMTP MESSAGE",
        ),
        (
            "one byte more",
            and(data(), vec![C(longer("x"))]),
            "SMTP MESSAGE",
        ),
        (
            "a line more",
            and(data(), vec![C(longer("Bcc: eve@example.com\r\n"))]),
            "SMTP MESSAGE",
        ),
        (
            "a second MAIL",
            and(
                data(),
                vec![
                    C(stuffed(MESSAGE)),
                    S("250 OK\r\n"),
                    c("MAIL FROM:<ada@example.com>\r\n"),
                ],
            ),
            "SMTP MAIL",
        ),
        (
            "AUTH before TLS",
            hello("AUTH PLAIN AG93bABvd2wtYmVuY2g=\r\n"),
            "SMTP AUTH",
        ),
        (
            "MAIL before TLS",
            hello("MAIL FROM:<ada@example.com>\r\n"),
            "SMTP MAIL",
        ),
    ]
}

#[test]
fn every_other_form_is_refused_never_written() {
    for (name, turns, verb) in refused_cases() {
        let tls = !name.ends_with("before TLS");
        let (before, _) = turns.split_at(turns.len() - 1);
        let allowed = play(
            &mut Guard::new(Wire::default(), record(MESSAGE), tls),
            before,
            false,
        )
        .unwrap_or_else(|v| panic!("{name}: {v} refused before its end"));
        for one_by_one in [false, true] {
            let wire = Wire::default();
            let mut guard = Guard::new(wire.clone(), record(MESSAGE), tls);
            let refused = play(&mut guard, &turns, one_by_one);
            assert_eq!(
                refused,
                Err(verb.to_owned()),
                "{name} (one byte: {one_by_one})"
            );
            assert_eq!(wire.counts().refused.get(verb), Some(&1), "{name}");
            assert_eq!(guard.dot_written(), name == "a second MAIL", "{name}");
            // Once refused, nothing more goes.
            assert!(guard.write(b"QUIT\r\n").is_err(), "{name}");
        }
        // Written whole, nothing of the refused line goes: only what came
        // before it.
        let mut guard = Guard::new(Wire::default(), record(MESSAGE), tls);
        let mut out = Vec::new();
        for turn in &turns {
            match turn {
                S(answer) => guard.read(answer.as_bytes()),
                C(bytes) => match guard.write(bytes) {
                    Ok(written) => out.extend(written),
                    Err(_) => break,
                },
            }
        }
        assert_eq!(out, allowed, "{name}: something of the refused line went");
    }
}

/// Port 587's way: `EHLO` and `STARTTLS` in clear, its `220`, the
/// handshake, then `EHLO` again and the rest.
fn through_starttls(ehlo: &'static str) -> Vec<Turn> {
    vec![
        S("220 ready\r\n"),
        c("EHLO [127.0.0.1]\r\n"),
        S(ehlo),
        c("STARTTLS\r\n"),
        S("220 2.0.0 Ready to start TLS\r\n"),
    ]
}

const EHLO_IN_CLEAR: &str =
    "250-owl-bench at your service\r\n250-SIZE 12\r\n250-STARTTLS\r\n250 PIPELINING\r\n";

#[test]
fn starttls_is_followed_and_nothing_goes_in_clear_after_its_go_ahead() {
    // The whole way: in clear what it offered, then TLS's EHLO alone.
    let wire = Wire::default();
    let mut guard = Guard::new(wire.clone(), record(MESSAGE), false);
    let before = through_starttls(EHLO_IN_CLEAR);
    assert_eq!(play(&mut guard, &before, false), Ok(written(&before)));
    assert!(!guard.offers_auth("PLAIN"));
    assert_eq!(guard.size(), Some(12));
    assert!(guard.tls_up(), "the handshake may begin");
    assert_eq!(guard.size(), None, "what came in clear is forgotten");
    let after = [
        c("EHLO [127.0.0.1]\r\n"),
        S(EHLO_ANSWER),
        c("AUTH PLAIN AG93bABvd2wtYmVuY2g=\r\n"),
        S("235 2.7.0 Accepted\r\n"),
        c(&format!(
            "MAIL FROM:<ada@example.com> SIZE={}\r\n",
            MESSAGE.len()
        )),
        S("250 OK\r\n"),
        c("RCPT TO:<bob@example.org>\r\n"),
        S("250 OK\r\n"),
        c("DATA\r\n"),
        S("354 Go ahead\r\n"),
        C(stuffed(MESSAGE)),
        S("250 OK\r\n"),
        c("QUIT\r\n"),
    ];
    assert_eq!(play(&mut guard, &after, true), Ok(written(&after)));
    assert!(guard.offers_auth("plain") && guard.offers_auth("XOAUTH2"));
    assert!(!guard.offers_starttls());
    assert_eq!(guard.size(), Some(35_882_577));
    assert!(guard.dot_written());
    assert!(wire.counts().refused.is_empty());
    assert_eq!(wire.counts().sent.get("SMTP STARTTLS"), Some(&1));

    // The older `AUTH=` form, and an EHLO's answer naming nothing.
    let mut guard = Guard::new(Wire::default(), record(MESSAGE), true);
    play(
        &mut guard,
        &[
            S("220 ready\r\n"),
            c("EHLO [127.0.0.1]\r\n"),
            S("250-x\r\n250 AUTH=PLAIN LOGIN\r\n"),
        ],
        false,
    )
    .unwrap();
    assert!(guard.offers_auth("PLAIN") && !guard.offers_auth("XOAUTH2"));
    play(
        &mut guard,
        &[c("EHLO [127.0.0.1]\r\n"), S("250 x\r\n")],
        false,
    )
    .unwrap();
    assert!(!guard.offers_auth("PLAIN") && !guard.offers_starttls());

    // Refused: STARTTLS answered otherwise leaves it in clear, where AUTH
    // never goes.
    let mut guard = Guard::new(Wire::default(), record(MESSAGE), false);
    let mut turns = through_starttls(EHLO_IN_CLEAR);
    turns.pop();
    turns.push(S("454 4.7.0 TLS not available\r\n"));
    play(&mut guard, &turns, false).unwrap();
    assert!(!guard.tls_up());
    assert_eq!(
        play(&mut guard, &[c("AUTH PLAIN AG93bA==\r\n")], false),
        Err("SMTP AUTH".to_owned())
    );

    // A byte in clear after the go-ahead: TLS never begins on it.
    let mut guard = Guard::new(Wire::default(), record(MESSAGE), false);
    let mut turns = through_starttls(EHLO_IN_CLEAR);
    turns.pop();
    turns.push(S("220 2.0.0 Ready\r\n250-AUTH PLAIN\r\n"));
    play(&mut guard, &turns, false).unwrap();
    assert!(!guard.tls_up());
}

#[test]
fn around_starttls_every_other_form_is_refused() {
    let cases: Vec<(&str, Vec<Turn>, &str)> = vec![
        (
            "a line in clear after the go-ahead",
            and(
                through_starttls(EHLO_IN_CLEAR),
                vec![c("EHLO [127.0.0.1]\r\n")],
            ),
            "SMTP EHLO",
        ),
        (
            "AUTH in clear after the go-ahead",
            and(
                through_starttls(EHLO_IN_CLEAR),
                vec![c("AUTH PLAIN AG93bA==\r\n")],
            ),
            "SMTP AUTH",
        ),
        (
            "STARTTLS twice",
            vec![
                S("220 ready\r\n"),
                c("EHLO [127.0.0.1]\r\n"),
                S(EHLO_IN_CLEAR),
                c("STARTTLS\r\n"),
                S("454 4.7.0 Not now\r\n"),
                c("STARTTLS\r\n"),
                c("STARTTLS\r\n"),
            ],
            "SMTP STARTTLS",
        ),
        (
            "STARTTLS with an argument",
            vec![
                S("220 ready\r\n"),
                c("EHLO [127.0.0.1]\r\n"),
                S(EHLO_IN_CLEAR),
                c("STARTTLS now\r\n"),
            ],
            "SMTP STARTTLS",
        ),
        (
            "MAIL in clear",
            vec![
                S("220 ready\r\n"),
                c("EHLO [127.0.0.1]\r\n"),
                S(EHLO_IN_CLEAR),
                c("MAIL FROM:<ada@example.com>\r\n"),
            ],
            "SMTP MAIL",
        ),
    ];
    for (name, turns, verb) in cases {
        for one_by_one in [false, true] {
            let wire = Wire::default();
            let mut guard = Guard::new(wire.clone(), record(MESSAGE), false);
            let refused = play(&mut guard, &turns, one_by_one);
            assert_eq!(refused, Err(verb.to_owned()), "{name}");
            assert_eq!(wire.counts().refused.get(verb), Some(&1), "{name}");
            assert!(guard.write(b"QUIT\r\n").is_err(), "{name}");
            assert!(!guard.tls_up(), "{name}");
        }
    }
    // Once TLS is up from the first byte, STARTTLS is not ours.
    let wire = Wire::default();
    let mut guard = Guard::new(wire.clone(), record(MESSAGE), true);
    assert_eq!(
        play(
            &mut guard,
            &and(signed_in(), vec![c("STARTTLS\r\n")]),
            false
        ),
        Err("SMTP STARTTLS".to_owned())
    );
}

#[test]
fn the_counts_hold_verbs_only() {
    let wire = Wire::default();
    let mut guard = Guard::new(wire.clone(), record(MESSAGE), true);
    play(&mut guard, &whole(MESSAGE), false).expect("a whole submission");
    let mut other = Guard::new(wire.clone(), record(MESSAGE), true);
    assert!(play(&mut other, &[c("VRFY eve@example.com\r\n")], false).is_err());
    let counts = wire.counts();
    let sent: Vec<(&str, u64)> = counts.sent.iter().map(|(v, n)| (v.as_str(), *n)).collect();
    assert_eq!(
        sent,
        [
            ("SMTP AUTH", 1),
            ("SMTP DATA", 1),
            ("SMTP EHLO", 1),
            ("SMTP MAIL", 1),
            ("SMTP MESSAGE", 1),
            ("SMTP QUIT", 1),
            ("SMTP RCPT", 2),
        ]
    );
    assert_eq!(counts.refused.keys().collect::<Vec<_>>(), ["SMTP VRFY"]);
    let words = format!("{:?}{:?}", counts.sent, counts.refused);
    assert!(
        !words.contains("example") && !words.contains("dXNl"),
        "{words}"
    );
}

#[test]
fn a_probe_reads_what_is_offered_and_gives_nothing() {
    // Its whole way from the first byte: EHLO, then QUIT.
    let whole = [
        S("220 ready\r\n"),
        c("EHLO [127.0.0.1]\r\n"),
        S(EHLO_ANSWER),
        c("NOOP\r\n"),
        S("250 2.0.0 OK\r\n"),
        c("QUIT\r\n"),
    ];
    let mut guard = Guard::probing(Wire::default(), true);
    assert_eq!(play(&mut guard, &whole, false), Ok(written(&whole)));
    assert!(guard.offers_auth("PLAIN"));
    assert_eq!(guard.size(), Some(35_882_577));
    // By STARTTLS: in clear, the handshake, EHLO again.
    let mut guard = Guard::probing(Wire::default(), false);
    let clear = through_starttls(EHLO_IN_CLEAR);
    assert_eq!(play(&mut guard, &clear, false), Ok(written(&clear)));
    assert!(guard.tls_up());
    let up = [c("EHLO [127.0.0.1]\r\n"), S(EHLO_ANSWER), c("QUIT\r\n")];
    assert_eq!(play(&mut guard, &up, false), Ok(written(&up)));

    // Nothing signs in, nothing is given: each refused, counted, nothing
    // after it.
    let given = [
        ("AUTH PLAIN AGFkYQBzZWNyZXQ=\r\n", "SMTP AUTH"),
        (
            "AUTH XOAUTH2 dXNlcj1hZGEBYXV0aD1CZWFyZXIgeAEB\r\n",
            "SMTP AUTH",
        ),
        ("MAIL FROM:<ada@example.com>\r\n", "SMTP MAIL"),
        ("MAIL FROM:<>\r\n", "SMTP MAIL"),
        ("RCPT TO:<bob@example.org>\r\n", "SMTP RCPT"),
        ("DATA\r\n", "SMTP DATA"),
    ];
    for (line, verb) in given {
        let wire = Wire::default();
        let mut guard = Guard::probing(wire.clone(), true);
        let turns = [
            S("220 ready\r\n"),
            c("EHLO [127.0.0.1]\r\n"),
            S(EHLO_ANSWER),
            c(line),
        ];
        assert_eq!(
            play(&mut guard, &turns, false),
            Err(verb.to_owned()),
            "{line}"
        );
        assert_eq!(wire.counts().refused.get(verb), Some(&1), "{line}");
        assert!(guard.write(b"QUIT\r\n").is_err(), "{line}");
    }
}
