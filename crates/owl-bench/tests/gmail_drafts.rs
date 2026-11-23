//! The Gmail layer's drafts over the bench's Dovecot (ticket 4 of Sprint
//! 7), shown by raw IMAP exchanges as spike 7 saw Gmail: an APPEND to
//! Drafts labelled `\Draft` and threaded by its references, the search by
//! Message-ID, an expunge in Drafts that leaves the draft, "the phone"
//! replacing a draft; each read back through Dovecot and the layer's
//! `FETCH`.

use std::time::{Duration, Instant};

use owl_bench::{APPENDLIMIT, Event, Gmail, Locale, Proxy, Sandbox};

use crate::gmail_layer::{by_uid, ok};
use crate::raw::Raw;

const DRAFTS: &str = "[Gmail]/Brouillons";

fn draft(subject: &str, message_id: &str, references: Option<&str>, body: &str) -> Vec<u8> {
    let threading = references
        .map(|r| format!("In-Reply-To: {r}\r\nReferences: {r}\r\n"))
        .unwrap_or_default();
    format!(
        "From: ada@example.com\r\nTo: bob@example.org\r\nSubject: {subject}\r\n\
         Message-ID: {message_id}\r\n{threading}MIME-Version: 1.0\r\n\
         Content-Type: text/plain; charset=utf-8\r\n\r\n{body}\r\n"
    )
    .into_bytes()
}

/// The UID an APPEND's answer gives, and that the answer is Gmail's.
fn appended(answer: &[String], tag: &str) -> u32 {
    ok(answer, tag);
    let last = answer.last().unwrap();
    let codes = last
        .split_once("[APPENDUID ")
        .and_then(|(_, rest)| rest.split_once(']'))
        .unwrap_or_else(|| panic!("no APPENDUID: {last}"));
    assert_eq!(codes.1, " (Success)", "Gmail's words: {last}");
    codes.0.split(' ').nth(1).unwrap().parse().unwrap()
}

/// What the layer's FETCH in All Mail gives the draft whose Gmail id is
/// `msgid`: its labels and its thread.
fn in_all_mail(raw: &mut Raw, msgid: u64) -> (String, String) {
    let all_mail = Locale::French.all_mail();
    ok(&raw.command("x1", &format!("EXAMINE \"{all_mail}\"")), "x1");
    let lines = raw.command(
        "x2",
        "UID FETCH 1:* (UID X-GM-MSGID X-GM-LABELS X-GM-THRID)",
    );
    ok(&lines, "x2");
    let ids = by_uid(&lines, "X-GM-MSGID");
    let (uid, _) = ids
        .iter()
        .find(|(_, id)| **id == msgid.to_string())
        .unwrap_or_else(|| panic!("no message {msgid} in All Mail: {lines:#?}"));
    (
        by_uid(&lines, "X-GM-LABELS")[uid].clone(),
        by_uid(&lines, "X-GM-THRID")[uid].clone(),
    )
}

/// Spike 7's cases A and B: a reply's versions in the original's thread; a
/// new message's second version, carrying `References` to the first, in
/// the first's thread; a version without `References` in a thread of its
/// own. Each `\Draft \Seen` in Dovecot's Drafts, `\Draft` in All Mail; the
/// capability Gmail announces for the size of an APPEND.
#[test]
fn an_appended_draft_is_labelled_and_threaded_by_its_references() {
    let sandbox = Sandbox::new();
    let dovecot = sandbox.gmail_dovecot();
    let original = dovecot.seed(
        "INBOX",
        &draft("Réunion", "<reunion@example.org>", None, "Jeudi ?"),
    );
    let proxy = Proxy::gmail(dovecot.addr(), Gmail::new(Locale::French));
    let mut raw = Raw::login(proxy.addr());
    let capability = raw.command("c1", "CAPABILITY").join(" ");
    assert!(
        capability.contains(&format!(" APPENDLIMIT={APPENDLIMIT}")),
        "{capability}"
    );

    let reply = raw.append(
        "a1",
        DRAFTS,
        "\\Draft \\Seen",
        &draft(
            "Re: Réunion",
            "<r1@example.com>",
            Some("<reunion@example.org>"),
            "Oui.",
        ),
    );
    let reply = appended(&reply, "a1");
    let v1 = appended(
        &raw.append(
            "a2",
            DRAFTS,
            "\\Draft \\Seen",
            &draft("Nouveau", "<v1@example.com>", None, "Un."),
        ),
        "a2",
    );
    let v2 = appended(
        &raw.append(
            "a3",
            DRAFTS,
            "\\Draft \\Seen",
            &draft(
                "Nouveau",
                "<v2@example.com>",
                Some("<v1@example.com>"),
                "Deux.",
            ),
        ),
        "a3",
    );
    let v3 = appended(
        &raw.append(
            "a4",
            DRAFTS,
            "\\Draft \\Seen",
            &draft("Nouveau", "<v3@example.com>", None, "Trois."),
        ),
        "a4",
    );
    assert_eq!(dovecot.uids("Drafts"), [reply, v1, v2, v3]);
    for uid in [reply, v1, v2, v3] {
        let mut flags = dovecot.flags("Drafts", uid).unwrap();
        flags.sort();
        assert_eq!(flags, ["\\Draft", "\\Seen"]);
    }

    let id = |uid| dovecot.msgid("Drafts", uid);
    let (labels, thread) = in_all_mail(&mut raw, id(reply));
    assert_eq!(labels, "(\"\\\\Draft\")");
    assert_eq!(thread, dovecot.msgid("INBOX", original).to_string());
    assert_eq!(in_all_mail(&mut raw, id(v1)).1, id(v1).to_string());
    assert_eq!(in_all_mail(&mut raw, id(v2)).1, id(v1).to_string());
    assert_eq!(in_all_mail(&mut raw, id(v3)).1, id(v3).to_string());
}

