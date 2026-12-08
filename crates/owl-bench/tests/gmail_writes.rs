//! The Gmail layer's writes over the bench's Dovecot (ticket 2 of Sprint
//! 6), shown by raw IMAP exchanges: each translation read back through
//! Dovecot and through the layer's `FETCH`; "the phone" acting on cue
//! between two commands of a gesture.

use owl_bench::{Event, Gmail, Locale, Proxy, Sandbox, keyword_label, label_keyword};

use crate::gmail_layer::{by_uid, item, ok};
use crate::raw::Raw;

const LATER: &str = "Plus tard/2026-12-03";

/// A client of the Gmail layer in All Mail, CONDSTORE on.
fn in_all_mail(proxy: &Proxy) -> Raw {
    let mut raw = Raw::login(proxy.addr());
    ok(&raw.command("c1", "ENABLE CONDSTORE"), "c1");
    let all_mail = Locale::French.all_mail();
    ok(&raw.command("s1", &format!("SELECT \"{all_mail}\"")), "s1");
    raw
}

/// All Mail's UID of the message `uid` of INBOX, found by its Gmail id.
fn all_mail_uid(raw: &mut Raw, msgid: u64) -> u32 {
    let lines = raw.command("u1", "UID FETCH 1:* (UID X-GM-MSGID)");
    ok(&lines, "u1");
    *by_uid(&lines, "X-GM-MSGID")
        .iter()
        .find(|(_, id)| **id == msgid.to_string())
        .unwrap_or_else(|| panic!("no message {msgid} in All Mail: {lines:#?}"))
        .0
}

/// The sequence number of the message `uid` in the session's mailbox.
fn seq_of(raw: &mut Raw, uid: u32) -> u32 {
    let lines = raw.command("q1", &format!("UID FETCH {uid} (UID)"));
    ok(&lines, "q1");
    lines
        .iter()
        .find(|l| l.contains(" FETCH (") && item(l, "UID").as_deref() == Some(&uid.to_string()))
        .and_then(|l| l.split(' ').nth(1)?.parse().ok())
        .unwrap_or_else(|| panic!("no message {uid}: {lines:#?}"))
}

/// What the layer's FETCH gives `uid` of All Mail: its labels, flags and
/// MODSEQ.
fn read(raw: &mut Raw, uid: u32) -> (String, String, u64) {
    let lines = raw.command(
        "r1",
        &format!("UID FETCH {uid} (UID X-GM-LABELS FLAGS MODSEQ)"),
    );
    ok(&lines, "r1");
    let line = lines
        .iter()
        .find(|l| l.contains(" FETCH (") && item(l, "UID").as_deref() == Some(&uid.to_string()))
        .unwrap_or_else(|| panic!("no message {uid}: {lines:#?}"));
    let modseq = item(line, "MODSEQ").unwrap();
    (
        item(line, "X-GM-LABELS").unwrap(),
        item(line, "FLAGS").unwrap(),
        modseq.trim_matches(['(', ')']).parse().unwrap(),
    )
}

/// The answer's line that gives labels.
fn labelled(answer: &[String]) -> &str {
    answer
        .iter()
        .find(|l| l.contains(" FETCH (") && l.contains("X-GM-LABELS"))
        .unwrap_or_else(|| panic!("no labels in the answer: {answer:#?}"))
}

/// A UID set without `*`, in its order.
fn expand(set: &str) -> Vec<u32> {
    set.split(',')
        .flat_map(|part| match part.split_once(':') {
            Some((a, b)) => {
                let (a, b): (u32, u32) = (a.parse().unwrap(), b.parse().unwrap());
                (a..=b).collect::<Vec<u32>>()
            }
            None => vec![part.parse().unwrap()],
        })
        .collect()
}

