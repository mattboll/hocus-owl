//! The wire guard's table (copy.md section 3): every changing verb refused,
//! in lowercase, after a literal, after SASL and IDLE; the read-only ones
//! let through, byte for byte. A gesture connection's guard (triage.md
//! section 12): the forms gestures send let through, every other refused,
//! on Gmail, on a plain server, and on one without MOVE.

use std::collections::BTreeSet;

use owl_imap::guard::{APPEND_LIMIT, Guard, Rules};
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

// --- a gesture connection's guard (triage.md section 12) ---

fn names(names: &[&str]) -> BTreeSet<String> {
    names.iter().map(|n| (*n).to_owned()).collect()
}

/// Gmail in French, as `connect_gestures` sets it from LIST and the
/// account: one Plus tard label created, the mark's label creatable.
fn gmail() -> Rules {
    Rules {
        gmail: true,
        moves: true,
        uidplus: true,
        destinations: names(&["[Gmail]/Tous les messages", "[Gmail]/Corbeille"]),
        special: names(&[
            "[Gmail]/Tous les messages",
            "[Gmail]/Corbeille",
            "[Gmail]/Spam",
            "[Gmail]/Brouillons",
            "[Gmail]/Messages envoy&AOk-s",
            "[Gmail]/Important",
        ]),
        later: vec!["Plus tard/".to_owned(), "Later/".to_owned()],
        creatable: names(&["Marqu&AOk- important"]),
        created: names(&["Plus tard/2026-11-20"]),
        trash: names(&["[Gmail]/Corbeille"]),
        junk: names(&["[Gmail]/Spam"]),
        all: names(&["[Gmail]/Tous les messages"]),
        returns: BTreeSet::new(),
        // Gmail files its own copy: never an APPEND, whatever is named.
        sent: Some("[Gmail]/Messages envoy&AOk-s".to_owned()),
        drafts: Some("[Gmail]/Brouillons".to_owned()),
        append_limit: APPEND_LIMIT,
    }
}

/// A plain server with MOVE; a day's folder created, which `DELETE` must
/// still never remove there.
fn plain() -> Rules {
    Rules {
        gmail: false,
        moves: true,
        uidplus: true,
        destinations: names(&["Archives", "Trash"]),
        special: names(&["Archives", "Trash", "Junk", "Sent", "Drafts"]),
        later: vec!["Plus tard/".to_owned()],
        creatable: names(&["Archives"]),
        created: names(&["Plus tard/2026-11-20"]),
        trash: names(&["Trash"]),
        junk: names(&["Junk"]),
        all: BTreeSet::new(),
        returns: names(&["Projets", "Sent", "Archives"]),
        sent: None,
        drafts: Some("Drafts".to_owned()),
        append_limit: APPEND_LIMIT,
    }
}

/// A plain server whose account appends its own copy of what it sends
/// (`ClientSaves`), its Sent found, its limit 64 bytes.
fn plain_copying() -> Rules {
    Rules {
        sent: Some("Sent".to_owned()),
        append_limit: 64,
        ..plain()
    }
}

fn plain_without_move() -> Rules {
    Rules {
        moves: false,
        ..plain()
    }
}

fn gesture_guard(rules: Rules, wire: &Wire) -> Guard {
    let mut guard = Guard::gestures(wire.clone());
    assert!(guard.set_rules(rules.clone()));
    // Once only.
    assert!(!guard.set_rules(rules));
    guard
}

/// What a gesture may send on Gmail, as `GestureSession` writes it.
const GMAIL_ALLOWED: &[&str] = &[
    "a1 SELECT \"[Gmail]/Tous les messages\" (CONDSTORE)\r\n",
    "a1 select \"INBOX\"\r\n",
    "a1 UID STORE 3:5,7 +FLAGS (\\Seen)\r\n",
    "a1 UID STORE 3 (UNCHANGEDSINCE 41305) -FLAGS (\\Seen)\r\n",
    "a1 uid store 3 +x-gm-labels (\\Inbox \"Plus tard/2026-12-03\")\r\n",
    "a1 UID STORE 3 -X-GM-LABELS (\\Inbox)\r\n",
    "a1 UID STORE 3 (UNCHANGEDSINCE 7) -X-GM-LABELS (\"Later/2026-12-03\")\r\n",
    "a1 UID STORE 3 +X-GM-LABELS (\"Marqu&AOk- important\" \"Projets/\\\"\\\\x\\\"\")\r\n",
    "a1 UID MOVE 3,9 \"[Gmail]/Corbeille\"\r\n",
    "a1 UID MOVE 3 \"INBOX\"\r\n",
    "a1 uid move 3 \"[Gmail]/Tous les messages\"\r\n",
    "a1 CREATE \"Plus tard/2026-12-03\"\r\n",
    "a1 CREATE \"Marqu&AOk- important\"\r\n",
    "a1 STATUS \"Plus tard/2026-11-20\" (MESSAGES UIDNEXT UIDVALIDITY HIGHESTMODSEQ)\r\na2 DELETE \"Plus tard/2026-11-20\"\r\n",
    "a1 SELECT \"INBOX\"\r\na2 UID STORE 1 +FLAGS (\\Seen)\r\na3 IDLE\r\nDONE\r\na4 UNSELECT\r\n",
];

