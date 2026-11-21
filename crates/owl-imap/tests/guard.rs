//! The wire guard's table (copy.md section 3): every changing verb refused,
//! in lowercase, after a literal, after SASL and IDLE; the read-only ones
//! let through, byte for byte.

use owl_imap::guard::Guard;
use owl_imap::{Wire, WireCounts};

const ALLOWED: &[&str] = &[
    "a1 CAPABILITY\r\n",
    "a1 capability\r\n",
    "a1 ID (\"name\" \"hocus-owl\" \"version\" \"0.1.0\")\r\n",
    "a1 ENABLE CONDSTORE QRESYNC UTF8=ACCEPT\r\n",
    "a1 LOGIN owl owl-bench\r\n",
    "a1 LOGIN \"owl\" \"pass \\\"word\\\"\"\r\n",
    "a1 login {3}\r\nowl {9}\r\nowl-bench\r\n",
    "a1 LIST \"\" \"*\"\r\n",
    "a1 STATUS \"INBOX\" (MESSAGES UIDNEXT UIDVALIDITY HIGHESTMODSEQ)\r\n",
    "a1 EXAMINE \"[Gmail]/Tous les messages\" (CONDSTORE)\r\n",
    "a1 examine INBOX\r\n",
    "a1 UNSELECT\r\n",
    "a1 NOOP\r\n",
    "a1 IDLE\r\nDONE\r\n",
    "a1 idle\r\ndone\r\n",
    "a1 GETQUOTAROOT \"INBOX\"\r\n",
    "a1 LOGOUT\r\n",
    "a1 UID SEARCH ALL\r\n",
    "a1 uid search UID 1:* NOT DELETED\r\n",
    "a1 UID SEARCH CHARSET UTF-8 SUBJECT {5}\r\nÉté\r\n",
    "a1 UID FETCH 1:* (UID FLAGS INTERNALDATE RFC822.SIZE MODSEQ X-GM-MSGID X-GM-THRID X-GM-LABELS BODY.PEEK[HEADER.FIELDS (From Subject)])\r\n",
    "a1 UID FETCH 1:* (FLAGS X-GM-LABELS) (CHANGEDSINCE 41305)\r\n",
    "a1 UID FETCH 1:* (FLAGS) (CHANGEDSINCE 7 VANISHED)\r\n",
    "a1 UID FETCH 4,7:9 BODY.PEEK[]\r\n",
    "a1 uid fetch 1 (body.peek[]<0.1024> bodystructure body envelope)\r\n",
    "a1 UID FETCH 1 (BODY.PEEK[1.MIME] BINARY.PEEK[2] BINARY.SIZE[2] RFC822.HEADER)\r\n",
    "a1 UID FETCH 1 FAST\r\n",
    "a1 AUTHENTICATE XOAUTH2\r\ndXNlcj1vd2xAZXhhbXBsZS5jb20BYXV0aD1CZWFyZXIgeAEB\r\n\r\na2 CAPABILITY\r\n",
    "a1 AUTHENTICATE PLAIN\r\n*\r\n",
    "a1 NOOP\r\na2 NOOP\r\na3 UID FETCH 1 FLAGS\r\n",
];

