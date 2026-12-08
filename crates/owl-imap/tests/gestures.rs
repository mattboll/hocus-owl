//! The gesture session (triage.md section 12): each allowed form sent and
//! its answers read, on Gmail's lines and the RFCs' (fixtures), and on the
//! bench's Dovecot; each refused form never reaching the server, by what
//! the fault proxy and a raw listener received, the session then done and
//! its error a bug (the account in `error`); the read-only session still
//! refusing every changing form.

use owl_bench::{Gmail, Locale, Proxy, Sandbox};
use owl_imap::{
    Class, Created, Deleted, Delta, Flag, GestureSession, Kind, Label, Owned, Role, Wire, connect,
    connect_gestures,
};

use crate::common::{Transcript, bench_credentials, server};

fn owned() -> Owned {
    Owned {
        later: vec!["Plus tard".to_owned(), "Later".to_owned()],
        archive: None,
        important: Some("Marqué important".to_owned()),
        created: vec![
            "Plus tard/2026-11-20".to_owned(),
            "Plus tard/2026-11-21".to_owned(),
        ],
    }
}

fn misuse(error: &owl_imap::Error) -> bool {
    matches!(error.kind(), Kind::Misuse(_)) && error.class() == Class::Bug
}

#[tokio::test]
async fn on_gmail_s_lines_every_gesture_goes_and_its_answers_are_read() {
    let transcript = Transcript::play("x-gm/gestures");
    let wire = Wire::default();
    let mut session = connect_gestures(
        &server(transcript.addr()),
        &bench_credentials(),
        &wire,
        &owned(),
    )
    .await
    .unwrap();
    assert!(session.read().is_gmail());
    assert_eq!(
        session.later_name("2026-12-03").as_deref(),
        Some("Plus tard/2026-12-03")
    );
    assert_eq!(session.later_name("demain"), None);

    // No store before a mailbox is selected read-write: nothing written.
    let early = session
        .uid_store(&[1], &Delta::AddFlags(vec![Flag::Seen]), None)
        .await
        .unwrap_err();
    assert!(misuse(&early), "{early}");

    let selected = session.select("[Gmail]/Tous les messages").await.unwrap();
    assert!(!selected.read_only);
    assert_eq!(selected.examined.exists, 2993);
    assert_eq!(selected.examined.highest_modseq, Some(41305));
    assert_eq!(selected.permanent_flags.as_ref().map(Vec::len), Some(8));

    let read = session
        .uid_store(
            &[3000, 2998, 2999],
            &Delta::AddFlags(vec![Flag::Seen]),
            None,
        )
        .await
        .unwrap();
    let uids: Vec<u32> = read.fetched.iter().map(|f| f.uid).collect();
    assert_eq!(uids, [2998, 2999, 3000]);
    assert_eq!(read.fetched[1].modseq, Some(41307));
    assert_eq!(
        read.fetched[1].flags.as_deref(),
        Some(&["\\Seen".to_owned(), "\\Flagged".to_owned()][..])
    );
    assert!(read.modified.is_empty());

    let archived = session
        .uid_store(
            &[2998],
            &Delta::RemoveLabels(vec![Label::Inbox]),
            Some(41306),
        )
        .await
        .unwrap();
    assert_eq!(
        archived.fetched[0].gm_labels.as_deref(),
        Some(&["\\Important".to_owned(), "Projets/Été".to_owned()][..])
    );
    assert_eq!(archived.fetched[0].modseq, Some(41309));

    let later = session
        .uid_store(
            &[2999, 3000],
            &Delta::AddLabels(vec![
                Label::Named("Plus tard/2026-12-03".to_owned()),
                Label::Named("Marqué important".to_owned()),
            ]),
            Some(41307),
        )
        .await
        .unwrap();
    assert_eq!(later.modified, [3000]);
    assert_eq!(later.fetched.len(), 1);
    assert_eq!(
        later.fetched[0].gm_labels.as_deref(),
        Some(
            &[
                "\\Inbox".to_owned(),
                "Plus tard/2026-12-03".to_owned(),
                "Marqué important".to_owned()
            ][..]
        )
    );

    // Gmail's documented answer, without a UID, is not one of ours.
    let unread = session
        .uid_store(&[3000], &Delta::RemoveFlags(vec![Flag::Seen]), None)
        .await
        .unwrap();
    assert_eq!(unread.fetched.len(), 1);
    assert_eq!(unread.fetched[0].flags.as_deref(), Some(&[][..]));
    assert_eq!(unread.unreadable, 0);

    // As Gmail answers a conditional store that failed: `[MODIFIED]` names
    // the sequence number its `FETCH` gives with the UID.
    let stale = session
        .uid_store(&[2999], &Delta::RemoveFlags(vec![Flag::Seen]), Some(41307))
        .await
        .unwrap();
    assert_eq!(stale.modified, [2999], "{stale:#?}");
    // Without that `FETCH`: every message of the store read again.
    let untold = session
        .uid_store(&[3000], &Delta::AddFlags(vec![Flag::Seen]), Some(41307))
        .await
        .unwrap();
    assert_eq!(untold.modified, [3000], "{untold:#?}");

    let trashed = session
        .uid_move(&[2998], "[Gmail]/Corbeille")
        .await
        .unwrap();
    let copied = trashed.copied.unwrap();
    assert_eq!((copied.uid_validity, copied.uids), (7, vec![(2998, 52)]));
    let back = session.uid_move(&[2999], "INBOX").await.unwrap();
    assert_eq!(back.copied.unwrap().uids, [(2999, 1211)]);

    // The move by copy, `$Important`, a label that is not past, one not
    // ours, one not Plus tard's: refused before anything is written.
    for error in [
        session.uid_copy(&[3000], "INBOX").await.unwrap_err(),
        session.uid_expunge(&[3000]).await.unwrap_err(),
        session
            .delete_later("Plus tard/2026-11-23", "2026-11-23")
            .await
            .unwrap_err(),
        session
            .delete_later("Plus tard/2026-11-19", "2026-11-23")
            .await
            .unwrap_err(),
        session
            .delete_later("Projets", "2026-11-23")
            .await
            .unwrap_err(),
        session
            .uid_store(&[], &Delta::AddFlags(vec![Flag::Seen]), None)
            .await
            .unwrap_err(),
    ] {
        assert!(misuse(&error), "{error}");
    }

    let made = session.create("Plus tard/2026-12-03").await.unwrap();
    assert_eq!(
        made,
        Created {
            wire: "Plus tard/2026-12-03".to_owned(),
            existed: false
        }
    );
    let mark = session.create("Marqué important").await.unwrap();
    assert_eq!(mark.wire, "Marqu&AOk- important");
    assert!(mark.existed);

    assert_eq!(
        session
            .delete_later("Plus tard/2026-11-20", "2026-11-23")
            .await
            .unwrap(),
        Deleted::Deleted
    );
    assert_eq!(
        session
            .delete_later("Plus tard/2026-11-21", "2026-11-23")
            .await
            .unwrap(),
        Deleted::NotEmpty
    );
    session.unselect().await.unwrap();
    session.logout().await.unwrap();
    transcript.finish();

    let counts = wire.counts();
    assert!(counts.refused.is_empty(), "{counts:?}");
    for (verb, n) in [
        ("SELECT", 1),
        ("UID STORE", 6),
        ("UID MOVE", 2),
        ("CREATE", 2),
        ("DELETE", 1),
        ("STATUS", 2),
    ] {
        assert_eq!(counts.sent.get(verb), Some(&n), "{verb}: {counts:?}");
    }
    assert!(!counts.sent.contains_key("EXPUNGE") && !counts.sent.contains_key("CLOSE"));
}