/// What a gesture may send on a plain server without MOVE: the move by
/// copy, ended by exactly its UIDs.
const PLAIN_WITHOUT_MOVE_ALLOWED: &[&str] = &[
    "a1 UID COPY 3:5 \"Archives\"\r\n",
    "a1 UID COPY 3 \"Plus tard/2026-12-03\"\r\n",
    "a1 UID STORE 3:5 +FLAGS (\\Deleted)\r\na2 UID EXPUNGE 3:5\r\n",
    "a1 uid store 3,8 +flags (\\deleted)\r\na2 uid expunge 3,8\r\n",
    "a1 UID STORE 3:5 +FLAGS (\\Deleted)\r\na2 UID STORE 3:5 -FLAGS (\\Deleted)\r\n",
    "a1 UID STORE 3 +FLAGS ($Important)\r\n",
    "a1 UID STORE 3 -FLAGS (\\Seen $Important)\r\n",
    "a1 CREATE \"Archives\"\r\n",
    // Out of the Trash, back to the folder a Trash gesture took it from.
    "a1 SELECT \"Trash\"\r\na2 UID COPY 3 \"Projets\"\r\na3 UID STORE 3 +FLAGS (\\Deleted)\r\na4 UID EXPUNGE 3\r\n",
];

const PLAIN_ALLOWED: &[&str] = &[
    // Out of the Trash, back to the folder a Trash gesture took it from.
    "a1 SELECT \"Trash\" (CONDSTORE)\r\na2 UID MOVE 3 \"Projets\"\r\n",
    "a1 SELECT \"Trash\"\r\na2 uid move 3:4 \"Sent\"\r\na3 UID MOVE 5 \"Projets\"\r\n",
    "a1 UID MOVE 3 \"Archives\"\r\n",
    "a1 UID MOVE 3 \"Plus tard/2026-12-03\"\r\n",
    "a1 UID MOVE 3 \"inbox\"\r\n",
    "a1 UID STORE 3 +FLAGS (\\Seen $Important)\r\n",
];