const REFUSED: &[(&str, &str)] = &[
    ("a1 SELECT INBOX\r\n", "SELECT"),
    ("a1 select INBOX\r\n", "SELECT"),
    ("a1 STORE 1 +FLAGS (\\Seen)\r\n", "STORE"),
    ("a1 uid store 1:* +flags (\\Deleted)\r\n", "UID STORE"),
    ("a1 UID STORE 1 +X-GM-LABELS (\\Trash)\r\n", "UID STORE"),
    ("a1 COPY 1 Trash\r\n", "COPY"),
    ("a1 UID COPY 1 Trash\r\n", "UID COPY"),
    ("a1 MOVE 1 Trash\r\n", "MOVE"),
    ("a1 uid move 1 \"[Gmail]/Corbeille\"\r\n", "UID MOVE"),
    ("a1 APPEND INBOX {3}\r\n", "APPEND"),
    ("a1 EXPUNGE\r\n", "EXPUNGE"),
    ("a1 UID EXPUNGE 1\r\n", "UID EXPUNGE"),
    ("a1 CLOSE\r\n", "CLOSE"),
    ("a1 CREATE Projets\r\n", "CREATE"),
    ("a1 DELETE Projets\r\n", "DELETE"),
    ("a1 RENAME a b\r\n", "RENAME"),
    ("a1 SUBSCRIBE a\r\n", "SUBSCRIBE"),
    ("a1 UNSUBSCRIBE a\r\n", "UNSUBSCRIBE"),
    ("a1 CHECK\r\n", "CHECK"),
    ("a1 COMPRESS DEFLATE\r\n", "COMPRESS"),
    ("a1 LSUB \"\" \"*\"\r\n", "LSUB"),
    // Sequence numbers: never.
    ("a1 FETCH 1 (FLAGS)\r\n", "FETCH"),
    ("a1 fetch 1:* body.peek[]\r\n", "FETCH"),
    ("a1 SEARCH ALL\r\n", "SEARCH"),
    // What sets `\Seen`.
    ("a1 UID FETCH 1 BODY[]\r\n", "UID FETCH"),
    ("a1 uid fetch 1 (flags body[header])\r\n", "UID FETCH"),
    (
        "a1 UID FETCH 1 (BODY[HEADER.FIELDS (Subject)])\r\n",
        "UID FETCH",
    ),
    ("a1 UID FETCH 1:* (UID RFC822)\r\n", "UID FETCH"),
    ("a1 UID FETCH 1 RFC822.TEXT\r\n", "UID FETCH"),
    ("a1 UID FETCH 1 (BINARY[1])\r\n", "UID FETCH"),
    ("a1 UID FETCH 1 (BODY[]<0.10>)\r\n", "UID FETCH"),
    ("a1 UID FETCH 1 (FLAGS) (UNCHANGEDSINCE 5)\r\n", "UID FETCH"),
    ("a1 UID FETCH 1 (FLAGS) {3}\r\n", "UID FETCH"),
    ("a1 UID FETCH 1 (FLAGS\r\n", "UID FETCH"),
    // After a literal, after SASL, after IDLE.
    (
        "a1 LIST \"\" {1}\r\n*\r\na2 STORE 1 +FLAGS (\\Deleted)\r\n",
        "STORE",
    ),
    (
        "a1 LOGIN {3}\r\nowl {9}\r\nowl-bench\r\na2 expunge\r\n",
        "EXPUNGE",
    ),
    (
        "a1 EXAMINE {3}\r\nabc\r\na2 uid fetch 1 body[]\r\n",
        "UID FETCH",
    ),
    (
        "a1 AUTHENTICATE XOAUTH2\r\ndXNlcj0=\r\na2 DELETE INBOX\r\n",
        "DELETE",
    ),
    ("a1 IDLE\r\nDONE\r\na2 EXPUNGE\r\n", "EXPUNGE"),
    ("a1 IDLE\r\na2 STORE 1 +FLAGS (\\Seen)\r\n", "STORE"),
    // A literal whose fate hangs on the server's capabilities.
    ("a1 LIST \"\" {1+}\r\n*\r\n", "LIST"),
    // Not a command at all.
    ("DONE\r\n", "?"),
    ("* OK hello\r\n", "OK"),
    ("+ abc\r\n", "ABC"),
    ("a1\r\n", "?"),
];

fn feed(guard: &mut Guard, bytes: &[u8], one_by_one: bool) -> Result<Vec<u8>, String> {
    let mut out = Vec::new();
    let pieces: Vec<&[u8]> = if one_by_one {
        bytes.chunks(1).collect()
    } else {
        vec![bytes]
    };
    for piece in pieces {
        match guard.write(piece) {
            Ok(written) => out.extend(written),
            Err(refusal) => return Err(refusal.verb),
        }
    }
    Ok(out)
}

#[test]
fn the_read_only_verbs_pass_byte_for_byte() {
    for one_by_one in [false, true] {
        for line in ALLOWED {
            let mut guard = Guard::new(Wire::default());
            let out = feed(&mut guard, line.as_bytes(), one_by_one);
            assert_eq!(
                out.as_deref(),
                Ok(line.as_bytes()),
                "{line:?} (one byte at a time: {one_by_one})"
            );
        }
    }
}

#[test]
fn every_changing_verb_is_refused() {
    for one_by_one in [false, true] {
        for (line, verb) in REFUSED {
            let wire = Wire::default();
            let mut guard = Guard::new(wire.clone());
            let out = feed(&mut guard, line.as_bytes(), one_by_one);
            assert_eq!(
                out.map_err(|v| v == *verb),
                Err(true),
                "{line:?} (one byte at a time: {one_by_one})"
            );
            assert_eq!(wire.counts().refused.get(*verb), Some(&1), "{line:?}");
            // Once refused, nothing more goes.
            assert!(guard.write(b"a9 NOOP\r\n").is_err(), "{line:?}");
        }
    }
}

#[test]
fn the_counts_hold_verbs_only() {
    let wire = Wire::default();
    let mut guard = Guard::new(wire.clone());
    let lines = "a1 LOGIN owl secret-password\r\na2 EXAMINE \"Projets/&AMk-t&AOk-\"\r\n\
                 a3 UID FETCH 1:* (FLAGS)\r\na4 IDLE\r\nDONE\r\na5 UID FETCH 1 (FLAGS)\r\n";
    feed(&mut guard, lines.as_bytes(), false).unwrap();
    assert!(
        feed(
            &mut guard,
            b"a6 STORE 1 +FLAGS (\\Deleted secret)\r\n",
            false
        )
        .is_err()
    );
    let counts = wire.counts();
    let sent: Vec<(&str, u64)> = counts.sent.iter().map(|(v, n)| (v.as_str(), *n)).collect();
    assert_eq!(
        sent,
        [
            ("DONE", 1),
            ("EXAMINE", 1),
            ("IDLE", 1),
            ("LOGIN", 1),
            ("UID FETCH", 2)
        ]
    );
    assert_eq!(counts.refused.keys().collect::<Vec<_>>(), ["STORE"]);
    let WireCounts { sent, refused, .. } = counts;
    let words = format!("{sent:?}{refused:?}");
    assert!(
        !words.contains("secret") && !words.contains("Projets"),
        "{words}"
    );
}