#[tokio::test]
async fn without_move_a_move_copies_then_expunges_exactly_its_uids() {
    let transcript = Transcript::play("plain/gestures-without-move");
    let wire = Wire::default();
    let owned = Owned {
        later: vec!["Plus tard".to_owned()],
        archive: Some("Archives".to_owned()),
        important: None,
        created: Vec::new(),
    };
    let mut session = connect_gestures(
        &server(transcript.addr()),
        &bench_credentials(),
        &wire,
        &owned,
    )
    .await
    .unwrap();
    assert!(!session.read().is_gmail());
    session.select("INBOX").await.unwrap();

    // Labels and `DELETE` are Gmail's, MOVE the server does not have.
    for error in [
        session
            .uid_store(&[3], &Delta::AddLabels(vec![Label::Inbox]), None)
            .await
            .unwrap_err(),
        session
            .delete_later("Plus tard/2026-11-20", "2026-11-23")
            .await
            .unwrap_err(),
        session.uid_move(&[3], "Archives").await.unwrap_err(),
    ] {
        assert!(misuse(&error), "{error}");
    }

    let archives = session.create("Archives").await.unwrap();
    assert_eq!(archives.wire, "Archives");
    let copied = session
        .uid_copy(&[7, 3, 4, 5], &archives.wire)
        .await
        .unwrap()
        .copied
        .unwrap();
    assert_eq!(copied.uid_validity, 1_795_000_001);
    assert_eq!(copied.uids, [(3, 1), (4, 2), (5, 3), (7, 4)]);
    session.uid_expunge(&[3, 4, 5, 7]).await.unwrap();

    let marked = session
        .uid_store(&[8], &Delta::AddFlags(vec![Flag::Important]), None)
        .await
        .unwrap();
    assert_eq!(
        marked.fetched[0].flags.as_deref(),
        Some(&["$Important".to_owned()][..])
    );

    // A `\Deleted` the server refuses is taken back, and nothing expunged.
    let later = session.later_name("2026-12-03").unwrap();
    session.uid_copy(&[8], &later).await.unwrap();
    let refused = session.uid_expunge(&[8]).await.unwrap_err();
    assert_eq!(refused.during(), "UID STORE");
    assert!(matches!(refused.kind(), Kind::Unavailable), "{refused}");

    session.unselect().await.unwrap();
    session.logout().await.unwrap();
    transcript.finish();
    let counts = wire.counts();
    assert!(counts.refused.is_empty(), "{counts:?}");
    assert_eq!(counts.sent.get("UID EXPUNGE"), Some(&1), "{counts:?}");
    assert_eq!(counts.sent.get("UID STORE"), Some(&4), "{counts:?}");
}