/// Refused on Gmail, with the verb counted.
const GMAIL_REFUSED: &[(&str, &str)] = &[
    ("a1 EXPUNGE\r\n", "EXPUNGE"),
    ("a1 expunge\r\n", "EXPUNGE"),
    ("a1 CLOSE\r\n", "CLOSE"),
    ("a1 close\r\n", "CLOSE"),
    // The bare forms, which replace.
    ("a1 UID STORE 3 FLAGS (\\Seen)\r\n", "UID STORE"),
    ("a1 uid store 3 flags (\\seen)\r\n", "UID STORE"),
    ("a1 UID STORE 3 X-GM-LABELS (\\Inbox)\r\n", "UID STORE"),
    ("a1 UID STORE 3 +FLAGS.SILENT (\\Seen)\r\n", "UID STORE"),
    ("a1 STORE 3 +FLAGS (\\Seen)\r\n", "STORE"),
    // `\Deleted` on Gmail, in any form.
    ("a1 UID STORE 3 +FLAGS (\\Deleted)\r\n", "UID STORE"),
    ("a1 uid store 3 +flags (\\deleted)\r\n", "UID STORE"),
    ("a1 UID STORE 3 +FLAGS (\\Seen \\Deleted)\r\n", "UID STORE"),
    ("a1 UID STORE 3 -FLAGS (\\Deleted)\r\n", "UID STORE"),
    ("a1 UID STORE 3 +FLAGS \\Deleted\r\n", "UID STORE"),
    // Flags and labels gestures do not set; every UID at once.
    ("a1 UID STORE 1:* +FLAGS (\\Seen)\r\n", "UID STORE"),
    ("a1 UID STORE 3 +FLAGS (\\Flagged)\r\n", "UID STORE"),
    ("a1 UID STORE 3 +FLAGS ($Important)\r\n", "UID STORE"),
    ("a1 UID STORE 3 +X-GM-LABELS (\\Trash)\r\n", "UID STORE"),
    ("a1 uid store 3 +x-gm-labels (\\spam)\r\n", "UID STORE"),
    (
        "a1 UID STORE 3 +X-GM-LABELS (\"\\\\Trash\")\r\n",
        "UID STORE",
    ),
    (
        "a1 UID STORE 3 +X-GM-LABELS (\"[Gmail]/Corbeille\")\r\n",
        "UID STORE",
    ),
    (
        "a1 UID STORE 3 -X-GM-LABELS (\"[Gmail]/Tous les messages\")\r\n",
        "UID STORE",
    ),
    ("a1 UID STORE 3 +X-GM-LABELS ()\r\n", "UID STORE"),
    (
        "a1 UID STORE 3 (UNCHANGEDSINCE x) +FLAGS (\\Seen)\r\n",
        "UID STORE",
    ),
    ("a1 UID STORE 3 +FLAGS (\\Seen) extra\r\n", "UID STORE"),
    // Around literals.
    ("a1 UID STORE 3 +X-GM-LABELS ({6}\r\n", "UID STORE"),
    ("a1 uid store 3 +flags {7}\r\n", "UID STORE"),
    ("a1 APPEND \"INBOX\" {3}\r\n", "APPEND"),
    ("a1 append INBOX (\\Seen) {3}\r\n", "APPEND"),
    ("a1 CREATE {9}\r\n", "CREATE"),
    ("a1 DELETE {20}\r\n", "DELETE"),
    ("a1 UID MOVE 3 {5}\r\n", "UID MOVE"),
    ("a1 SELECT {5}\r\n", "SELECT"),
    (
        "a1 LIST \"\" {1}\r\n*\r\na2 UID STORE 3 FLAGS (\\Seen)\r\n",
        "UID STORE",
    ),
    (
        "a1 UID SEARCH SUBJECT {5}\r\nhello\r\na2 expunge\r\n",
        "EXPUNGE",
    ),
    ("a1 IDLE\r\nDONE\r\na2 CLOSE\r\n", "CLOSE"),
    ("a1 IDLE\r\na2 UID EXPUNGE 3\r\n", "UID EXPUNGE"),
    // `DELETE` of another name, or without its `STATUS` just before.
    ("a1 DELETE \"Projets\"\r\n", "DELETE"),
    ("a1 DELETE \"Plus tard/2026-11-21\"\r\n", "DELETE"),
    ("a1 DELETE \"Plus tard/2026-11-20\"\r\n", "DELETE"),
    (
        "a1 STATUS \"Plus tard/2026-11-21\" (MESSAGES)\r\na2 DELETE \"Plus tard/2026-11-20\"\r\n",
        "DELETE",
    ),
    (
        "a1 STATUS \"Plus tard/2026-11-20\" (MESSAGES)\r\na2 NOOP\r\na3 DELETE \"Plus tard/2026-11-20\"\r\n",
        "DELETE",
    ),
    (
        "a1 STATUS \"Plus tard/2026-11-20\" (MESSAGES)\r\na2 delete \"Plus tard/2026-11-20\" x\r\n",
        "DELETE",
    ),
    // `CREATE` of another name.
    ("a1 CREATE \"Projets\"\r\n", "CREATE"),
    ("a1 create \"Plus tard/2026-13-03\"\r\n", "CREATE"),
    ("a1 CREATE \"Plus tard/demain\"\r\n", "CREATE"),
    ("a1 CREATE \"Plus tard\"\r\n", "CREATE"),
    ("a1 CREATE \"[Gmail]/Corbeille\"\r\n", "CREATE"),
    // A `MOVE` elsewhere, or not by UID.
    ("a1 UID MOVE 3 \"Projets\"\r\n", "UID MOVE"),
    ("a1 uid move 3 \"[Gmail]/Spam\"\r\n", "UID MOVE"),
    ("a1 UID MOVE 1:* \"[Gmail]/Corbeille\"\r\n", "UID MOVE"),
    ("a1 UID MOVE 3 INBOX\r\n", "UID MOVE"),
    ("a1 MOVE 3 \"INBOX\"\r\n", "MOVE"),
    // Gmail's way out of the Trash is INBOX or All Mail, never a label.
    (
        "a1 SELECT \"[Gmail]/Corbeille\"\r\na2 UID MOVE 3 \"Projets\"\r\n",
        "UID MOVE",
    ),
    (
        "a1 SELECT \"[Gmail]/Corbeille\"\r\na2 UID MOVE 3 \"[Gmail]/Messages envoy&AOk-s\"\r\n",
        "UID MOVE",
    ),
    // The move by copy is not Gmail's.
    ("a1 UID COPY 3 \"INBOX\"\r\n", "UID COPY"),
    ("a1 UID EXPUNGE 3\r\n", "UID EXPUNGE"),
    ("a1 RENAME \"a\" \"b\"\r\n", "RENAME"),
    ("a1 SUBSCRIBE \"a\"\r\n", "SUBSCRIBE"),
    ("a1 SELECT \"INBOX\" (QRESYNC (1 2))\r\n", "SELECT"),
    ("a1 SELECT INBOX\r\n", "SELECT"),
    // What the read-only guard refuses still is.
    ("a1 UID FETCH 1 BODY[]\r\n", "UID FETCH"),
];