/// `[COPYUID v src dst]`'s three parts, from an answer.
fn copyuid(answer: &[String]) -> (u32, Vec<u32>, Vec<u32>) {
    let line = answer
        .iter()
        .find(|l| l.starts_with("* OK [COPYUID "))
        .unwrap_or_else(|| panic!("no COPYUID: {answer:#?}"));
    let words: Vec<&str> = line
        .trim_start_matches("* OK [COPYUID ")
        .split([' ', ']'])
        .collect();
    (
        words[0].parse().unwrap(),
        expand(words[1]),
        expand(words[2]),
    )
}

/// `UID SEARCH X-GM-MSGID`'s answer in the mailbox selected.
fn search_msgid(raw: &mut Raw, msgid: u64) -> Vec<u32> {
    let lines = raw.command("q1", &format!("UID SEARCH X-GM-MSGID {msgid}"));
    ok(&lines, "q1");
    let found: Vec<&String> = lines.iter().filter(|l| l.starts_with("* SEARCH")).collect();
    assert_eq!(found.len(), 1, "{lines:#?}");
    found[0]
        .trim_start_matches("* SEARCH")
        .split_ascii_whitespace()
        .map(|uid| uid.parse().unwrap())
        .collect()
}

/// The labels Dovecot holds for `uid` of `mailbox`, as keywords read
/// back.
fn dovecot_labels(dovecot: &owl_bench::Dovecot<'_>, mailbox: &str, uid: u32) -> Vec<String> {
    dovecot
        .flags(mailbox, uid)
        .unwrap_or_else(|| panic!("no message {uid} in {mailbox}"))
        .iter()
        .filter(|f| !f.starts_with('\\') && !f.starts_with('$'))
        .map(|k| keyword_label(k))
        .collect()
}