#[tokio::test]
async fn on_dovecot_the_allowed_forms_change_only_what_they_name() {
    let sandbox = Sandbox::new();
    let dovecot = sandbox.dovecot();
    let inbox = dovecot.seed_fixture("INBOX", "three");
    let proxy = Proxy::start(dovecot.addr());
    let wire = Wire::default();
    let mut session = connect_gestures(
        &server(proxy.addr()),
        &bench_credentials(),
        &wire,
        &Owned {
            later: vec!["Plus tard".to_owned()],
            ..Owned::default()
        },
    )
    .await
    .unwrap();
    let mailboxes = session.read().list().await.unwrap();
    let archive = mailboxes
        .iter()
        .find(|m| m.role == Some(Role::Archive))
        .unwrap()
        .wire
        .clone();

    let selected = session.select("INBOX").await.unwrap();
    assert!(!selected.read_only);
    assert!(selected.examined.highest_modseq.is_some());
    let read = session
        .uid_store(&inbox[..2], &Delta::AddFlags(vec![Flag::Seen]), None)
        .await
        .unwrap();
    assert_eq!(read.fetched.len(), 2, "{read:#?}");
    let first = read.fetched.iter().find(|f| f.uid == inbox[0]).unwrap();
    let modseq = first.modseq.unwrap();

    // The phone stars the first meanwhile: our conditional unread leaves
    // it alone, and says so.
    dovecot.phone().flag("INBOX", inbox[0], "\\Flagged");
    let unread = session
        .uid_store(
            &inbox[..1],
            &Delta::RemoveFlags(vec![Flag::Seen]),
            Some(modseq),
        )
        .await
        .unwrap();
    assert_eq!(unread.modified, [inbox[0]], "{unread:#?}");
    let flags = dovecot.flags("INBOX", inbox[0]).unwrap();
    assert!(
        flags.contains(&"\\Seen".to_owned()) && flags.contains(&"\\Flagged".to_owned()),
        "{flags:?}"
    );
    let important = session
        .uid_store(&inbox[2..], &Delta::AddFlags(vec![Flag::Important]), None)
        .await
        .unwrap();
    assert_eq!(important.fetched.len(), 1);

    let later = session.later_name("2026-12-03").unwrap();
    let made = session.create(&later).await.unwrap();
    assert!(!made.existed);
    assert!(session.create(&later).await.unwrap().existed);
    let moved = session.uid_move(&inbox[1..2], &made.wire).await.unwrap();
    assert_eq!(moved.copied.unwrap().uids.len(), 1);
    let moved = session.uid_move(&inbox[..1], &archive).await.unwrap();
    assert_eq!(moved.copied.unwrap().uids[0].0, inbox[0]);
    session.unselect().await.unwrap();
    session.logout().await.unwrap();

    assert_eq!(dovecot.uids("INBOX"), inbox[2..]);
    assert_eq!(dovecot.uids(&later).len(), 1);
    assert_eq!(dovecot.uids("Archive").len(), 1);
    let kept = dovecot.flags("INBOX", inbox[2]).unwrap();
    assert!(kept.contains(&"$Important".to_owned()), "{kept:?}");
    let verbs: Vec<String> = proxy.commands().into_iter().map(|c| c.verb).collect();
    for verb in &verbs {
        assert!(
            [
                "LOGIN",
                "CAPABILITY",
                "ENABLE",
                "LIST",
                "SELECT",
                "UID STORE",
                "CREATE",
                "UID MOVE",
                "UNSELECT",
                "LOGOUT"
            ]
            .contains(&verb.as_str()),
            "{verb} in {verbs:?}"
        );
    }
    assert!(wire.counts().refused.is_empty());
}