/// `X-GM-RAW "rfc822msgid:…"` finds a draft by its Message-ID, in Drafts
/// and in All Mail; anything else `X-GM-RAW` asks is refused in words.
#[test]
fn a_draft_is_found_by_its_message_id() {
    let sandbox = Sandbox::new();
    let dovecot = sandbox.gmail_dovecot();
    let proxy = Proxy::gmail(dovecot.addr(), Gmail::new(Locale::French));
    let mut raw = Raw::login(proxy.addr());
    let uid = appended(
        &raw.append(
            "a1",
            DRAFTS,
            "\\Draft \\Seen",
            &draft("Marqueur", "<m1@example.com>", None, "x"),
        ),
        "a1",
    );
    appended(
        &raw.append(
            "a2",
            DRAFTS,
            "\\Draft \\Seen",
            &draft("Autre", "<m2@example.com>", None, "y"),
        ),
        "a2",
    );
    ok(&raw.command("s1", &format!("SELECT \"{DRAFTS}\"")), "s1");
    let found = raw.command("q1", "UID SEARCH X-GM-RAW \"rfc822msgid:<m1@example.com>\"");
    ok(&found, "q1");
    assert_eq!(found[0], format!("* SEARCH {uid}"));
    let none = raw.command(
        "q2",
        "UID SEARCH X-GM-RAW \"rfc822msgid:<gone@example.com>\"",
    );
    ok(&none, "q2");
    assert_eq!(none[0], "* SEARCH");

    let all_mail = Locale::French.all_mail();
    ok(&raw.command("s2", &format!("EXAMINE \"{all_mail}\"")), "s2");
    let found = raw.command("q3", "UID SEARCH X-GM-RAW \"rfc822msgid:<m1@example.com>\"");
    ok(&found, "q3");
    let in_all: Vec<&str> = found[0].split_ascii_whitespace().skip(2).collect();
    assert_eq!(in_all.len(), 1, "{found:?}");

    let refused = raw.command("q4", "UID SEARCH X-GM-RAW \"has:attachment\"");
    assert_eq!(
        refused,
        ["q4 NO [CANNOT] The bench's Gmail layer searches X-GM-RAW \"rfc822msgid:<id>\" only"]
    );
}

/// Spike 7's naive replace: `\Deleted`, then `EXPUNGE`, `UID EXPUNGE` or
/// `CLOSE` in Drafts, all answered OK, and the draft still there, flagged
/// `\Deleted`; moved to the Trash, it keeps its `\Draft` label there.
#[test]
fn an_expunge_in_drafts_leaves_the_draft() {
    let sandbox = Sandbox::new();
    let dovecot = sandbox.gmail_dovecot();
    let proxy = Proxy::gmail(dovecot.addr(), Gmail::new(Locale::French));
    let mut raw = Raw::login(proxy.addr());
    let uid = appended(
        &raw.append(
            "a1",
            DRAFTS,
            "\\Draft \\Seen",
            &draft("Gardé", "<k1@example.com>", None, "x"),
        ),
        "a1",
    );
    ok(&raw.command("s1", &format!("SELECT \"{DRAFTS}\"")), "s1");
    ok(
        &raw.command("t1", &format!("UID STORE {uid} +FLAGS (\\Deleted)")),
        "t1",
    );
    assert_eq!(raw.command("e1", "EXPUNGE"), ["e1 OK Success"]);
    assert_eq!(
        raw.command("e2", &format!("UID EXPUNGE {uid}")),
        ["e2 OK Success"]
    );
    ok(&raw.command("e3", "CLOSE"), "e3");
    assert_eq!(dovecot.uids("Drafts"), [uid], "still there");
    assert!(
        dovecot
            .flags("Drafts", uid)
            .unwrap()
            .contains(&"\\Deleted".to_owned())
    );
    let commands: Vec<String> = proxy.commands().into_iter().map(|c| c.verb).collect();
    assert!(commands.contains(&"CLOSE".to_owned()), "{commands:?}");

    let msgid = dovecot.msgid("Drafts", uid);
    ok(&raw.command("s2", &format!("SELECT \"{DRAFTS}\"")), "s2");
    ok(
        &raw.command("m1", &format!("UID MOVE {uid} \"[Gmail]/Corbeille\"")),
        "m1",
    );
    ok(&raw.command("s3", "EXAMINE \"[Gmail]/Corbeille\""), "s3");
    let lines = raw.command("f1", "UID FETCH 1:* (UID X-GM-MSGID X-GM-LABELS)");
    ok(&lines, "f1");
    let ids = by_uid(&lines, "X-GM-MSGID");
    let (trashed, _) = ids
        .iter()
        .find(|(_, id)| **id == msgid.to_string())
        .unwrap();
    assert_eq!(by_uid(&lines, "X-GM-LABELS")[trashed], "(\"\\\\Draft\")");
}