const PLAIN_REFUSED: &[(&str, &str)] = &[
    // `\Deleted` where MOVE is offered.
    ("a1 UID STORE 3 +FLAGS (\\Deleted)\r\n", "UID STORE"),
    ("a1 UID COPY 3 \"Archives\"\r\n", "UID COPY"),
    ("a1 UID STORE 3 +X-GM-LABELS (\\Inbox)\r\n", "UID STORE"),
    // `DELETE` on a plain server, even of a day's folder of ours.
    (
        "a1 STATUS \"Plus tard/2026-11-20\" (MESSAGES)\r\na2 DELETE \"Plus tard/2026-11-20\"\r\n",
        "DELETE",
    ),
    ("a1 UID MOVE 3 \"Projets\"\r\n", "UID MOVE"),
    ("a1 UID MOVE 3 \"Junk\"\r\n", "UID MOVE"),
    ("a1 EXPUNGE\r\n", "EXPUNGE"),
    // To a folder only out of the Trash, and only to the folders listed.
    (
        "a1 SELECT \"INBOX\"\r\na2 UID MOVE 3 \"Projets\"\r\n",
        "UID MOVE",
    ),
    (
        "a1 SELECT \"Archives\"\r\na2 UID MOVE 3 \"Sent\"\r\n",
        "UID MOVE",
    ),
    (
        "a1 SELECT \"Trash\"\r\na2 UNSELECT\r\na3 UID MOVE 3 \"Projets\"\r\n",
        "UID MOVE",
    ),
    (
        "a1 SELECT \"Trash\"\r\na2 EXAMINE \"Sent\"\r\na3 UID MOVE 3 \"Projets\"\r\n",
        "UID MOVE",
    ),
    (
        "a1 SELECT \"Trash\"\r\na2 SELECT \"Sent\"\r\na3 UID MOVE 3 \"Projets\"\r\n",
        "UID MOVE",
    ),
    (
        "a1 SELECT \"Trash\"\r\na2 UID MOVE 3 \"Junk\"\r\n",
        "UID MOVE",
    ),
    (
        "a1 SELECT \"Trash\"\r\na2 UID MOVE 3 \"Drafts\"\r\n",
        "UID MOVE",
    ),
    (
        "a1 SELECT \"Trash\"\r\na2 UID MOVE 3 \"Inconnu\"\r\n",
        "UID MOVE",
    ),
    (
        "a1 SELECT \"Trash\"\r\na2 UID MOVE 1:* \"Projets\"\r\n",
        "UID MOVE",
    ),
    (
        "a1 SELECT \"Trash\"\r\na2 UID COPY 3 \"Projets\"\r\n",
        "UID COPY",
    ),
];

const PLAIN_WITHOUT_MOVE_REFUSED: &[(&str, &str)] = &[
    ("a1 UID EXPUNGE 3:5\r\n", "UID EXPUNGE"),
    (
        "a1 UID STORE 3:5 +FLAGS (\\Deleted)\r\na2 UID EXPUNGE 3:6\r\n",
        "UID EXPUNGE",
    ),
    (
        "a1 UID STORE 3:5 +FLAGS (\\Deleted)\r\na2 UID EXPUNGE 3:5 x\r\n",
        "UID EXPUNGE",
    ),
    ("a1 UID STORE 3:5 +FLAGS (\\Deleted)\r\na2 NOOP\r\n", "NOOP"),
    (
        "a1 UID STORE 3:5 +FLAGS (\\Deleted)\r\na2 EXPUNGE\r\n",
        "EXPUNGE",
    ),
    (
        "a1 UID STORE 3:5 +FLAGS (\\Deleted)\r\na2 CLOSE\r\n",
        "CLOSE",
    ),
    (
        "a1 UID STORE 3:5 +FLAGS (\\Deleted)\r\na2 UID EXPUNGE 3:5\r\na3 UID EXPUNGE 3:5\r\n",
        "UID EXPUNGE",
    ),
    ("a1 UID STORE 1:* +FLAGS (\\Deleted)\r\n", "UID STORE"),
    (
        "a1 UID STORE 3 (UNCHANGEDSINCE 5) +FLAGS (\\Deleted)\r\n",
        "UID STORE",
    ),
    ("a1 UID STORE 3 +FLAGS (\\Deleted \\Seen)\r\n", "UID STORE"),
    ("a1 UID STORE 3 -FLAGS (\\Deleted)\r\n", "UID STORE"),
    ("a1 UID MOVE 3 \"Archives\"\r\n", "UID MOVE"),
    ("a1 UID COPY 3 \"Projets\"\r\n", "UID COPY"),
    ("a1 UID COPY 1:* \"Archives\"\r\n", "UID COPY"),
    (
        "a1 SELECT \"INBOX\"\r\na2 UID COPY 3 \"Projets\"\r\n",
        "UID COPY",
    ),
    (
        "a1 SELECT \"Trash\"\r\na2 UID MOVE 3 \"Projets\"\r\n",
        "UID MOVE",
    ),
];