const COPY_ID: &str = "copy-1@example.com";
const COPY: &[u8] = b"Bcc: carol@example.net\r\nFrom: Ada <ada@example.com>\r\nTo: bob@example.org\r\nSubject: Compte rendu\r\nMessage-ID: <copy-1@example.com>\r\n\r\nLe point.\r\n";

/// A sent message's copy (writing.md section 12, opening.md section 3.5):
/// on a plain server whose account appends its own, one `APPEND` to Sent
/// with `(\Seen)`, found again by its Message-ID; refused by the server
/// before its literal, nothing of it written and the session going on;
/// every other form never written; never on Gmail.
#[tokio::test]
async fn on_dovecot_a_sent_copy_goes_to_sent_and_nothing_else_is_appended() {
    let sandbox = Sandbox::new();
    let dovecot = sandbox.dovecot();
    dovecot.seed_fixture("INBOX", "three");
    let proxy = Proxy::start(dovecot.addr());
    let before = dovecot.snapshot();
    let wire = Wire::default();
    let gestures = async || {
        connect_gestures(
            &server(proxy.addr()),
            &bench_credentials(),
            &wire,
            &Owned::default(),
        )
        .await
        .unwrap()
    };
    let mut session = gestures().await;
    let sent = session.sent().cloned().expect("Dovecot's \\Sent");
    assert_eq!(sent.name, "Sent");
    // Not before the account is known to append its own copies.
    assert!(misuse(&session.append_sent(COPY).await.unwrap_err()));
    let allowed = session.copies_to_sent().unwrap().cloned();
    assert_eq!(allowed.as_ref(), Some(&sent));

    // Refused before its literal: nothing of it went, the session goes on.
    proxy.answer_no("APPEND", "[OVERQUOTA] Quota exceeded", 1);
    let refused = session.append_sent(COPY).await.unwrap_err();
    assert_eq!(refused.kind(), &Kind::Limited, "{refused}");
    assert_eq!(
        session.said().as_deref(),
        Some("[OVERQUOTA] Quota exceeded")
    );
    session.read().noop().await.unwrap();
    assert!(dovecot.uids("Sent").is_empty());

    let appended = session.append_sent(COPY).await.unwrap();
    let (_, uid) = appended.uid.expect("Dovecot's APPENDUID");
    assert_eq!(dovecot.uids("Sent"), [uid]);
    assert_eq!(dovecot.message_id("Sent", uid), format!("<{COPY_ID}>"));
    let flags = dovecot.flags("Sent", uid).unwrap();
    assert!(flags.contains(&"\\Seen".to_owned()), "{flags:?}");
    assert_eq!(session.find_in_sent(COPY_ID).await.unwrap(), [uid]);
    assert!(
        session
            .find_in_sent("other-1@example.com")
            .await
            .unwrap()
            .is_empty()
    );
    assert!(misuse(
        &session.find_in_sent("a\" OR ALL").await.unwrap_err()
    ));
    // Taken back: the server files its own.
    session.no_copies_to_sent();
    assert!(misuse(&session.append_sent(COPY).await.unwrap_err()));
    session.logout().await.unwrap();

    // Every other APPEND, refused on a session that appends copies.
    for (form, verb) in [
        ("APPEND \"INBOX\" (\\Seen) {3}\r\nabc", "APPEND"),
        ("APPEND \"Drafts\" (\\Seen) {3}\r\nabc", "APPEND"),
        (
            "APPEND \"Sent\" (\\Seen) {3}\r\nabc (\\Seen) {3}\r\nxyz",
            "APPEND",
        ),
        ("APPEND \"Sent\" (\\Seen) {40000000}", "APPEND"),
        ("APPEND \"Sent\" (\\Seen \\Flagged) {3}\r\nabc", "APPEND"),
        ("CREATE \"Sent\"", "CREATE"),
    ] {
        let wire = Wire::default();
        let mut session = connect_gestures(
            &server(proxy.addr()),
            &bench_credentials(),
            &wire,
            &Owned::default(),
        )
        .await
        .unwrap();
        session.copies_to_sent().unwrap();
        let error = session.read().raw(form).await.unwrap_err();
        assert_eq!(
            error.kind(),
            &Kind::Refused {
                verb: verb.to_owned()
            },
            "{form}"
        );
        assert_eq!(error.class(), Class::Bug, "{form}");
    }
    // What reached the server: the two APPENDs of the copy, to Sent.
    let appends: Vec<String> = proxy
        .commands()
        .into_iter()
        .filter(|c| c.verb == "APPEND")
        .map(|c| c.line)
        .collect();
    assert_eq!(appends.len(), 2, "{appends:?}");
    for line in &appends {
        assert!(line.contains("APPEND \"Sent\" (\\Seen) {"), "{line}");
    }
    assert!(!proxy.commands().iter().any(|c| c.verb == "CREATE"));
    // Only Sent changed, by its one copy.
    let mut after = dovecot.snapshot();
    let mut expected = before;
    for snapshot in [&mut after, &mut expected] {
        snapshot.modseqs.remove("Sent");
        snapshot.flags.retain(|(mailbox, _), _| mailbox != "Sent");
    }
    assert_eq!(after, expected);
}

