//! Against the bench's Dovecot, through the fault proxy: a session reads
//! everything and changes nothing (copy.md section 3, the third wall); IDLE
//! hears new mail; a frozen or cut link is a retry, never a hang.

use std::time::{Duration, Instant};

use owl_bench::{Proxy, Sandbox};
use owl_imap::{Class, Idled, Item, Kind, Role, Wire, connect};

use crate::common::{PATIENCE, bench_credentials, server, snapshot};

/// The verbs a read-only session may send (copy.md section 3), and the end
/// of IDLE.
const READ_ONLY: [&str; 16] = [
    "CAPABILITY",
    "ID",
    "ENABLE",
    "AUTHENTICATE",
    "LOGIN",
    "LIST",
    "STATUS",
    "EXAMINE",
    "UNSELECT",
    "UID FETCH",
    "UID SEARCH",
    "NOOP",
    "IDLE",
    "DONE",
    "GETQUOTAROOT",
    "LOGOUT",
];

fn header_fields() -> Item {
    Item::HeaderFields(
        ["From", "To", "Subject", "Date", "Message-ID"]
            .map(String::from)
            .to_vec(),
    )
}

#[tokio::test]
async fn a_session_reads_everything_and_changes_nothing() {
    let sandbox = Sandbox::new();
    let dovecot = sandbox.dovecot();
    dovecot.seed_fixture("INBOX", "three");
    dovecot.seed_fixture("Archive", "three");
    dovecot.seed_fixture("Trash", "three");
    let flagged = dovecot.uids("INBOX")[1];
    dovecot.phone().flag("INBOX", flagged, "\\Flagged");
    let proxy = Proxy::start(dovecot.addr());

    let before = snapshot(&dovecot);
    let unseen = before
        .flags
        .values()
        .filter(|f| !f.iter().any(|f| f == "\\Seen"));
    assert!(unseen.count() >= 9, "{before:#?}");

    let wire = Wire::default();
    let mut session = connect(&server(proxy.addr()), &bench_credentials(), &wire)
        .await
        .unwrap();
    assert!(!session.is_gmail());
    session.id().await.unwrap();
    let mailboxes = session.list().await.unwrap();
    for role in [
        Role::Inbox,
        Role::Drafts,
        Role::Sent,
        Role::Archive,
        Role::Junk,
        Role::Trash,
    ] {
        assert!(
            mailboxes.iter().any(|m| m.role == Some(role)),
            "no {role:?} in {mailboxes:#?}"
        );
    }
    session.quota("INBOX").await.unwrap();

    let mut bodies = 0;
    for mailbox in mailboxes.iter().filter(|m| m.selectable) {
        let status = session.status(&mailbox.wire).await.unwrap();
        let examined = session.examine(&mailbox.wire).await.unwrap();
        assert_eq!(status.messages, Some(examined.exists), "{}", mailbox.name);
        assert_eq!(status.highest_modseq, examined.highest_modseq);
        assert_eq!(
            examined.highest_modseq,
            Some(before.modseqs[&mailbox.wire]),
            "{}",
            mailbox.name
        );
        let uids = session.uid_search("ALL").await.unwrap();
        assert_eq!(uids, dovecot.uids(&mailbox.wire), "{}", mailbox.name);
        if uids.is_empty() {
            session.unselect().await.unwrap();
            continue;
        }
        let items = [
            Item::Flags,
            Item::InternalDate,
            Item::Size,
            Item::ModSeq,
            header_fields(),
        ];
        let headers = session.uid_fetch("1:*", &items, None).await.unwrap();
        assert_eq!(headers.len(), uids.len());
        for h in &headers {
            let header = String::from_utf8_lossy(h.header.as_deref().unwrap());
            assert!(header.contains("Subject:"), "{header}");
            assert!(h.size.unwrap() > 0 && h.modseq.is_some() && h.internal_date.is_some());
        }
        let whole = session
            .uid_fetch("1:*", &[Item::Message, Item::Size], None)
            .await
            .unwrap();
        for m in &whole {
            assert_eq!(m.message.as_ref().unwrap().len(), m.size.unwrap() as usize);
            bodies += 1;
        }
        let since = examined.highest_modseq.unwrap();
        let changed = session
            .uid_fetch("1:*", &[Item::Flags], Some(since))
            .await
            .unwrap();
        assert!(changed.is_empty(), "{changed:#?}");
        session.unselect().await.unwrap();
    }
    assert_eq!(bodies, 9);

    session.examine("INBOX").await.unwrap();
    let idled = session
        .idle(Duration::from_millis(300), std::future::pending())
        .await
        .unwrap();
    assert_eq!(idled, Idled::TimedOut);
    assert!(!session.noop().await.unwrap().any());
    session.logout().await.unwrap();

    assert_eq!(
        snapshot(&dovecot),
        before,
        "a read-only session changed the server"
    );
    let counts = wire.counts();
    assert!(counts.refused.is_empty(), "{counts:?}");
    for verb in counts.sent.keys() {
        assert!(READ_ONLY.contains(&verb.as_str()), "{verb} was sent");
    }
    assert!(counts.received > 0);
}