/// What a sent message's copy is, as `GestureSession::append_sent` writes
/// it (writing.md section 12): to Sent, `(\Seen)`, an optional date, one
/// literal, its bytes skipped, then the command's end.
const PLAIN_COPY_ALLOWED: &[&str] = &[
    "a1 APPEND \"Sent\" (\\Seen) {5}\r\nhello\r\n",
    "a1 append \"Sent\" (\\seen) {7}\r\nab\r\nc\r\n\r\na2 NOOP\r\n",
    "a1 APPEND \"Sent\" (\\Seen) \"27-Nov-2026 10:00:00 +0100\" {3}\r\nabc\r\n",
    "a1 APPEND \"Sent\" (\\Seen) \" 7-Nov-2026 09:05:00 -0500\" {3}\r\nabc\r\n",
    // The bytes are never read: a command's words in them are the message's.
    "a1 APPEND \"Sent\" (\\Seen) {12}\r\na2 EXPUNGE\r\n\r\na3 UID FETCH 1 FLAGS\r\n",
];

/// Every other APPEND, where the account appends its copies.
const PLAIN_COPY_REFUSED: &[(&str, &str)] = &[
    ("a1 APPEND \"INBOX\" (\\Seen) {5}\r\n", "APPEND"),
    ("a1 APPEND \"Drafts\" (\\Seen) {5}\r\n", "APPEND"),
    ("a1 APPEND \"Sent\" {5}\r\n", "APPEND"),
    ("a1 APPEND \"Sent\" () {5}\r\n", "APPEND"),
    ("a1 APPEND \"Sent\" (\\Seen \\Draft) {5}\r\n", "APPEND"),
    ("a1 APPEND \"Sent\" (\\Seen \\Deleted) {5}\r\n", "APPEND"),
    ("a1 APPEND \"Sent\" (\\Flagged) {5}\r\n", "APPEND"),
    ("a1 APPEND Sent (\\Seen) {5}\r\n", "APPEND"),
    ("a1 APPEND \"Sent\" (\\Seen) \"tomorrow\" {5}\r\n", "APPEND"),
    (
        "a1 APPEND \"Sent\" (\\Seen) \"27-Now-2026 10:00:00 +0100\" {5}\r\n",
        "APPEND",
    ),
    // Over the limit, empty, or not one synchronising literal.
    ("a1 APPEND \"Sent\" (\\Seen) {65}\r\n", "APPEND"),
    ("a1 APPEND \"Sent\" (\\Seen) {0}\r\n", "APPEND"),
    ("a1 APPEND \"Sent\" (\\Seen) {5+}\r\nhello\r\n", "APPEND"),
    ("a1 APPEND \"Sent\" (\\Seen) {05}\r\n", "APPEND"),
    ("a1 APPEND \"Sent\" (\\Seen) hello\r\n", "APPEND"),
    ("a1 APPEND \"Sent\" (\\Seen) {5} {5}\r\n", "APPEND"),
    // A second message (MULTIAPPEND), or anything after the first.
    (
        "a1 APPEND \"Sent\" (\\Seen) {5}\r\nhello (\\Seen) {5}\r\n",
        "APPEND",
    ),
    ("a1 APPEND \"Sent\" (\\Seen) {5}\r\nhello x\r\n", "APPEND"),
    // Sent is found, never made.
    ("a1 CREATE \"Sent\"\r\n", "CREATE"),
];

#[test]
fn a_gesture_guard_lets_a_sent_copy_through_where_the_account_appends_it() {
    passes(&plain_copying(), PLAIN_COPY_ALLOWED);
    refuses(&plain_copying(), PLAIN_COPY_REFUSED);
    let appends: Vec<(&str, &str)> = PLAIN_COPY_ALLOWED
        .iter()
        .map(|line| (*line, "APPEND"))
        .collect();
    // Where the account appends no copy, and on Gmail, which files its own.
    refuses(&plain(), &appends);
    refuses(&gmail(), &appends);
    // Allowed once the session says so, and taken back.
    let wire = Wire::default();
    let mut guard = gesture_guard(plain(), &wire);
    assert!(guard.sent(Some("Sent")));
    feed(&mut guard, PLAIN_COPY_ALLOWED[0].as_bytes(), false).unwrap();
    assert!(guard.sent(None));
    assert!(feed(&mut guard, PLAIN_COPY_ALLOWED[0].as_bytes(), false).is_err());
    let mut on_gmail = gesture_guard(gmail(), &Wire::default());
    assert!(!on_gmail.sent(Some("Sent")), "never on Gmail");
    assert!(!Guard::new(Wire::default()).sent(Some("Sent")));
    assert_eq!(wire.counts().sent.get("APPEND"), Some(&1));
}