/// Labels with spaces and accents are keywords on Dovecot; the answer is
/// Gmail's, read back the same through the layer; removing one leaves the
/// others; the client's words in UTF-8 once it enabled UTF8=ACCEPT.
#[test]
fn labels_stored_on_all_mail_are_keywords() {
    let sandbox = Sandbox::new();
    let dovecot = sandbox.gmail_dovecot();
    let inbox = dovecot.seed_fixture("INBOX", "three");
    let proxy = Proxy::gmail(dovecot.addr(), Gmail::new(Locale::French));
    let mut raw = in_all_mail(&proxy);
    let uid = all_mail_uid(&mut raw, dovecot.msgid("INBOX", inbox[0]));
    let (_, _, before) = read(&mut raw, uid);

    let answer = raw.command(
        "t1",
        &format!("UID STORE {uid} +X-GM-LABELS (Work \"{LATER}\" \"Marqu&AOk- important\")"),
    );
    ok(&answer, "t1");
    assert!(
        labelled(&answer).contains(&format!(
            r#"X-GM-LABELS ("\\Inbox" "Work" "{LATER}" "Marqu&AOk- important") UID {uid} MODSEQ ("#
        )),
        "{answer:#?}"
    );
    let mut labels = dovecot_labels(&dovecot, "INBOX", inbox[0]);
    labels.sort();
    assert_eq!(labels, ["Marqué important", LATER, "Work"]);
    assert!(
        dovecot
            .flags("INBOX", inbox[0])
            .unwrap()
            .contains(&label_keyword(LATER))
    );
    let (labels, flags, after) = read(&mut raw, uid);
    assert_eq!(
        labels,
        format!(r#"("\\Inbox" "Work" "{LATER}" "Marqu&AOk- important")"#)
    );
    assert!(
        !flags.contains("Work"),
        "labels are not flags on Gmail: {flags}"
    );
    assert!(after > before, "{before} then {after}");

    ok(
        &raw.command("t2", &format!("UID STORE {uid} -X-GM-LABELS.SILENT (Work)")),
        "t2",
    );
    let mut labels = dovecot_labels(&dovecot, "INBOX", inbox[0]);
    labels.sort();
    assert_eq!(labels, ["Marqué important", LATER]);
    // Others untouched.
    assert!(dovecot_labels(&dovecot, "INBOX", inbox[1]).is_empty());

    // In UTF-8, as Gmail's labels then travel.
    let mut raw = Raw::login(proxy.addr());
    ok(&raw.command("e1", "ENABLE UTF8=ACCEPT CONDSTORE"), "e1");
    let all_mail = Locale::French.all_mail();
    ok(&raw.command("s1", &format!("SELECT \"{all_mail}\"")), "s1");
    let answer = raw.command(
        "t3",
        &format!("UID STORE {uid} -X-GM-LABELS (\"Marqué important\")"),
    );
    ok(&answer, "t3");
    assert!(
        labelled(&answer).contains(&format!(r#"X-GM-LABELS ("\\Inbox" "{LATER}")"#)),
        "{answer:#?}"
    );
    assert_eq!(dovecot_labels(&dovecot, "INBOX", inbox[0]), [LATER]);
    let lines = raw.command("f1", &format!("UID FETCH {uid} (X-GM-LABELS)"));
    assert!(
        labelled(&lines).contains(&format!("\"{LATER}\"")),
        "{lines:#?}"
    );
}

/// `\Inbox` is the message's place in INBOX: removed, the message goes to
/// Archive; given back by its former All Mail UID, it comes back, the
/// answer naming that UID. A sent message keeps `\Sent` in INBOX and goes
/// home to Sent.
#[test]
fn inbox_is_the_place_in_inbox() {
    let sandbox = Sandbox::new();
    let dovecot = sandbox.gmail_dovecot();
    let inbox = dovecot.seed_fixture("INBOX", "three");
    let first = &owl_bench::fixture_messages("three")[0];
    let sent = dovecot.seed("Sent", &std::fs::read(first).unwrap());
    let proxy = Proxy::gmail(dovecot.addr(), Gmail::new(Locale::French));
    let mut raw = in_all_mail(&proxy);
    let msgid = dovecot.msgid("INBOX", inbox[1]);
    let uid = all_mail_uid(&mut raw, msgid);

    let answer = raw.command("t1", &format!("UID STORE {uid} -X-GM-LABELS (\\Inbox)"));
    ok(&answer, "t1");
    assert!(
        labelled(&answer).contains(&format!("FETCH (X-GM-LABELS () UID {uid} MODSEQ (")),
        "{answer:#?}"
    );
    // Not Gmail's: the message has a new UID in All Mail, and the session
    // hears of it.
    assert!(
        answer.iter().any(|l| l.ends_with(" EXPUNGE")),
        "{answer:#?}"
    );
    assert_eq!(dovecot.uids("INBOX").len(), 2);
    assert_eq!(dovecot.uids("Archive").len(), 1);
    let archived = dovecot.uids("Archive")[0];
    assert_eq!(dovecot.msgid("Archive", archived), msgid, "one Gmail id");
    let new = all_mail_uid(&mut raw, msgid);
    assert_ne!(new, uid);
    assert_eq!(read(&mut raw, new).0, "()");
    // The former UID still reaches it.
    assert_eq!(read(&mut raw, uid).0, "()");

    let answer = raw.command("t2", &format!("UID STORE {uid} +X-GM-LABELS (\\Inbox)"));
    ok(&answer, "t2");
    assert!(
        labelled(&answer).contains(&format!(r#"X-GM-LABELS ("\\Inbox") UID {uid} MODSEQ ("#)),
        "{answer:#?}"
    );
    assert_eq!(dovecot.uids("INBOX").len(), 3);
    assert!(dovecot.uids("Archive").is_empty());
    let now = all_mail_uid(&mut raw, msgid);
    assert_eq!(read(&mut raw, now).0, r#"("\\Inbox")"#);

    // A sent message in INBOX and back.
    let msgid = dovecot.msgid("Sent", sent);
    let uid = all_mail_uid(&mut raw, msgid);
    assert_eq!(read(&mut raw, uid).0, r#"("\\Sent")"#);
    ok(
        &raw.command("t3", &format!("UID STORE {uid} +X-GM-LABELS (\\Inbox)")),
        "t3",
    );
    assert!(dovecot.uids("Sent").is_empty());
    let now = all_mail_uid(&mut raw, msgid);
    let (labels, flags, _) = read(&mut raw, now);
    assert_eq!(labels, r#"("\\Inbox" "\\Sent")"#);
    assert!(
        !flags.contains("$Bench"),
        "the layer's own keyword is no flag: {flags}"
    );
    ok(
        &raw.command("t4", &format!("UID STORE {uid} -X-GM-LABELS (\\Inbox)")),
        "t4",
    );
    let home = dovecot.uids("Sent");
    assert_eq!(home.len(), 1);
    assert_eq!(
        dovecot.flags("Sent", home[0]).unwrap(),
        Vec::<String>::new()
    );
    assert_eq!(dovecot.uids("INBOX").len(), 3);
}

/// `UNCHANGEDSINCE`: a message changed since is left alone and named in
/// `[MODIFIED]` by its sequence number, as Gmail names it even for a
/// `UID STORE`, with a `FETCH` that tells its UID (the former one, as the
/// client named it): for labels (the layer's) and for flags (Dovecot's),
/// in All Mail and in INBOX.
#[test]
fn unchangedsince_leaves_what_changed_and_names_it() {
    let sandbox = Sandbox::new();
    let dovecot = sandbox.gmail_dovecot();
    let inbox = dovecot.seed_fixture("INBOX", "three");
    let proxy = Proxy::gmail(dovecot.addr(), Gmail::new(Locale::French));
    let mut raw = in_all_mail(&proxy);
    let first = all_mail_uid(&mut raw, dovecot.msgid("INBOX", inbox[0]));
    let second = all_mail_uid(&mut raw, dovecot.msgid("INBOX", inbox[1]));
    let (_, _, seen) = read(&mut raw, first);
    let (_, _, seen_second) = read(&mut raw, second);

    // The phone labels the first one since.
    dovecot.phone().label("INBOX", inbox[0], "Projets/Été");
    ok(&raw.command("n1", "NOOP"), "n1");
    let seq = seq_of(&mut raw, first);
    let answer = raw.command(
        "t1",
        &format!(
            "UID STORE {first},{second} (UNCHANGEDSINCE {}) -X-GM-LABELS (\\Inbox)",
            seen.max(seen_second)
        ),
    );
    assert_eq!(
        answer.last().unwrap(),
        &format!("t1 OK [MODIFIED {seq}] Conditional Store Failed (Success)"),
        "{answer:#?}"
    );
    assert_eq!(answer.iter().filter(|l| l.contains(" FETCH (")).count(), 2);
    assert!(
        answer
            .iter()
            .any(|l| l.starts_with(&format!("* {seq} FETCH (FLAGS ("))
                && l.ends_with(&format!(" UID {first})"))),
        "{answer:#?}"
    );
    assert_eq!(
        dovecot.uids("INBOX"),
        [inbox[0], inbox[2]],
        "the first stays"
    );
    assert_eq!(dovecot.uids("Archive").len(), 1);
    // `second` is now a former UID: Dovecot's own [MODIFIED] is told as
    // Gmail's, its FETCH giving that UID back.
    let (_, _, now) = read(&mut raw, second);
    let seq = seq_of(&mut raw, second);
    assert_ne!(seq, second, "a sequence number apart from the UID");
    let answer = raw.command(
        "t2",
        &format!(
            "UID STORE {second} (UNCHANGEDSINCE {}) +FLAGS (\\Seen)",
            now - 1
        ),
    );
    assert_eq!(
        answer.last().unwrap(),
        &format!("t2 OK [MODIFIED {seq}] Conditional Store Failed (Success)"),
        "{answer:#?}"
    );
    assert!(
        answer
            .iter()
            .any(|l| l.starts_with(&format!("* {seq} FETCH (FLAGS ("))
                && l.ends_with(&format!(" UID {second})"))),
        "{answer:#?}"
    );
    let answer = raw.command(
        "t3",
        &format!("UID STORE {second} (UNCHANGEDSINCE {now}) +FLAGS (\\Seen)"),
    );
    ok(&answer, "t3");
    // Dovecot's own answer, `\Recent` and all.
    assert!(
        answer
            .iter()
            .any(|l| l.contains(&format!("UID {second} ")) && l.contains("FLAGS (\\Seen")),
        "{answer:#?}"
    );
    let archived = dovecot.uids("Archive")[0];
    assert!(
        dovecot
            .flags("Archive", archived)
            .unwrap()
            .contains(&"\\Seen".to_owned())
    );
    // Zero is never unchanged.
    let seq = seq_of(&mut raw, first);
    let answer = raw.command(
        "t4",
        &format!("UID STORE {first} (UNCHANGEDSINCE 0) +X-GM-LABELS (Work)"),
    );
    assert_eq!(
        answer.last().unwrap(),
        &format!("t4 OK [MODIFIED {seq}] Conditional Store Failed (Success)")
    );
    assert_eq!(dovecot_labels(&dovecot, "INBOX", inbox[0]), ["Projets/Été"]);

    // In INBOX, the second gone: the third's sequence number is not its
    // UID.
    ok(&raw.command("s1", "SELECT INBOX"), "s1");
    let seq = seq_of(&mut raw, inbox[2]);
    assert_ne!(seq, inbox[2]);
    let answer = raw.command(
        "t5",
        &format!("UID STORE {} (UNCHANGEDSINCE 0) +FLAGS (\\Seen)", inbox[2]),
    );
    assert_eq!(
        answer.last().unwrap(),
        &format!("t5 OK [MODIFIED {seq}] Conditional Store Failed (Success)"),
        "{answer:#?}"
    );
    assert!(
        !dovecot
            .flags("INBOX", inbox[2])
            .unwrap()
            .contains(&"\\Seen".to_owned())
    );
}

/// The Trash as Gmail's: a move from All Mail takes `\Inbox` away, keeps
/// the other labels, `X-GM-LABELS` showing them in the Trash, and answers
/// `COPYUID` with All Mail's UIDs; out of the Trash to All Mail, the
/// message is archived with its labels and `COPYUID` names its new All
/// Mail UID; to INBOX, it is back in the inbox. One Gmail id throughout,
/// by which `UID SEARCH X-GM-MSGID` finds it where it is.
#[test]
fn the_trash_keeps_labels_and_gives_back() {
    let sandbox = Sandbox::new();
    let dovecot = sandbox.gmail_dovecot();
    let inbox = dovecot.seed_fixture("INBOX", "three");
    let proxy = Proxy::gmail(dovecot.addr(), Gmail::new(Locale::French));
    let mut raw = in_all_mail(&proxy);
    let first = dovecot.msgid("INBOX", inbox[0]);
    let second = dovecot.msgid("INBOX", inbox[1]);
    let uid = all_mail_uid(&mut raw, first);
    let other = all_mail_uid(&mut raw, second);
    dovecot.phone().label("INBOX", inbox[0], LATER);
    dovecot.phone().flag("INBOX", inbox[0], "\\Flagged");
    // The second archived first: trashed by its former UID.
    ok(
        &raw.command("a1", &format!("UID STORE {other} -X-GM-LABELS (\\Inbox)")),
        "a1",
    );

    let trash = Locale::French.name("Trash").unwrap();
    let answer = raw.command("m1", &format!("UID MOVE {uid},{other} \"{trash}\""));
    ok(&answer, "m1");
    let in_trash = dovecot.uids("Trash");
    assert_eq!(in_trash.len(), 2);
    let (validity, src, dst) = copyuid(&answer);
    assert_eq!(validity, dovecot.uid_validity("Trash"));
    // Each All Mail UID as the client named it, with its Trash UID.
    let pairs: Vec<(u32, u32)> = src.into_iter().zip(dst).collect();
    assert_eq!(pairs.len(), 2, "{answer:#?}");
    for (named, trashed) in &pairs {
        assert!([uid, other].contains(named), "{answer:#?}");
        let msgid = if *named == uid { first } else { second };
        assert_eq!(dovecot.msgid("Trash", *trashed), msgid);
    }
    assert_eq!(answer.iter().filter(|l| l.ends_with(" EXPUNGE")).count(), 2);
    let (_, trashed) = pairs.iter().find(|(n, _)| *n == uid).unwrap();
    assert_eq!(
        dovecot_labels(&dovecot, "Trash", *trashed),
        [LATER],
        "its label kept"
    );
    assert!(
        dovecot
            .flags("Trash", *trashed)
            .unwrap()
            .contains(&"\\Flagged".to_owned()),
        "flags stay"
    );
    assert_eq!(dovecot.uids("INBOX"), [inbox[2]]);
    // Found by its Gmail id in the Trash only.
    assert!(search_msgid(&mut raw, first).is_empty());
    assert_eq!(
        search_msgid(&mut raw, dovecot.msgid("INBOX", inbox[2])).len(),
        1
    );

    // Out of the Trash, to All Mail.
    ok(&raw.command("s2", &format!("SELECT \"{trash}\"")), "s2");
    assert_eq!(search_msgid(&mut raw, first), [*trashed]);
    assert_eq!(
        read(&mut raw, *trashed).0,
        format!(r#"("{LATER}")"#),
        "its label read in the Trash, no \\Inbox"
    );
    let all_mail = Locale::French.all_mail();
    let answer = raw.command("m2", &format!("UID MOVE {trashed} \"{all_mail}\""));
    ok(&answer, "m2");
    let (_, src, dst) = copyuid(&answer);
    assert_eq!(src, [*trashed]);
    let back = dst[0];
    assert!(
        answer.iter().any(|l| l.ends_with(" EXPUNGE")),
        "{answer:#?}"
    );
    assert_eq!(dovecot.uids("Archive").len(), 1);
    ok(&raw.command("s3", &format!("SELECT \"{all_mail}\"")), "s3");
    assert_eq!(
        all_mail_uid(&mut raw, first),
        back,
        "COPYUID's UID is All Mail's"
    );
    assert_eq!(search_msgid(&mut raw, first), [back]);
    assert_eq!(
        read(&mut raw, back).0,
        format!(r#"("{LATER}")"#),
        "archived, its label kept"
    );
    // Back in the inbox, as the client puts it.
    ok(
        &raw.command(
            "l1",
            &format!("UID STORE {back} +X-GM-LABELS (\\Inbox \"{LATER}\")"),
        ),
        "l1",
    );
    assert_eq!(read(&mut raw, back).0, format!(r#"("\\Inbox" "{LATER}")"#));

    // Out of the Trash, to INBOX: Dovecot's own move.
    ok(&raw.command("s4", &format!("SELECT \"{trash}\"")), "s4");
    let left = dovecot.uids("Trash");
    let answer = raw.command("m3", &format!("UID MOVE {} INBOX", left[0]));
    ok(&answer, "m3");
    assert!(
        answer.iter().any(|l| l.starts_with("* OK [COPYUID ")),
        "{answer:#?}"
    );
    assert!(dovecot.uids("Trash").is_empty());
    assert_eq!(dovecot.uids("INBOX").len(), 3);
}

/// A gesture's two commands, "the phone" acting between them on cue: the
/// second waits before Dovecot until released, and both changes stand.
/// The faults still meet a write: cut after the server did it.
#[test]
fn the_phone_acts_between_two_commands_on_cue() {
    let sandbox = Sandbox::new();
    let dovecot = sandbox.gmail_dovecot();
    let inbox = dovecot.seed_fixture("INBOX", "three");
    let proxy = Proxy::gmail(dovecot.addr(), Gmail::new(Locale::French));
    let mut raw = in_all_mail(&proxy);
    let msgid = dovecot.msgid("INBOX", inbox[0]);
    let uid = all_mail_uid(&mut raw, msgid);

    proxy.hold("UID STORE", "X-GM-LABELS");
    // Lire et ranger: read, then out of the inbox.
    ok(
        &raw.command("g1", &format!("UID STORE {uid} +FLAGS (\\Seen)")),
        "g1",
    );
    raw.send(&format!("g2 UID STORE {uid} -X-GM-LABELS (\\Inbox)"));
    let held = proxy.held();
    assert_eq!(held.tag, "g2");
    assert!(raw.silent_for(std::time::Duration::from_millis(200)));
    assert!(dovecot.uids("INBOX").contains(&inbox[0]), "not done yet");
    dovecot.phone().flag("INBOX", inbox[0], "\\Flagged");
    dovecot.phone().label("INBOX", inbox[0], "Work");
    proxy.release();
    let mut answer = Vec::new();
    loop {
        let line = raw.line();
        let done = line.starts_with("g2 ");
        answer.push(line);
        if done {
            break;
        }
    }
    ok(&answer, "g2");
    assert!(
        answer
            .iter()
            .any(|l| l.contains(&format!(r#"X-GM-LABELS ("Work") UID {uid} "#))),
        "{answer:#?}"
    );
    assert!(!dovecot.uids("INBOX").contains(&inbox[0]));
    let archived = dovecot.uids("Archive")[0];
    let mut flags = dovecot.flags("Archive", archived).unwrap();
    flags.sort();
    assert_eq!(flags, ["Work", "\\Flagged", "\\Seen"]);
    let record = proxy.record();
    let held_at = record
        .iter()
        .position(|e| matches!(e, Event::Held { tag, command, .. } if tag == "g2" && command == "UID STORE"))
        .unwrap_or_else(|| panic!("{record:#?}"));
    assert!(record[held_at..].contains(&Event::Released { conn: 1 }));

    // A label's write done on the server, its answer cut.
    proxy.cut_after_answer("UID STORE");
    raw.send(&format!("c1 UID STORE {uid} +X-GM-LABELS (\\Inbox)"));
    let heard = raw.until_end();
    assert!(!heard.iter().any(|l| l.starts_with("c1 ")), "{heard:#?}");
    let record = proxy.wait_for(|r| r.contains(&Event::Closed { conn: 1 }));
    assert!(
        record.iter().any(|e| matches!(
            e,
            Event::CutAfterAnswer { command, answer, .. }
                if command == "UID STORE" && answer == "c1 OK Success"
        )),
        "{record:#?}"
    );
    assert!(dovecot.uids("Archive").is_empty(), "done on the server");
}

/// Another session in All Mail reads a message right after a label move
/// gave it a new UID there (#189): it finds it, as on Gmail, where the UID
/// stays. Dovecot's virtual All Mail shows that session the new UID before
/// it can read it, until the session syncs whole.
#[test]
fn another_session_finds_a_message_right_after_its_move() {
    let sandbox = Sandbox::new();
    let dovecot = sandbox.gmail_dovecot();
    let inbox = dovecot.seed_fixture("INBOX", "three");
    let proxy = Proxy::gmail(dovecot.addr(), Gmail::new(Locale::French));
    let mut writer = in_all_mail(&proxy);
    let mut reader = in_all_mail(&proxy);
    let msgid = dovecot.msgid("INBOX", inbox[1]);
    let uid = all_mail_uid(&mut writer, msgid);
    for (round, sign) in ["-", "+", "-", "+", "-", "+"].iter().enumerate() {
        let tag = format!("t{round}");
        let answer = writer.command(
            &tag,
            &format!("UID STORE {uid} {sign}X-GM-LABELS (\\Inbox)"),
        );
        ok(&answer, &tag);
        let lines = reader.command("u1", "UID FETCH 1:* (UID X-GM-MSGID)");
        ok(&lines, "u1");
        assert!(
            by_uid(&lines, "X-GM-MSGID")
                .iter()
                .any(|(_, id)| **id == msgid.to_string()),
            "round {round}: no message {msgid} in All Mail: {lines:#?}"
        );
    }
}

/// Spam as Gmail's (spam.md, section 4): a move from All Mail takes the
/// message out of All Mail and of every label, `\Inbox` included, and
/// answers `COPYUID` with All Mail's UIDs; out of Spam to INBOX it is back
/// in All Mail with `\Inbox`; to All Mail, `COPYUID` names its new All
/// Mail UID. One Gmail id throughout.
#[test]
fn spam_takes_every_label_and_gives_back() {
    let sandbox = Sandbox::new();
    let dovecot = sandbox.gmail_dovecot();
    let inbox = dovecot.seed_fixture("INBOX", "three");
    let proxy = Proxy::gmail(dovecot.addr(), Gmail::new(Locale::French));
    let mut raw = in_all_mail(&proxy);
    let first = dovecot.msgid("INBOX", inbox[0]);
    let second = dovecot.msgid("INBOX", inbox[1]);
    let uid = all_mail_uid(&mut raw, first);
    let other = all_mail_uid(&mut raw, second);
    dovecot.phone().label("INBOX", inbox[0], LATER);

    let spam = Locale::French.name("Junk").unwrap();
    let answer = raw.command("m1", &format!("UID MOVE {uid},{other} \"{spam}\""));
    ok(&answer, "m1");
    let (validity, src, dst) = copyuid(&answer);
    assert_eq!(validity, dovecot.uid_validity("Junk"));
    let pairs: Vec<(u32, u32)> = src.into_iter().zip(dst).collect();
    assert_eq!(pairs.len(), 2, "{answer:#?}");
    let (_, reported) = *pairs.iter().find(|(n, _)| *n == uid).unwrap();
    let (_, other_reported) = *pairs.iter().find(|(n, _)| *n == other).unwrap();
    assert_eq!(dovecot.msgid("Junk", reported), first);
    assert_eq!(dovecot.uids("INBOX"), [inbox[2]], "out of the inbox");
    assert!(search_msgid(&mut raw, first).is_empty(), "out of All Mail");

    ok(&raw.command("s2", &format!("SELECT \"{spam}\"")), "s2");
    assert_eq!(search_msgid(&mut raw, first), [reported]);
    assert_eq!(read(&mut raw, reported).0, "()", "no label in Spam");

    // Out of Spam to INBOX: back in All Mail with `\Inbox`.
    let answer = raw.command("m2", &format!("UID MOVE {reported} INBOX"));
    ok(&answer, "m2");
    assert!(
        answer.iter().any(|l| l.starts_with("* OK [COPYUID ")),
        "{answer:#?}"
    );
    // Out of Spam to All Mail: archived, `COPYUID` naming All Mail's UID.
    let all_mail = Locale::French.all_mail();
    let answer = raw.command("m3", &format!("UID MOVE {other_reported} \"{all_mail}\""));
    ok(&answer, "m3");
    let (_, src, dst) = copyuid(&answer);
    assert_eq!(src, [other_reported]);
    assert!(dovecot.uids("Junk").is_empty());

    ok(&raw.command("s3", &format!("SELECT \"{all_mail}\"")), "s3");
    let back = search_msgid(&mut raw, first);
    assert_eq!(back.len(), 1, "the same Gmail id in All Mail");
    assert!(
        read(&mut raw, back[0]).0.contains("\\Inbox"),
        "back in the inbox"
    );
    assert_eq!(
        search_msgid(&mut raw, second),
        dst,
        "COPYUID's UID is All Mail's"
    );
    assert!(!read(&mut raw, dst[0]).0.contains("Inbox"), "archived");
}
