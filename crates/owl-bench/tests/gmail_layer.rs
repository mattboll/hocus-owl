//! The proxy's Gmail layer over the bench's Dovecot, shown by raw IMAP
//! exchanges (ticket 2 of Sprint 3): what a Gmail client sees, and what
//! Dovecot does behind it.

use std::collections::BTreeMap;
use std::time::Duration;

use owl_bench::{
    ALL_MAIL, Event, Gmail, LIMITED, Locale, Proxy, Refusal, Sandbox, Tokens, XOAUTH2_CHALLENGE,
    XOAUTH2_REFUSED, base64_decode, base64_encode,
};

use crate::raw::Raw;

/// The value that follows `item` in a FETCH line: a number, or a
/// parenthesised list without nesting.
pub(crate) fn item(line: &str, item: &str) -> Option<String> {
    let start = line.find(&format!("{item} "))? + item.len() + 1;
    let rest = &line[start..];
    let end = if rest.starts_with('(') {
        rest.find(')')? + 1
    } else {
        rest.find([' ', ')']).unwrap_or(rest.len())
    };
    Some(rest[..end].to_owned())
}

/// Each FETCH line's UID and `name`'s value.
pub(crate) fn by_uid(lines: &[String], name: &str) -> BTreeMap<u32, String> {
    lines
        .iter()
        .filter(|l| l.starts_with("* ") && l.contains(" FETCH ("))
        .map(|l| {
            let uid = item(l, "UID").and_then(|u| u.parse().ok()).expect(l);
            (
                uid,
                item(l, name).unwrap_or_else(|| panic!("no {name}: {l}")),
            )
        })
        .collect()
}

pub(crate) fn ok(lines: &[String], tag: &str) {
    let last = lines.last().expect("an answer");
    assert!(last.starts_with(&format!("{tag} OK")), "{lines:#?}");
}