/// A draft's version (writing.md section 12): to `\\Drafts`, with
/// `(\\Draft \\Seen)` in either order, an optional date, one literal.
const GMAIL_DRAFT_ALLOWED: &[&str] = &[
    "a1 APPEND \"[Gmail]/Brouillons\" (\\Draft \\Seen) {5}\r\nhello\r\n",
    "a1 APPEND \"[Gmail]/Brouillons\" (\\Seen \\Draft) {5}\r\nhello\r\n",
    "a1 APPEND \"[Gmail]/Brouillons\" (\\Draft \\Seen) \"27-Nov-2026 10:00:00 +0100\" {3}\r\nabc\r\n",
];

const GMAIL_DRAFT_REFUSED: &[(&str, &str)] = &[
    // Elsewhere: INBOX, Sent on Gmail, the Trash.
    ("a1 APPEND \"INBOX\" (\\Draft \\Seen) {5}\r\n", "APPEND"),
    (
        "a1 APPEND \"[Gmail]/Messages envoy&AOk-s\" (\\Seen) {5}\r\n",
        "APPEND",
    ),
    (
        "a1 APPEND \"[Gmail]/Corbeille\" (\\Draft \\Seen) {5}\r\n",
        "APPEND",
    ),
    // Without `\Draft`, with another flag, without flags.
    (
        "a1 APPEND \"[Gmail]/Brouillons\" (\\Seen) {5}\r\n",
        "APPEND",
    ),
    (
        "a1 APPEND \"[Gmail]/Brouillons\" (\\Draft) {5}\r\n",
        "APPEND",
    ),
    (
        "a1 APPEND \"[Gmail]/Brouillons\" (\\Draft \\Seen \\Flagged) {5}\r\n",
        "APPEND",
    ),
    ("a1 APPEND \"[Gmail]/Brouillons\" {5}\r\n", "APPEND"),
    // Two literals, over the limit.
    (
        "a1 APPEND \"[Gmail]/Brouillons\" (\\Draft \\Seen) {5}\r\nhello (\\Draft \\Seen) {5}\r\n",
        "APPEND",
    ),
    (
        "a1 APPEND \"[Gmail]/Brouillons\" (\\Draft \\Seen) {36700161}\r\n",
        "APPEND",
    ),
    // Never an expunge or a close of Drafts.
    ("a1 EXPUNGE\r\n", "EXPUNGE"),
    ("a1 CLOSE\r\n", "CLOSE"),
    ("a1 CREATE \"[Gmail]/Brouillons\"\r\n", "CREATE"),
];

#[test]
fn a_gesture_guard_lets_a_draft_through_to_drafts_only() {
    passes(&gmail(), GMAIL_DRAFT_ALLOWED);
    refuses(&gmail(), GMAIL_DRAFT_REFUSED);
    passes(
        &plain(),
        &["a1 APPEND \"Drafts\" (\\Draft \\Seen) {5}\r\nhello\r\n"],
    );
    refuses(
        &plain(),
        &[
            ("a1 APPEND \"Sent\" (\\Draft \\Seen) {5}\r\n", "APPEND"),
            ("a1 APPEND \"Drafts\" (\\Seen) {5}\r\n", "APPEND"),
        ],
    );
    // A star carried to the version kept (SYNC-13): added in Drafts only.
    passes(
        &gmail(),
        &["a0 SELECT \"[Gmail]/Brouillons\"\r\na1 UID STORE 5 +FLAGS (\\Flagged)\r\n"],
    );
    refuses(
        &gmail(),
        &[
            (
                "a0 SELECT \"INBOX\"\r\na1 UID STORE 5 +FLAGS (\\Flagged)\r\n",
                "UID STORE",
            ),
            (
                "a0 SELECT \"[Gmail]/Brouillons\"\r\na1 UID STORE 5 -FLAGS (\\Flagged)\r\n",
                "UID STORE",
            ),
        ],
    );
    // Where drafts stay here, no APPEND to Drafts at all.
    let here = Rules {
        drafts: None,
        ..plain()
    };
    refuses(
        &here,
        &[("a1 APPEND \"Drafts\" (\\Draft \\Seen) {5}\r\n", "APPEND")],
    );
}