/// "The phone" replaces a draft as Gmail's web page did: a new message, a
/// new `X-GM-MSGID`, the same `X-GM-THRID`, the old one gone.
#[test]
fn the_phone_replaces_a_draft_as_the_web_page_does() {
    let sandbox = Sandbox::new();
    let dovecot = sandbox.gmail_dovecot();
    let original = dovecot.seed(
        "INBOX",
        &draft("Réunion", "<reunion@example.org>", None, "?"),
    );
    let proxy = Proxy::gmail(dovecot.addr(), Gmail::new(Locale::French));
    let mut raw = Raw::login(proxy.addr());
    let ours = appended(
        &raw.append(
            "a1",
            DRAFTS,
            "\\Draft \\Seen",
            &draft(
                "Re: Réunion",
                "<ours@example.com>",
                Some("<reunion@example.org>"),
                "Oui",
            ),
        ),
        "a1",
    );
    let before = dovecot.msgid("Drafts", ours);

    let edited = draft(
        "Re: Réunion",
        "<web@example.com>",
        Some("<reunion@example.org>"),
        "Oui, jeudi.",
    );
    let theirs = proxy.gmail_layer().replace_draft(&dovecot, ours, &edited);
    assert_eq!(dovecot.uids("Drafts"), [theirs], "one draft, ours gone");
    let after = dovecot.msgid("Drafts", theirs);
    assert_ne!(after, before, "a new X-GM-MSGID");
    let (labels, thread) = in_all_mail(&mut raw, after);
    assert_eq!(labels, "(\"\\\\Draft\")");
    assert_eq!(
        thread,
        dovecot.msgid("INBOX", original).to_string(),
        "the same thread"
    );
    assert_eq!(
        proxy.gmail_layer().thread_of(after),
        proxy.gmail_layer().thread_of(before)
    );
}

/// A connection that keeps reading All Mail while another appends a reply
/// never sees the draft outside its thread: answers wait until it is set.
/// The same when the proxy cuts the APPEND's answer: the draft is threaded
/// still, and nobody's answers stay held.
#[test]
fn no_answer_tells_of_a_draft_before_its_thread() {
    let sandbox = Sandbox::new();
    let dovecot = sandbox.gmail_dovecot();
    let original = dovecot.seed(
        "INBOX",
        &draft("Réunion", "<reunion@example.org>", None, "?"),
    );
    let thread = dovecot.msgid("INBOX", original).to_string();
    let proxy = Proxy::gmail(dovecot.addr(), Gmail::new(Locale::French));
    let all_mail = Locale::French.all_mail();

    for (round, cut) in [(1, false), (2, true)] {
        let message = draft(
            "Re: Réunion",
            &format!("<w{round}@example.com>"),
            Some("<reunion@example.org>"),
            "Oui",
        );
        let (watching, go) = std::sync::mpsc::channel();
        std::thread::scope(|scope| {
            let watcher = scope.spawn(|| {
                let mut raw = Raw::login(proxy.addr());
                ok(&raw.command("w1", &format!("SELECT \"{all_mail}\"")), "w1");
                let deadline = Instant::now() + Duration::from_secs(10);
                loop {
                    ok(&raw.command("n1", "NOOP"), "n1");
                    let lines = raw.command("f1", "UID FETCH 1:* (UID X-GM-THRID)");
                    ok(&lines, "f1");
                    let threads = by_uid(&lines, "X-GM-THRID");
                    assert!(
                        threads.values().all(|t| *t == thread),
                        "a draft seen outside its thread: {lines:#?}"
                    );
                    let _ = watching.send(());
                    if threads.len() == 1 + round {
                        return;
                    }
                    assert!(Instant::now() < deadline, "the draft never showed");
                }
            });
            go.recv().expect("the watcher reads");
            let mut writer = Raw::login(proxy.addr());
            let tag = format!("a{round}");
            if cut {
                proxy.cut_after_answer("APPEND");
                writer.send(&format!(
                    "{tag} APPEND \"{DRAFTS}\" (\\Draft \\Seen) {{{}+}}",
                    message.len()
                ));
                writer.send_bytes(&message);
                writer.send("");
                writer.until_end();
            } else {
                appended(
                    &writer.append(&tag, DRAFTS, "\\Draft \\Seen", &message),
                    &tag,
                );
            }
            watcher
                .join()
                .expect("the watcher saw every draft in its thread");
        });
    }
    assert!(
        proxy
            .record()
            .iter()
            .any(|e| matches!(e, Event::CutAfterAnswer { command, .. } if command == "APPEND"))
    );
}