/// SYNC-02, SYNC-10: one id a message, in INBOX and in All Mail, before and
/// after a UIDVALIDITY change.
#[test]
fn a_message_keeps_one_msgid_everywhere_and_across_uidvalidity() {
    let sandbox = Sandbox::new();
    let dovecot = sandbox.gmail_dovecot();
    let uids = dovecot.seed_fixture("INBOX", "three");
    let proxy = Proxy::gmail(dovecot.addr(), Gmail::new(Locale::French));
    let all_mail = Locale::French.all_mail();

    let ids = |raw: &mut Raw| {
        let examine = raw.command("e1", "EXAMINE INBOX");
        ok(&examine, "e1");
        let inbox = raw.command("f1", "UID FETCH 1:* (UID X-GM-MSGID)");
        ok(&inbox, "f1");
        let examine = raw.command("e2", &format!("EXAMINE \"{all_mail}\""));
        ok(&examine, "e2");
        let all = raw.command("f2", "UID FETCH 1:* (UID X-GM-MSGID X-GM-LABELS)");
        ok(&all, "f2");
        (
            by_uid(&inbox, "X-GM-MSGID"),
            by_uid(&all, "X-GM-MSGID"),
            by_uid(&all, "X-GM-LABELS"),
        )
    };

    let mut raw = Raw::login(proxy.addr());
    let (inbox, all, labels) = ids(&mut raw);
    assert_eq!(inbox.len(), 3, "{inbox:?}");
    for uid in &uids {
        assert_eq!(
            inbox[uid],
            dovecot.msgid("INBOX", *uid).to_string(),
            "the bench's own id"
        );
    }
    let mut inbox_ids: Vec<&String> = inbox.values().collect();
    let mut all_ids: Vec<&String> = all.values().collect();
    inbox_ids.sort();
    all_ids.sort();
    assert_eq!(inbox_ids, all_ids, "the same messages, the same ids");
    assert!(labels.values().all(|l| l == r#"("\\Inbox")"#), "{labels:?}");
    raw.command("o1", "LOGOUT");

    let validity = dovecot.uid_validity("INBOX");
    dovecot.phone().bump_uid_validity("INBOX");
    assert_ne!(dovecot.uid_validity("INBOX"), validity);
    let mut raw = Raw::login(proxy.addr());
    let (inbox_after, all_after, _) = ids(&mut raw);
    let sorted = |m: &BTreeMap<u32, String>| {
        let mut v: Vec<String> = m.values().cloned().collect();
        v.sort();
        v
    };
    assert_eq!(sorted(&inbox_after), sorted(&inbox));
    assert_eq!(sorted(&all_after), sorted(&all));
}

/// SYNC-32, SYNC-85: a label "the phone" sets moves the MODSEQ and shows in
/// X-GM-LABELS, not in FLAGS; a thread the test sets shows in X-GM-THRID.
#[test]
fn a_keyword_the_phone_sets_is_a_label_with_a_higher_modseq() {
    let sandbox = Sandbox::new();
    let dovecot = sandbox.gmail_dovecot();
    dovecot.seed_fixture("INBOX", "three");
    let proxy = Proxy::gmail(dovecot.addr(), Gmail::new(Locale::French));
    let mut raw = Raw::login(proxy.addr());
    ok(&raw.command("c1", "ENABLE CONDSTORE"), "c1");
    let all_mail = Locale::French.all_mail();
    ok(&raw.command("e1", &format!("EXAMINE \"{all_mail}\"")), "e1");

    let fetch = "UID FETCH 1:* (UID FLAGS MODSEQ X-GM-LABELS X-GM-MSGID X-GM-THRID)";
    let before = raw.command("f1", fetch);
    ok(&before, "f1");
    let modseq = by_uid(&before, "MODSEQ");
    let ids = by_uid(&before, "X-GM-MSGID");
    let threads = by_uid(&before, "X-GM-THRID");
    assert_eq!(ids, threads, "each message its own conversation");

    // The first of INBOX, whatever its UID in All Mail.
    let first = dovecot.msgid("INBOX", 1).to_string();
    let uid = *ids.iter().find(|(_, id)| **id == first).unwrap().0;
    dovecot.phone().flag("INBOX", 1, "Projets/&AMk-t&AOk-");
    dovecot.phone().flag("INBOX", 1, "a/b/c");
    let second = dovecot.msgid("INBOX", 2);
    proxy
        .gmail_layer()
        .thread(second, first.parse().expect("a number"));

    // As a client hears of changes: a virtual mailbox reads its mailboxes'
    // changes when synced. What NOOP tells has no keyword in FLAGS either.
    let noop = raw.command("n1", "NOOP");
    ok(&noop, "n1");
    assert!(noop.iter().any(|l| l.contains(" FETCH (")), "{noop:#?}");
    assert!(!noop.iter().any(|l| l.contains("Projets")), "{noop:#?}");
    let after = raw.command("f2", fetch);
    ok(&after, "f2");
    let labels = by_uid(&after, "X-GM-LABELS");
    assert_eq!(
        labels[&uid], r#"("\\Inbox" "Projets/&AMk-t&AOk-" "a/b/c")"#,
        "{after:#?}"
    );
    let flags = by_uid(&after, "FLAGS");
    assert!(!flags[&uid].contains("Projets"), "{after:#?}");
    let new_modseq = by_uid(&after, "MODSEQ");
    let number = |m: &str| -> u64 { m.trim_matches(['(', ')']).parse().unwrap() };
    assert!(
        number(&new_modseq[&uid]) > number(&modseq[&uid]),
        "{modseq:?} then {new_modseq:?}"
    );
    let second_uid = *ids
        .iter()
        .find(|(_, id)| **id == second.to_string())
        .unwrap()
        .0;
    assert_eq!(by_uid(&after, "X-GM-THRID")[&second_uid], first);

    // From INBOX, Gmail leaves `\Inbox` out (spike 6).
    ok(&raw.command("e2", "EXAMINE INBOX"), "e2");
    let inbox = raw.command("f3", "UID FETCH 1 (X-GM-LABELS)");
    ok(&inbox, "f3");
    assert!(
        inbox[0].ends_with(r#"X-GM-LABELS ("Projets/&AMk-t&AOk-" "a/b/c"))"#),
        "{inbox:#?}"
    );
}

/// SYNC-80, SYNC-30: special mailboxes by their localised names, their
/// flags kept, Dovecot's mailbox behind; All Mail hidden on demand.
#[test]
fn list_shows_localised_names_that_commands_reach() {
    let sandbox = Sandbox::new();
    let dovecot = sandbox.gmail_dovecot();
    dovecot.seed_fixture("INBOX", "three");
    let proxy = Proxy::gmail(dovecot.addr(), Gmail::new(Locale::French));
    let mut raw = Raw::login(proxy.addr());

    let list = raw.command("l1", r#"LIST "" "*" RETURN (SPECIAL-USE)"#);
    ok(&list, "l1");
    for wanted in [
        r#"(\All) "/" "[Gmail]/Tous les messages""#,
        r#"(\Drafts) "/" "[Gmail]/Brouillons""#,
        r#"(\Sent) "/" "[Gmail]/Messages envoy&AOk-s""#,
        r#"(\Junk) "/" "[Gmail]/Spam""#,
        r#"(\Trash) "/" "[Gmail]/Corbeille""#,
    ] {
        assert!(
            list.iter().any(|l| l.ends_with(wanted)),
            "{wanted} missing: {list:#?}"
        );
    }
    assert!(!list.iter().any(|l| l.contains(ALL_MAIL)), "{list:#?}");

    let examine = raw.command("e1", r#"EXAMINE "[Gmail]/Tous les messages""#);
    ok(&examine, "e1");
    assert!(examine.contains(&"* 3 EXISTS".to_owned()), "{examine:#?}");
    let status = raw.command("s1", r#"STATUS "[Gmail]/Corbeille" (MESSAGES)"#);
    assert_eq!(status[0], r#"* STATUS "[Gmail]/Corbeille" (MESSAGES 0)"#);

    proxy.gmail_layer().hide_all_mail(true);
    let list = raw.command(
        "l2",
        r#"LIST "" "*" RETURN (SPECIAL-USE STATUS (MESSAGES))"#,
    );
    ok(&list, "l2");
    assert!(
        !list.iter().any(|l| l.contains("Tous les messages")),
        "{list:#?}"
    );
    assert!(list.iter().any(|l| l.contains("Corbeille")), "{list:#?}");
    let examine = raw.command("e2", r#"EXAMINE "[Gmail]/Tous les messages""#);
    assert!(examine.last().unwrap().starts_with("e2 NO"), "{examine:#?}");
}

/// Gmail offers UTF8=ACCEPT after login; once enabled, names travel in
/// UTF-8 and the modified UTF-7 one is no mailbox's (seen on the test
/// account).
#[test]
fn with_utf8_accept_names_travel_in_utf8() {
    let sandbox = Sandbox::new();
    let dovecot = sandbox.gmail_dovecot();
    let proxy = Proxy::gmail(dovecot.addr(), Gmail::new(Locale::French));
    let mut raw = Raw::login(proxy.addr());
    let capability = raw.command("c1", "CAPABILITY").join(" ");
    assert!(
        capability.split_whitespace().any(|c| c == "UTF8=ACCEPT"),
        "{capability}"
    );
    let enabled = raw.command("e1", "ENABLE UTF8=ACCEPT CONDSTORE QRESYNC");
    ok(&enabled, "e1");
    let words: Vec<&str> = enabled[0].split_whitespace().collect();
    assert_eq!(words[..2], ["*", "ENABLED"], "{enabled:#?}");
    assert!(words.contains(&"UTF8=ACCEPT") && words.contains(&"CONDSTORE"));

    let list = raw.command("l1", r#"LIST "" "*" RETURN (SPECIAL-USE)"#);
    ok(&list, "l1");
    assert!(
        list.iter()
            .any(|l| l.ends_with(r#"(\Sent) "/" "[Gmail]/Messages envoyés""#)),
        "{list:#?}"
    );
    let status = raw.command("s1", r#"STATUS "[Gmail]/Messages envoyés" (MESSAGES)"#);
    assert_eq!(
        status[0],
        r#"* STATUS "[Gmail]/Messages envoyés" (MESSAGES 0)"#
    );
    let status = raw.command("s2", r#"STATUS "[Gmail]/Messages envoy&AOk-s" (MESSAGES)"#);
    assert!(status.last().unwrap().starts_with("s2 NO"), "{status:#?}");
}

#[test]
fn german_names_and_gmail_s_capabilities() {
    let sandbox = Sandbox::new();
    let dovecot = sandbox.gmail_dovecot();
    let proxy = Proxy::gmail(dovecot.addr(), Gmail::new(Locale::German));
    let mut raw = Raw::connect(proxy.addr());
    let greeting = raw.line();
    assert!(greeting.contains("X-GM-EXT-1"), "{greeting}");
    assert!(greeting.contains("AUTH=XOAUTH2"), "{greeting}");
    let mut raw = Raw::login(proxy.addr());
    let capability = raw.command("c1", "CAPABILITY").join(" ");
    let words: Vec<&str> = capability.split_whitespace().collect();
    assert!(words.contains(&"X-GM-EXT-1"), "{capability}");
    assert!(words.contains(&"CONDSTORE"), "{capability}");
    assert!(!words.contains(&"QRESYNC"), "{capability}");
    assert!(words.contains(&"UTF8=ACCEPT"), "{capability}");

    let list = raw.command("l1", r#"LIST "" "*" RETURN (SPECIAL-USE)"#);
    for wanted in [
        r#"(\All) "/" "[Google Mail]/Alle Nachrichten""#,
        r#"(\Drafts) "/" "[Google Mail]/Entw&APw-rfe""#,
    ] {
        assert!(
            list.iter().any(|l| l.ends_with(wanted)),
            "{wanted} missing: {list:#?}"
        );
    }
    ok(
        &raw.command("e1", r#"EXAMINE "[Google Mail]/Entw&APw-rfe""#),
        "e1",
    );
}

/// XOAUTH2, with and without an initial response; refused as Gmail
/// refuses: the JSON challenge, an empty answer, then NO.
#[test]
fn xoauth2_accepted_and_refused() {
    let sandbox = Sandbox::new();
    let dovecot = sandbox.gmail_dovecot();
    let tokens = Tokens::default();
    let token = tokens.issue("_Ada.Lovelace@gmail.com", Duration::from_secs(3600));
    let expired = tokens.issue("_Ada.Lovelace@gmail.com", Duration::ZERO);
    let proxy = Proxy::gmail(dovecot.addr(), Gmail::new(Locale::French).tokens(&tokens));
    let sasl = |user: &str, token: &str| {
        base64_encode(format!("user={user}\x01auth=Bearer {token}\x01\x01").as_bytes())
    };

    // The dots rule: Gmail takes the address without them.
    let mut raw = Raw::connect(proxy.addr());
    raw.line();
    let accepted = raw.command(
        "a1",
        &format!(
            "AUTHENTICATE XOAUTH2 {}",
            sasl("_adalovelace@gmail.com", &token)
        ),
    );
    ok(&accepted, "a1");
    ok(&raw.command("a2", "EXAMINE INBOX"), "a2");

    let mut raw = Raw::connect(proxy.addr());
    raw.line();
    raw.send("b1 AUTHENTICATE XOAUTH2");
    assert_eq!(raw.line(), "+", "an empty continuation");
    raw.send(&sasl("_Ada.Lovelace@gmail.com", &token));
    assert!(raw.line().starts_with("b1 OK"));

    for refused in [
        sasl("_Ada.Lovelace@gmail.com", "ya29.not-ours"),
        sasl("_Ada.Lovelace@gmail.com", &expired),
        sasl("_bruno@gmail.com", &token),
        "not base64".replace(' ', "!"),
    ] {
        let mut raw = Raw::connect(proxy.addr());
        raw.line();
        raw.send(&format!("c1 AUTHENTICATE XOAUTH2 {refused}"));
        let challenge = raw.line();
        let json = challenge
            .strip_prefix("+ ")
            .and_then(base64_decode)
            .unwrap_or_else(|| panic!("{challenge}"));
        assert_eq!(json, XOAUTH2_CHALLENGE.as_bytes());
        raw.send("");
        assert_eq!(raw.line(), format!("c1 NO {XOAUTH2_REFUSED}"));
        // Still a connection, not signed in.
        let examine = raw.command("c2", "EXAMINE INBOX");
        assert!(
            examine.last().unwrap().starts_with("c2 BAD"),
            "{examine:#?}"
        );
    }
}

/// Gmail's words on demand: logins refused, the bandwidth limit.
#[test]
fn gmail_s_refusals_and_its_bandwidth_limit() {
    let sandbox = Sandbox::new();
    let dovecot = sandbox.gmail_dovecot();
    dovecot.seed_fixture("INBOX", "three");
    let proxy = Proxy::gmail(dovecot.addr(), Gmail::new(Locale::English));
    let layer = proxy.gmail_layer();

    for refusal in [
        Refusal::TooManyConnections,
        Refusal::ImapDisabled,
        Refusal::AppPasswordRequired,
    ] {
        layer.refuse_logins(Some(refusal));
        let mut raw = Raw::connect(proxy.addr());
        raw.line();
        let answer = raw.command("l1", "LOGIN owl owl-bench");
        assert_eq!(answer, [format!("l1 NO {}", refusal.text())]);
    }
    layer.refuse_logins(None);

    let mut raw = Raw::login(proxy.addr());
    ok(&raw.command("e1", "EXAMINE INBOX"), "e1");
    layer.limit_next("UID FETCH");
    raw.send("f1 UID FETCH 1:* (X-GM-MSGID)");
    assert_eq!(
        raw.until_end(),
        [
            format!("f1 NO {LIMITED}"),
            "* BYE [ALERT] Account exceeded command or bandwidth limits.".to_owned()
        ]
    );
    // Once only.
    let mut raw = Raw::login(proxy.addr());
    ok(&raw.command("e2", "EXAMINE INBOX"), "e2");
    ok(&raw.command("f2", "UID FETCH 1:* (X-GM-MSGID)"), "f2");
}

/// The layer and the faults combine: a Gmail fetch done on the server, its
/// answer cut; an XOAUTH2 login likewise.
#[test]
fn a_gmail_session_cut_after_an_answer() {
    let sandbox = Sandbox::new();
    let dovecot = sandbox.gmail_dovecot();
    dovecot.seed_fixture("INBOX", "three");
    let tokens = Tokens::default();
    let token = tokens.issue("ada@example.com", Duration::from_secs(60));
    let proxy = Proxy::gmail(dovecot.addr(), Gmail::new(Locale::French).tokens(&tokens));

    let mut raw = Raw::login(proxy.addr());
    ok(&raw.command("e1", "EXAMINE INBOX"), "e1");
    proxy.cut_after_answer("UID FETCH");
    raw.send("f1 UID FETCH 1:* (X-GM-MSGID X-GM-LABELS BODY.PEEK[])");
    let heard = raw.until_end();
    assert_eq!(heard.iter().filter(|l| l.contains("X-GM-MSGID")).count(), 3);
    assert!(!heard.iter().any(|l| l.starts_with("f1 ")), "{heard:#?}");
    let record = proxy.wait_for(|r| r.contains(&Event::Closed { conn: 1 }));
    assert!(
        record.iter().any(|e| matches!(
            e,
            Event::CutAfterAnswer { command, answer, .. }
                if command == "UID FETCH" && answer.starts_with("f1 OK")
        )),
        "{record:#?}"
    );

    proxy.cut_after_answer("AUTHENTICATE");
    let mut raw = Raw::connect(proxy.addr());
    raw.line();
    let ir =
        base64_encode(format!("user=ada@example.com\x01auth=Bearer {token}\x01\x01").as_bytes());
    raw.send(&format!("a1 AUTHENTICATE XOAUTH2 {ir}"));
    assert_eq!(raw.until_end(), Vec::<String>::new());
    let record = proxy.wait_for(|r| r.contains(&Event::Closed { conn: 2 }));
    assert!(
        record.iter().any(|e| matches!(
            e,
            Event::CutAfterAnswer { conn: 2, answer, .. } if answer.starts_with("a1 OK")
        )),
        "Dovecot took the login: {record:#?}"
    );
}