fn passes(rules: &Rules, lines: &[&str]) {
    for one_by_one in [false, true] {
        for line in lines {
            let wire = Wire::default();
            let mut guard = gesture_guard(rules.clone(), &wire);
            let out = feed(&mut guard, line.as_bytes(), one_by_one);
            assert_eq!(
                out.as_deref(),
                Ok(line.as_bytes()),
                "{line:?} (one byte at a time: {one_by_one})"
            );
            assert!(wire.counts().refused.is_empty(), "{line:?}");
        }
    }
}

fn refuses(rules: &Rules, lines: &[(&str, &str)]) {
    for one_by_one in [false, true] {
        for (line, verb) in lines {
            let wire = Wire::default();
            let mut guard = gesture_guard(rules.clone(), &wire);
            let out = feed(&mut guard, line.as_bytes(), one_by_one);
            assert_eq!(
                out,
                Err((*verb).to_owned()),
                "{line:?} (one byte at a time: {one_by_one})"
            );
            assert_eq!(wire.counts().refused.get(*verb), Some(&1), "{line:?}");
            assert!(guard.write(b"a9 NOOP\r\n").is_err(), "{line:?}");
        }
    }
}

#[test]
fn a_gesture_guard_lets_through_what_gestures_send_byte_for_byte() {
    passes(&gmail(), GMAIL_ALLOWED);
    passes(&gmail(), ALLOWED);
    passes(&plain(), PLAIN_ALLOWED);
    passes(&plain_without_move(), PLAIN_WITHOUT_MOVE_ALLOWED);
    passes(&plain_without_move(), ALLOWED);
}

#[test]
fn a_gesture_guard_refuses_every_other_form() {
    refuses(&gmail(), GMAIL_REFUSED);
    refuses(&plain(), PLAIN_REFUSED);
    refuses(&plain_without_move(), PLAIN_WITHOUT_MOVE_REFUSED);
    // Each server's forms are refused on the others.
    let gmail_only: Vec<(&str, &str)> = GMAIL_ALLOWED[..]
        .iter()
        .filter(|l| l.contains("X-GM-LABELS") || l.contains("x-gm-labels") || l.contains("DELETE"))
        .map(|l| {
            (
                *l,
                if l.contains("DELETE") {
                    "DELETE"
                } else {
                    "UID STORE"
                },
            )
        })
        .collect();
    refuses(&plain(), &gmail_only);
    refuses(&plain_without_move(), &gmail_only);
    let by_copy: Vec<(&str, &str)> = PLAIN_WITHOUT_MOVE_ALLOWED[..3]
        .iter()
        .map(|l| {
            (
                *l,
                if l.contains("COPY") {
                    "UID COPY"
                } else {
                    "UID STORE"
                },
            )
        })
        .collect();
    refuses(&gmail(), &by_copy);
    refuses(&plain(), &by_copy);
}

#[test]
fn a_gesture_guard_refuses_every_change_before_its_rules() {
    for line in GMAIL_ALLOWED.iter().chain(PLAIN_WITHOUT_MOVE_ALLOWED) {
        let mut guard = Guard::gestures(Wire::default());
        assert!(
            feed(&mut guard, line.as_bytes(), false).is_err(),
            "{line:?}"
        );
    }
    // Reading needs none.
    for line in ALLOWED {
        let mut guard = Guard::gestures(Wire::default());
        assert_eq!(
            feed(&mut guard, line.as_bytes(), false).as_deref(),
            Ok(line.as_bytes())
        );
    }
    // A read-only guard takes no rules.
    assert!(!Guard::new(Wire::default()).set_rules(gmail()));
}

#[test]
fn the_read_only_guard_still_refuses_every_changing_form() {
    for line in GMAIL_ALLOWED
        .iter()
        .chain(PLAIN_ALLOWED)
        .chain(PLAIN_WITHOUT_MOVE_ALLOWED)
    {
        let wire = Wire::default();
        let mut guard = Guard::new(wire.clone());
        assert!(
            feed(&mut guard, line.as_bytes(), false).is_err(),
            "{line:?}"
        );
        assert_eq!(wire.counts().refused.values().sum::<u64>(), 1, "{line:?}");
    }
}

