//! How Gmail's own search reads `OR` against the space, and the Trash in
//! one branch (gmail-misses.md section 2.1, #266): measured with
//! `X-GM-RAW` on invented mails that tell the readings apart. What this
//! finds is what `owl-query` and `owl-store` follow (their tests keep it
//! as their expectations). Run on purpose only, as the rest of `gmail::`.
//!
//! The phone appends the mails, each with words of this run alone, and
//! moves two to the Trash; the searches are read-only. Nothing here prints
//! the address or a token.

use std::collections::{BTreeMap, BTreeSet};
use std::time::{Duration, Instant, SystemTime, UNIX_EPOCH};

use owl_imap::{Role, Wire};

use super::{address, open, opener, phone, wire_of};

/// Gmail indexes a new mail for its search within this.
const INDEXED_WITHIN: Duration = Duration::from_secs(300);

/// `a b OR c` is `a (b OR c)`: OR binds tighter than the space, and than
/// `AND`; `or` in small letters is a word (measured on 2026-12-29). The
/// Trash in one branch cannot be told over IMAP: All Mail holds no
/// message of the Trash, and in the Trash the mailbox itself is the scope
/// (`y` alone finds its messages), so these lines only keep that fact.
#[tokio::test(flavor = "multi_thread")]
#[ignore = "on the Gmail test account: OWL_TEST_GMAIL=<its address>, on purpose only"]
async fn or_binds_tighter_than_the_space() {
    let address = address();
    let mut session = open(&mut opener(&address, &Wire::default())).await;
    let all_mail = wire_of(&mut session, Role::All).await;
    let trash = wire_of(&mut session, Role::Trash).await;
    let _ = session.logout().await;

    // Words of this run alone: `owl<run>a` and so on.
    let run = SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .unwrap()
        .as_millis()
        % 1_000_000_000;
    let w = |c: char| format!("owl{run}{c}");
    let (a, b, c, x, y) = (w('a'), w('b'), w('c'), w('x'), w('y'));
    let bodies: [(&str, String); 8] = [
        ("m1", format!("{a} {b}")),
        ("m2", format!("{a} {c}")),
        ("m3", c.clone()),
        ("m4", b.clone()),
        ("m5", a.clone()),
        ("t1", format!("{x} {y}")),
        ("t2", y.clone()),
        ("m6", y.clone()),
    ];
    let mut phone = phone(&address, &all_mail).await;
    let mut ids = BTreeMap::new();
    for (name, body) in &bodies {
        let (mail, id, _) = owl_bench::small_mail(name, "test@example.com", body);
        phone.append(&mail).await;
        ids.insert(*name, id);
    }
    for name in ["t1", "t2"] {
        phone.move_to("INBOX", &ids[name], &trash).await;
    }
    let mut names = BTreeMap::new();
    for (name, id) in &ids {
        let mailbox = if name.starts_with('t') {
            &trash
        } else {
            &all_mail
        };
        names.insert((mailbox.clone(), phone.uid_in(mailbox, id).await), *name);
    }

    // Each word's mails found, once Gmail indexed them.
    let start = Instant::now();
    loop {
        let mut found = 0;
        for word in [&a, &b, &c, &y] {
            found += phone.search(&all_mail, word).await.len();
        }
        if found == 3 + 2 + 2 + 1 {
            break;
        }
        assert!(start.elapsed() < INDEXED_WITHIN, "not indexed: {found}");
        tokio::time::sleep(Duration::from_secs(5)).await;
    }
    println!("indexed after {:?}", start.elapsed());

    let mut answers = Vec::new();
    for (mailbox, query) in [
        (&all_mail, format!("{a} {b} OR {c}")),
        (&all_mail, format!("{a} ({b} OR {c})")),
        (&all_mail, format!("({a} {b}) OR {c}")),
        (&all_mail, format!("{b} OR {c} {a}")),
        (&all_mail, format!("{a} AND {b} OR {c}")),
        (&all_mail, format!("{a} {b} or {c}")),
        (&all_mail, format!("{a} -({b} OR {c})")),
        (&all_mail, y.clone()),
        (&all_mail, format!("(in:trash {x}) OR {y}")),
        (&trash, y.clone()),
        (&trash, format!("in:trash {y}")),
        (&trash, format!("(in:trash {x}) OR {y}")),
        (&trash, format!("{x} OR (in:trash {y})")),
    ] {
        let found: BTreeSet<&str> = phone
            .search(mailbox, &query)
            .await
            .into_iter()
            .map(|uid| names.get(&(mailbox.clone(), uid)).copied().unwrap_or("?"))
            .collect();
        let shown = query
            .replace(&a, "a")
            .replace(&b, "b")
            .replace(&c, "c")
            .replace(&x, "x")
            .replace(&y, "y");
        let place = if mailbox == &trash {
            "Trash"
        } else {
            "All Mail"
        };
        println!("{place}: {shown:<24} {found:?}");
        answers.push((shown, place, found));
    }
    phone.logout().await;

    let expected: [&[&str]; 13] = [
        &["m1", "m2"],
        &["m1", "m2"],
        &["m1", "m2", "m3"],
        &["m1", "m2"],
        &["m1", "m2"],
        &[],
        &["m5"],
        &["m6"],
        &["m6"],
        &["t1", "t2"],
        &["t1", "t2"],
        &["t1", "t2"],
        &["t1", "t2"],
    ];
    for ((query, place, found), expected) in answers.iter().zip(expected) {
        let expected: BTreeSet<&str> = expected.iter().copied().collect();
        assert_eq!(found, &expected, "{place}: {query}");
    }
}
