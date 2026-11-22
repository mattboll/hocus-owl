//! The facts' rescan (window-reading.md, section 14): messages stored
//! before the facts get them from their blobs, newest first, a step at a
//! time; killed mid-rescan (SIGKILL), the next start resumes where the
//! committed steps left it, and ends with every message at the rules'
//! version and the store's version set.

use std::io::{BufRead, BufReader, Write};
use std::path::Path;
use std::process::{Command, Stdio};

use owl_bench::{Helper, Sandbox};
use owl_store::{Fetch, Options, Store};
use owl_sync::rescan::facts_step;

use crate::bench::{account, facts_account};

const MESSAGES: u32 = 120;

/// Mail `n`: a newsletter, a person writing to the bench's user, or a
/// mail with a deceptive link, in turn.
fn mail(n: u32) -> Vec<u8> {
    let head = format!(
        "Date: Sat, 21 Nov 2026 09:00:00 +0000\r\nMessage-ID: <f{n}@owl.example>\r\n\
         MIME-Version: 1.0\r\n"
    );
    let text = match n % 3 {
        0 => format!(
            "From: Colibri <news@colibri.example>\r\nTo: owl@owl.example\r\n\
             Subject: Lettre {n}\r\nList-Id: Lettre de Colibri <lettre.colibri.example>\r\n\
             {head}Content-Type: text/plain\r\n\r\nNouveautés.\r\n"
        ),
        1 => format!(
            "From: Grace <grace@navy.example>\r\nTo: owl@owl.example\r\nSubject: Note {n}\r\n\
             {head}Content-Type: text/plain\r\n\r\nHello.\r\n"
        ),
        _ => format!(
            "From: Bank <alerts@bank.example>\r\nTo: bob@navy.example\r\nSubject: Alerte {n}\r\n\
             {head}Content-Type: text/html\r\n\r\n\
             <p><a href=\"https://evil.example/x\">https://bank.example/login</a></p>\r\n"
        ),
    };
    text.into_bytes()
}

/// A store whose messages were all stored before the facts.
fn seed(dir: &Path) {
    let mut store = Store::open(dir, &account(), Options::default()).unwrap();
    let account = facts_account();
    for n in 1..=MESSAGES {
        let raw = mail(n);
        let fetch = Fetch {
            mailbox: "INBOX".to_owned(),
            uidvalidity: 7,
            uid: n,
            day: "2026-11-21".to_owned(),
        };
        let mut message = owl_sync::whole(&raw, 1_790_000_000 + i64::from(n) * 60, fetch, &account);
        message.facts = None;
        store.put(&message).unwrap();
    }
}

/// The child the test below starts and kills: steps through the rescan,
/// saying after each how many messages it has given their facts, and
/// going on when its parent says so.
#[test]
#[ignore = "started by the tests of this file"]
fn child() {
    let Some(dir) = std::env::var_os("OWL_SYNC_STORE") else {
        return;
    };
    let mut store = Store::open(Path::new(&dir), &account(), Options::default()).unwrap();
    let (mut after, mut done) = (None, 0);
    loop {
        let step = facts_step(&mut store, after, &facts_account()).unwrap();
        done += step.checked;
        println!("done {done}");
        match step.next {
            Some(next) => after = Some(next),
            None => break,
        }
        let mut go = String::new();
        if std::io::stdin().read_line(&mut go).unwrap() == 0 {
            return;
        }
    }
}

fn at_version(dir: &Path) -> (u64, u32) {
    let db = rusqlite::Connection::open(dir.join("store.sqlite")).unwrap();
    let rows: i64 = db
        .query_row(
            "SELECT count(*) FROM messages WHERE facts_version = ?1",
            [owl_facts::VERSION],
            |r| r.get(0),
        )
        .unwrap();
    let store = db
        .query_row("SELECT facts_version FROM meta", [], |r| r.get(0))
        .unwrap();
    (rows as u64, store)
}

#[test]
fn a_kill_mid_rescan_resumes_and_ends_with_every_message_at_the_version() {
    let sandbox = Sandbox::new();
    let dir = sandbox.root().join("store");
    seed(&dir);
    assert_eq!(at_version(&dir), (0, 0));

    let mut command = Command::new(std::env::current_exe().unwrap());
    command
        .args(["facts::child", "--exact", "--ignored", "--nocapture"])
        .env_clear()
        .envs(sandbox.vars())
        .env("OWL_SYNC_STORE", &dir)
        .stdin(Stdio::piped())
        .stdout(Stdio::piped())
        .stderr(Stdio::null());
    let mut child = Helper::spawn("rescan", command);
    let mut go = child.child().stdin.take().unwrap();
    let stdout = child.child().stdout.take().unwrap();
    // The test harness's own lines aside.
    let mut lines = BufReader::new(stdout)
        .lines()
        .map_while(Result::ok)
        .filter_map(|line| line.strip_prefix("done ").map(str::to_owned));
    let done = |line: Option<String>| -> u64 { line.expect("the child stopped").parse().unwrap() };
    // Two steps committed; the third let go and killed at once: in it, or
    // just after it.
    let step = done(lines.next());
    assert!(step > 0 && 4 * step < u64::from(MESSAGES), "{step}");
    go.write_all(b"go\n").unwrap();
    assert_eq!(done(lines.next()), 2 * step);
    go.write_all(b"go\n").unwrap();
    child.child().kill().unwrap();
    child.child().wait().unwrap();
    drop(lines);

    // A step commits whole, or not at all; the store's version waits for
    // the walk's end.
    let (killed_at, version) = at_version(&dir);
    assert!(
        [2 * step, 3 * step].contains(&killed_at),
        "{killed_at} after steps of {step}"
    );
    assert_eq!(version, 0);

    // The next start walks again from the newest, skipping what is done.
    let mut store = Store::open(&dir, &account(), Options::default()).unwrap();
    assert!(store.facts_left().unwrap());
    let (mut after, mut checked) = (None, 0);
    loop {
        let step = facts_step(&mut store, after, &facts_account()).unwrap();
        checked += step.checked;
        match step.next {
            Some(next) => after = Some(next),
            None => break,
        }
    }
    assert_eq!(checked, u64::from(MESSAGES) - killed_at);
    assert!(!store.facts_left().unwrap());
    drop(store);
    assert_eq!(at_version(&dir), (u64::from(MESSAGES), owl_facts::VERSION));

    // Each has the facts its bytes give.
    let db = rusqlite::Connection::open(dir.join("store.sqlite")).unwrap();
    let mut statement = db
        .prepare(
            "SELECT subject, automated, direct, fold_source, fold_title, deceptive_links
             FROM messages ORDER BY id",
        )
        .unwrap();
    let rows = statement
        .query_map([], |r| {
            Ok((
                r.get::<_, String>(0)?,
                r.get::<_, bool>(1)?,
                r.get::<_, bool>(2)?,
                r.get::<_, Option<String>>(3)?,
                r.get::<_, Option<String>>(4)?,
                r.get::<_, String>(5)?,
            ))
        })
        .unwrap()
        .map(Result::unwrap);
    for (subject, automated, direct, source, title, deceptive) in rows {
        let fact = match subject.split(' ').next().unwrap() {
            "Lettre" => (
                true,
                false,
                Some("lettre.colibri.example".to_owned()),
                Some("Lettre de Colibri".to_owned()),
                String::new(),
            ),
            "Note" => (false, true, None, None, String::new()),
            _ => (
                false,
                false,
                None,
                None,
                "bank.example evil.example".to_owned(),
            ),
        };
        assert_eq!(
            (automated, direct, source, title, deceptive),
            fact,
            "{subject}"
        );
    }
}