#[tokio::test]
async fn on_gmail_no_copy_is_ever_appended() {
    let sandbox = Sandbox::new();
    let dovecot = sandbox.gmail_dovecot();
    let proxy = Proxy::gmail(dovecot.addr(), Gmail::new(Locale::French));
    let wire = Wire::default();
    let mut session =
        connect_gestures(&server(proxy.addr()), &bench_credentials(), &wire, &owned())
            .await
            .unwrap();
    assert!(session.sent().is_none(), "Gmail files its own");
    assert!(misuse(&session.copies_to_sent().unwrap_err()));
    assert!(misuse(&session.append_sent(COPY).await.unwrap_err()));
    let error = session
        .read()
        .raw("APPEND \"[Gmail]/Messages envoy&AOk-s\" (\\Seen) {3}\r\nabc")
        .await
        .unwrap_err();
    assert_eq!(
        error.kind(),
        &Kind::Refused {
            verb: "APPEND".to_owned()
        }
    );
    assert!(!proxy.commands().iter().any(|c| c.verb == "APPEND"));
}

/// Refused on any server, in lowercase and around literals.
const REFUSED_EVERYWHERE: &[(&str, &str)] = &[
    ("EXPUNGE", "EXPUNGE"),
    ("expunge", "EXPUNGE"),
    ("CLOSE", "CLOSE"),
    ("close", "CLOSE"),
    ("UID STORE 1 FLAGS (\\Seen)", "UID STORE"),
    ("uid store 1 flags (\\seen)", "UID STORE"),
    ("STORE 1 +FLAGS (\\Seen)", "STORE"),
    ("UID STORE 1:* +FLAGS (\\Seen)", "UID STORE"),
    ("APPEND \"INBOX\" {3}\r\nabc", "APPEND"),
    ("append INBOX (\\Seen) {3}\r\nabc", "APPEND"),
    ("DELETE \"Projets\"", "DELETE"),
    ("delete \"Plus tard/2026-11-20\"", "DELETE"),
    ("CREATE \"Projets\"", "CREATE"),
    ("create {9}\r\nPlus tard", "CREATE"),
    ("uid move 1 {4}\r\nJunk", "UID MOVE"),
    ("MOVE 1 \"INBOX\"", "MOVE"),
    ("RENAME \"Trash\" \"x\"", "RENAME"),
    ("UID STORE 1 +FLAGS {6}\r\n\\Seen)", "UID STORE"),
    ("LIST \"\" {1}\r\n*\r\nA9 expunge", "EXPUNGE"),
];