#[test]
fn a_gesture_guard_counts_its_changing_verbs() {
    let wire = Wire::default();
    let mut guard = gesture_guard(gmail(), &wire);
    let lines = "a1 SELECT \"INBOX\"\r\na2 UID STORE 3 +FLAGS (\\Seen)\r\n\
                 a3 UID STORE 3 -X-GM-LABELS (\\Inbox)\r\na4 UID MOVE 3 \"[Gmail]/Corbeille\"\r\n\
                 a5 CREATE \"Plus tard/2026-12-03\"\r\na6 UNSELECT\r\n";
    feed(&mut guard, lines.as_bytes(), false).unwrap();
    assert!(feed(&mut guard, b"a7 EXPUNGE\r\n", false).is_err());
    let counts = wire.counts();
    let sent: Vec<(&str, u64)> = counts.sent.iter().map(|(v, n)| (v.as_str(), *n)).collect();
    assert_eq!(
        sent,
        [
            ("CREATE", 1),
            ("SELECT", 1),
            ("UID MOVE", 1),
            ("UID STORE", 2),
            ("UNSELECT", 1)
        ]
    );
    assert_eq!(counts.refused.keys().collect::<Vec<_>>(), ["EXPUNGE"]);
}

/// Spam's two gestures (spam.md, section 7): into `\Junk` from All Mail,
/// INBOX or a folder; out of it only to INBOX, All Mail on Gmail, or where
/// a gesture took it from on a plain server. In Junk a `STORE` of `\Seen`
/// only (opening a spam marks it read), never a copy or an expunge, never
/// out of it elsewhere, never to a folder merely named "Spam".
#[test]
fn a_gesture_guard_moves_mail_to_and_from_junk_only() {
    passes(
        &gmail(),
        &[
            "a1 SELECT \"[Gmail]/Tous les messages\"\r\na2 UID MOVE 3,9 \"[Gmail]/Spam\"\r\n",
            "a1 SELECT \"[Gmail]/Spam\"\r\na2 UID MOVE 4 \"INBOX\"\r\n",
            "a1 SELECT \"[Gmail]/Spam\"\r\na2 UID MOVE 4 \"[Gmail]/Tous les messages\"\r\n",
            "a1 SELECT \"[Gmail]/Spam\"\r\na2 UID STORE 4 +FLAGS (\\Seen)\r\n",
            "a1 SELECT \"[Gmail]/Spam\"\r\na2 UID STORE 4 -FLAGS (\\Seen)\r\n",
        ],
    );
    passes(
        &plain(),
        &[
            "a1 SELECT \"INBOX\"\r\na2 UID MOVE 3 \"Junk\"\r\n",
            "a1 SELECT \"Projets\"\r\na2 UID MOVE 3 \"Junk\"\r\n",
            "a1 SELECT \"Junk\"\r\na2 UID MOVE 3 \"INBOX\"\r\n",
            "a1 SELECT \"Junk\"\r\na2 UID MOVE 3 \"Projets\"\r\n",
            "a1 SELECT \"Junk\"\r\na2 UID STORE 3 +FLAGS (\\Seen)\r\n",
        ],
    );
    let spam = "a1 SELECT \"[Gmail]/Spam\"\r\n";
    refuses(
        &gmail(),
        &[
            (
                &format!("{spam}a2 UID STORE 4 +X-GM-LABELS (\\Inbox)\r\n"),
                "UID STORE",
            ),
            (
                &format!("{spam}a2 UID STORE 4 +FLAGS (\\Seen \\Flagged)\r\n"),
                "UID STORE",
            ),
            (
                &format!("{spam}a2 UID STORE 4 +FLAGS (\\Deleted)\r\n"),
                "UID STORE",
            ),
            (&format!("{spam}a2 UID EXPUNGE 4\r\n"), "UID EXPUNGE"),
            (&format!("{spam}a2 CLOSE\r\n"), "CLOSE"),
            (
                &format!("{spam}a2 UID MOVE 4 \"[Gmail]/Corbeille\"\r\n"),
                "UID MOVE",
            ),
            (
                &format!("{spam}a2 UID MOVE 4 \"Plus tard/2026-11-20\"\r\n"),
                "UID MOVE",
            ),
            (
                "a1 SELECT \"[Gmail]/Corbeille\"\r\na2 UID MOVE 4 \"[Gmail]/Spam\"\r\n",
                "UID MOVE",
            ),
        ],
    );
    refuses(
        &plain(),
        &[
            ("a1 UID MOVE 3 \"Spam\"\r\n", "UID MOVE"),
            (
                "a1 SELECT \"Junk\"\r\na2 UID MOVE 3 \"Trash\"\r\n",
                "UID MOVE",
            ),
            (
                "a1 SELECT \"Junk\"\r\na2 UID STORE 3 +FLAGS ($Important)\r\n",
                "UID STORE",
            ),
        ],
    );
    refuses(
        &plain_without_move(),
        &[
            ("a1 UID COPY 3 \"Junk\"\r\n", "UID COPY"),
            (
                "a1 SELECT \"Junk\"\r\na2 UID COPY 3 \"INBOX\"\r\n",
                "UID COPY",
            ),
        ],
    );
}
