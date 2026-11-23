use owl_bench::{DovecotSetup, SPECIAL_USE, Sandbox, alive, fixture, fixture_messages};

use crate::raw::Raw;

#[test]
fn dovecot_takes_seeded_mail_and_the_phone_acts() {
    let sandbox = Sandbox::new();
    let dovecot = sandbox.dovecot();
    let uids = dovecot.seed_fixture("INBOX", "three");
    assert_eq!(uids, [1, 2, 3]);

    let mut raw = Raw::login(dovecot.addr());
    let capability = raw.command("c1", "CAPABILITY").join(" ");
    for wanted in [
        "CONDSTORE",
        "QRESYNC",
        "IDLE",
        "UIDPLUS",
        "MOVE",
        "SPECIAL-USE",
    ] {
        assert!(
            capability.split_whitespace().any(|c| c == wanted),
            "{wanted} missing: {capability}"
        );
    }
    let list = raw.command("c2", r#"LIST "" "*" RETURN (SPECIAL-USE)"#);
    for (name, used) in SPECIAL_USE {
        assert!(
            list.iter()
                .any(|l| l.contains(&format!("({used})")) && l.ends_with(name)),
            "{name} {used} missing: {list:?}"
        );
    }
    let select = raw.command("c3", "SELECT INBOX");
    assert!(select.contains(&"* 3 EXISTS".to_owned()), "{select:?}");
    assert!(select.last().unwrap().starts_with("c3 OK"), "{select:?}");
    let fetch = raw.command(
        "c4",
        "UID FETCH 1:* (FLAGS BODY.PEEK[HEADER.FIELDS (SUBJECT)])",
    );
    let joined = fetch.join("\n");
    for subject in ["Lunch on Friday?", "The minutes", "Your order has shipped"] {
        assert!(joined.contains(subject), "{subject} missing: {joined}");
    }

    // The phone flags the second, while the client is connected: the
    // client hears of it.
    dovecot.phone().flag("INBOX", 2, "\\Flagged");
    assert_eq!(
        dovecot.flags("INBOX", 2),
        Some(vec!["\\Flagged".to_owned()])
    );
    let noop = raw.command("c5", "NOOP");
    assert!(
        noop.iter()
            .any(|l| l.starts_with("* 2 FETCH") && l.contains("\\Flagged")),
        "{noop:?}"
    );
    // It moves the first and expunges the third.
    dovecot.phone().move_to("INBOX", 1, "Archive");
    dovecot.phone().expunge("INBOX", 3);
    assert_eq!(dovecot.uids("INBOX"), [2]);
    assert_eq!(dovecot.uids("Archive"), [1]);
    let noop = raw.command("c6", "NOOP");
    assert_eq!(
        noop.iter().filter(|l| l.ends_with(" EXPUNGE")).count(),
        2,
        "{noop:?}"
    );
    raw.command("c7", "LOGOUT");

    // Stopped, it leaves no process.
    let pids = dovecot.pids();
    assert!(pids.len() > 1, "the master runs others: {pids:?}");
    drop(dovecot);
    let still: Vec<u32> = pids.into_iter().filter(|pid| alive(*pid)).collect();
    assert!(still.is_empty(), "left running: {still:?}");
}

#[test]
fn qresync_hidden_is_absent_from_capability() {
    let sandbox = Sandbox::new();
    let dovecot = sandbox.dovecot_with(DovecotSetup {
        hide_qresync: true,
        ..DovecotSetup::default()
    });
    let mut raw = Raw::login(dovecot.addr());
    let capability = raw.command("c1", "CAPABILITY").join(" ");
    let words: Vec<&str> = capability.split_whitespace().collect();
    assert!(!words.contains(&"QRESYNC"), "{capability}");
    assert!(words.contains(&"CONDSTORE"), "{capability}");
    assert!(words.contains(&"MOVE"), "{capability}");
}

/// The plain servers: MOVE, UIDPLUS left out of the capabilities.
#[test]
fn move_or_uidplus_hidden_is_absent_from_capability() {
    let sandbox = Sandbox::new();
    for (setup, gone) in [
        (
            DovecotSetup {
                hide_move: true,
                ..DovecotSetup::default()
            },
            "MOVE",
        ),
        (
            DovecotSetup {
                hide_uidplus: true,
                ..DovecotSetup::default()
            },
            "UIDPLUS",
        ),
    ] {
        let dovecot = sandbox.dovecot_with(setup);
        let mut raw = Raw::login(dovecot.addr());
        let capability = raw.command("c1", "CAPABILITY").join(" ");
        let words: Vec<&str> = capability.split_whitespace().collect();
        assert!(!words.contains(&gone), "{capability}");
        for kept in [
            "IMAP4rev1",
            "CONDSTORE",
            "QRESYNC",
            "IDLE",
            "MOVE",
            "UIDPLUS",
        ] {
            if kept != gone {
                assert!(words.contains(&kept), "{kept}: {capability}");
            }
        }
        raw.command("o1", "LOGOUT");
    }
}

#[test]
fn a_fixture_folder_has_its_source() {
    let folder = fixture("three");
    let source = std::fs::read_to_string(folder.join("SOURCE")).unwrap();
    assert!(source.contains("No real mail"), "{source}");
    for message in fixture_messages("three") {
        let text = std::fs::read_to_string(&message).unwrap();
        for line in text.lines() {
            let header = line.split_once(':').map(|(name, _)| name);
            if !matches!(header, Some("From" | "To" | "Cc" | "Message-ID")) {
                continue;
            }
            for address in line.split(['<', '>', ' ', ',']).filter(|w| w.contains('@')) {
                let domain = address.rsplit('@').next().unwrap();
                assert!(
                    ["example.com", "example.org"].contains(&domain)
                        || domain.ends_with(".example"),
                    "{}: {address} is not ours",
                    message.display()
                );
            }
        }
    }
}

/// Two at once, each its own port, user and mail.
#[test]
fn two_dovecots_side_by_side() {
    let (a, b) = (Sandbox::new(), Sandbox::new());
    let (one, two) = (a.dovecot(), b.dovecot());
    assert_ne!(one.port(), two.port());
    one.seed_fixture("INBOX", "three");
    assert_eq!(two.uids("INBOX"), Vec::<u32>::new());
    let mut raw = Raw::login(two.addr());
    let select = raw.command("s1", "SELECT INBOX");
    assert!(select.contains(&"* 0 EXISTS".to_owned()), "{select:?}");
}