const REFUSED_ON_GMAIL: &[(&str, &str)] = &[
    // Gmail's Spam is "[Gmail]/Spam"; a plain server's `\Junk` takes
    // "Signaler comme spam" (spam.md).
    ("UID MOVE 1 \"Junk\"", "UID MOVE"),
    ("UID STORE 1 +FLAGS (\\Deleted)", "UID STORE"),
    ("uid store 1 +flags (\\deleted)", "UID STORE"),
    ("UID STORE 1 +X-GM-LABELS (\\Trash)", "UID STORE"),
    ("UID COPY 1 \"INBOX\"", "UID COPY"),
    ("UID EXPUNGE 1", "UID EXPUNGE"),
    (
        "STATUS \"Plus tard/2026-11-19\" (MESSAGES)\r\nA9 DELETE \"Plus tard/2026-11-19\"",
        "DELETE",
    ),
];

const REFUSED_ON_A_PLAIN_SERVER: &[(&str, &str)] = &[
    // Where MOVE is offered, `\Deleted` is never ours.
    ("UID STORE 1 +FLAGS (\\Deleted)", "UID STORE"),
    ("UID STORE 1 +X-GM-LABELS (\\Inbox)", "UID STORE"),
    (
        "STATUS \"Plus tard/2026-11-20\" (MESSAGES)\r\nA9 DELETE \"Plus tard/2026-11-20\"",
        "DELETE",
    ),
];

/// Each form on a session of its own, through `proxy`: refused as a bug,
/// the session done; then nothing of it reached the server.
async fn never_written(
    proxy: &Proxy,
    owned: &Owned,
    mailbox: &str,
    forms: &[(&str, &str)],
    read_only: bool,
) {
    for (form, verb) in forms {
        let wire = Wire::default();
        let error = if read_only {
            let mut session = connect(&server(proxy.addr()), &bench_credentials(), &wire)
                .await
                .unwrap();
            session.examine(mailbox).await.unwrap();
            let error = session.raw(form).await.unwrap_err();
            assert!(session.noop().await.is_err(), "{form}: still sending");
            error
        } else {
            let mut session: GestureSession =
                connect_gestures(&server(proxy.addr()), &bench_credentials(), &wire, owned)
                    .await
                    .unwrap();
            session.select(mailbox).await.unwrap();
            let error = session.read().raw(form).await.unwrap_err();
            assert!(
                session.read().noop().await.is_err(),
                "{form}: still sending"
            );
            error
        };
        assert_eq!(
            error.kind(),
            &Kind::Refused {
                verb: (*verb).to_owned()
            },
            "{form}"
        );
        assert_eq!(error.class(), Class::Bug, "{form}");
        assert_eq!(wire.counts().refused.get(*verb), Some(&1), "{form}");
    }
    // What the proxy saw clients write: none of these verbs, ever.
    let mut never: Vec<&str> = forms.iter().map(|(_, verb)| *verb).collect();
    never.extend([
        "EXPUNGE",
        "CLOSE",
        "STORE",
        "UID STORE",
        "APPEND",
        "DELETE",
        "CREATE",
        "UID MOVE",
        "MOVE",
        "RENAME",
        "UID COPY",
        "UID EXPUNGE",
    ]);
    for command in proxy.commands() {
        assert!(
            !never.contains(&command.verb.as_str()),
            "{:?} reached the server",
            command.line
        );
    }
}