#[tokio::test]
async fn idle_hears_new_mail() {
    let sandbox = Sandbox::new();
    let dovecot = sandbox.dovecot();
    dovecot.seed_fixture("INBOX", "three");
    let proxy = Proxy::start(dovecot.addr());
    let wire = Wire::default();
    let mut session = connect(&server(proxy.addr()), &bench_credentials(), &wire)
        .await
        .unwrap();
    session.examine("INBOX").await.unwrap();
    let idle = session.idle(PATIENCE, std::future::pending());
    let phone = async {
        // Once IDLE is on the wire, "the phone" delivers a message.
        while !wire.counts().sent.contains_key("IDLE") {
            tokio::time::sleep(Duration::from_millis(10)).await;
        }
        tokio::time::sleep(Duration::from_millis(100)).await;
        dovecot.seed_fixture("INBOX", "three");
    };
    let (idled, ()) = tokio::join!(idle, phone);
    let Idled::Changed(notices) = idled.unwrap() else {
        panic!("IDLE did not hear the new mail");
    };
    assert!(notices.exists.unwrap() >= 4, "{notices:?}");
    assert_eq!(wire.counts().sent.get("DONE"), Some(&1));
    // The session goes on after IDLE. IDLE may end on the first of the
    // three new messages; a search only sees what the session was told of,
    // and Dovecot tells of mail that came since at a command's end: a NOOP
    // first.
    session.noop().await.unwrap();
    let uids = session.uid_search("ALL").await.unwrap();
    assert_eq!(uids.len(), 6);
    session.logout().await.unwrap();
}

#[tokio::test]
async fn idle_stops_when_asked() {
    let sandbox = Sandbox::new();
    let dovecot = sandbox.dovecot();
    let proxy = Proxy::start(dovecot.addr());
    let mut session = connect(
        &server(proxy.addr()),
        &bench_credentials(),
        &Wire::default(),
    )
    .await
    .unwrap();
    session.examine("INBOX").await.unwrap();
    let stop = tokio::time::sleep(Duration::from_millis(100));
    let idled = session.idle(PATIENCE, stop).await.unwrap();
    assert_eq!(idled, Idled::Stopped);
    session.noop().await.unwrap();
}

#[tokio::test]
async fn a_frozen_link_is_found_dead_by_done() {
    let sandbox = Sandbox::new();
    let dovecot = sandbox.dovecot();
    let proxy = Proxy::start(dovecot.addr());
    let mut server = server(proxy.addr());
    server.timeouts.done = Duration::from_millis(500);
    let mut session = connect(&server, &bench_credentials(), &Wire::default())
        .await
        .unwrap();
    session.examine("INBOX").await.unwrap();
    // IDLE is answered, then the link freezes: its DONE is never answered.
    let freeze = async {
        tokio::time::sleep(Duration::from_millis(100)).await;
        proxy.freeze();
    };
    let start = Instant::now();
    let (idled, ()) = tokio::join!(
        session.idle(Duration::from_millis(300), std::future::pending()),
        freeze
    );
    let error = idled.unwrap_err();
    assert_eq!(error.kind(), &Kind::DeadLink);
    assert!(matches!(error.class(), Class::Retry { .. }));
    assert!(start.elapsed() < PATIENCE, "{:?}", start.elapsed());
    // Nothing more goes on a dead link.
    assert_eq!(session.noop().await.unwrap_err().kind(), &Kind::DeadLink);
    proxy.thaw();
}

#[tokio::test]
async fn a_cut_link_is_a_retry() {
    let sandbox = Sandbox::new();
    let dovecot = sandbox.dovecot();
    dovecot.seed_fixture("INBOX", "three");
    let proxy = Proxy::start(dovecot.addr());
    let mut session = connect(
        &server(proxy.addr()),
        &bench_credentials(),
        &Wire::default(),
    )
    .await
    .unwrap();
    session.examine("INBOX").await.unwrap();
    proxy.cut();
    let error = session
        .uid_fetch("1:*", &[Item::Message], None)
        .await
        .unwrap_err();
    assert!(
        matches!(error.kind(), Kind::Closed | Kind::Offline(_)),
        "{error:?}"
    );
    assert!(matches!(error.class(), Class::Retry { .. }), "{error:?}");
    // A new connection works: the server lost nothing.
    let mut again = connect(
        &server(proxy.addr()),
        &bench_credentials(),
        &Wire::default(),
    )
    .await
    .unwrap();
    assert_eq!(again.examine("INBOX").await.unwrap().exists, 3);
}

#[tokio::test]
async fn plaintext_goes_to_this_machine_only() {
    let error = owl_imap::Server::loopback("192.0.2.1:143".parse().unwrap()).unwrap_err();
    assert_eq!(error.kind(), &Kind::NotLoopback);
    assert_eq!(error.class(), Class::Bug);
}

#[tokio::test]
async fn tls_to_a_server_without_it_sends_nothing() {
    let sandbox = Sandbox::new();
    let dovecot = sandbox.dovecot();
    let mut server = owl_imap::Server::tls("127.0.0.1", dovecot.port());
    server.timeouts.connect = PATIENCE;
    let wire = Wire::default();
    let error = connect(&server, &bench_credentials(), &wire)
        .await
        .unwrap_err();
    assert!(
        matches!(error.kind(), Kind::Tls | Kind::Certificate),
        "{error:?}"
    );
    assert!(matches!(error.class(), Class::Retry { .. }), "{error:?}");
    assert!(wire.counts().sent.is_empty());
}