#[tokio::test]
async fn on_a_plain_server_no_refused_form_reaches_it() {
    let sandbox = Sandbox::new();
    let dovecot = sandbox.dovecot();
    dovecot.seed_fixture("INBOX", "three");
    let proxy = Proxy::start(dovecot.addr());
    let before = dovecot.snapshot();
    let owned = Owned {
        later: vec!["Plus tard".to_owned()],
        created: vec!["Plus tard/2026-11-20".to_owned()],
        ..Owned::default()
    };
    never_written(&proxy, &owned, "INBOX", REFUSED_EVERYWHERE, false).await;
    never_written(&proxy, &owned, "INBOX", REFUSED_ON_A_PLAIN_SERVER, false).await;
    assert_eq!(dovecot.snapshot(), before, "the server changed");
}

#[tokio::test]
async fn on_gmail_no_refused_form_reaches_it() {
    let sandbox = Sandbox::new();
    let dovecot = sandbox.gmail_dovecot();
    dovecot.seed_fixture("INBOX", "three");
    let proxy = Proxy::gmail(dovecot.addr(), Gmail::new(Locale::French));
    let before = dovecot.snapshot();
    // The Gmail layer's All Mail, by its role.
    let wire = Wire::default();
    let mut session = connect(&server(proxy.addr()), &bench_credentials(), &wire)
        .await
        .unwrap();
    assert!(session.is_gmail());
    let all = session
        .list()
        .await
        .unwrap()
        .into_iter()
        .find(|m| m.role == Some(Role::All))
        .unwrap()
        .wire;
    session.logout().await.unwrap();

    never_written(&proxy, &owned(), &all, REFUSED_EVERYWHERE, false).await;
    never_written(&proxy, &owned(), &all, REFUSED_ON_GMAIL, false).await;
    assert_eq!(dovecot.snapshot(), before, "the server changed");
}

#[tokio::test]
async fn the_read_only_session_still_refuses_every_changing_form() {
    let sandbox = Sandbox::new();
    let dovecot = sandbox.dovecot();
    dovecot.seed_fixture("INBOX", "three");
    let proxy = Proxy::start(dovecot.addr());
    let before = dovecot.snapshot();
    // What a gesture session may send, refused all the same.
    let gestures: &[(&str, &str)] = &[
        ("SELECT \"INBOX\"", "SELECT"),
        ("UID STORE 1 +FLAGS (\\Seen)", "UID STORE"),
        ("UID STORE 1 -FLAGS (\\Seen)", "UID STORE"),
        ("UID MOVE 1 \"Archive\"", "UID MOVE"),
        ("UID COPY 1 \"Archive\"", "UID COPY"),
        ("CREATE \"Plus tard/2026-12-03\"", "CREATE"),
        (
            "UID STORE 1 +FLAGS (\\Deleted)\r\nA9 UID EXPUNGE 1",
            "UID STORE",
        ),
    ];
    never_written(&proxy, &Owned::default(), "INBOX", gestures, true).await;
    never_written(&proxy, &Owned::default(), "INBOX", REFUSED_EVERYWHERE, true).await;
    assert_eq!(dovecot.snapshot(), before, "the server changed");
}
