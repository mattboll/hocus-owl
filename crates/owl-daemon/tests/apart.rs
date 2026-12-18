//! Set apart in the background process (ticket 4.5, search-mcp.md section
//! 7): mail copied from the server comes with its verdict, a password
//! never found by an agent; a conversation set apart by hand through the
//! link, by the user alone, keeps the reply that joins it later; messages
//! stored before the rules are checked again by the rescan, which a kill
//! midway leaves resumable, never showing an unchecked message to an agent.

use std::time::{Duration, Instant, SystemTime, UNIX_EPOCH};

use owl_bench::{FakeGoa, Gmail, GoaAccount, Locale, Proxy};
use owl_config::{Presence, SignInMethod};
use owl_link::{CallError, Client, SyncState};
use owl_query::{Clock, Day};
use owl_store::{Audience, Content, NewMessage, Options, Reader, Store};
use owl_types::apart::SECRET;
use owl_types::{AgentsRead, Origin};
use rustix::process::Signal;

use crate::common::{Bench, Daemon, account, id};

const IDENTITY: &str = "_Ada.Lovelace@gmail.com";
const GOA_ID: &str = "account_1763000000_0";
/// Long enough under load.
const PATIENCE: Duration = Duration::from_secs(90);

fn now() -> i64 {
    SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .unwrap()
        .as_secs() as i64
}

fn agent() -> Audience {
    Audience::Agent {
        read: AgentsRead::AllButSetApart,
        mask: 0b11,
        senders: Vec::new(),
    }
}

/// Conversations `query` finds for `audience`, every page, by their
/// encoded ids.
fn found(reader: &Reader, query: &str, audience: &Audience) -> Vec<String> {
    let query = owl_query::parse(query, Clock::new(Day::new(2026, 11, 22).unwrap())).unwrap();
    let mut ids = Vec::new();
    let mut cursor = None;
    loop {
        let results = reader.query(&query, audience, 200, cursor).unwrap();
        ids.extend(results.page.iter().map(|c| c.id.to_string()));
        match results.next {
            Some(next) => cursor = Some(next),
            None => return ids,
        }
    }
}

fn mail(n: u32, subject: &str, body: &str) -> Vec<u8> {
    format!(
        "From: Inès <ines@example.com>\r\nTo: Ada Lovelace <ada@example.com>\r\n\
         Subject: {subject}\r\nMessage-ID: <m{n}.apart@example.com>\r\n\
         Content-Type: text/plain; charset=utf-8\r\n\r\n{body}\r\n"
    )
    .into_bytes()
}

/// The sync's state, polled until `done`.
async fn until(client: &Client, daemon: &Daemon, done: impl Fn(SyncState) -> bool) {
    let deadline = Instant::now() + PATIENCE;
    loop {
        let status = client.status().await.expect("a status");
        if let Some(sync) = &status.accounts[0].sync
            && done(sync.state)
        {
            return;
        }
        assert!(
            Instant::now() < deadline,
            "the sync never came there\n{}",
            daemon.log()
        );
        tokio::time::sleep(Duration::from_millis(50)).await;
    }
}

#[tokio::test]
async fn copied_mail_comes_checked_and_set_apart_by_hand_keeps_its_replies() {
    let bench = Bench::new();
    let bus = bench.sandbox.bus();
    let dovecot = bench.sandbox.gmail_dovecot();
    let t = now();
    let mails = [
        mail(
            1,
            "Accès Kestrel",
            "Kestrel : ton mot de passe est Zanzibar-42",
        ),
        mail(
            2,
            "Projet Kestrel",
            "Le projet Kestrel avance, mot pangolin.",
        ),
        mail(3, "Budget Kestrel", "Le budget de Kestrel, mot quetzal."),
    ];
    let seeded: Vec<(&[u8], i64)> = mails
        .iter()
        .enumerate()
        .map(|(i, m)| (m.as_slice(), t - 3_600 * (i as i64 + 1)))
        .collect();
    dovecot.append("INBOX", &seeded);
    let goa = FakeGoa::start(&bus, [GoaAccount::google(GOA_ID, IDENTITY)]);
    let proxy = Proxy::gmail(
        dovecot.addr(),
        Gmail::new(Locale::French).tokens(goa.tokens()),
    );
    let imap = proxy.addr().to_string();
    let vars = [
        ("DBUS_SESSION_BUS_ADDRESS", bus.address()),
        ("OWL_TEST_IMAP", imap.as_str()),
    ];
    let daemon = bench.start_with(&vars).await;
    let client = daemon.connect(Origin::Cli, None).await;
    client
        .add_account(
            "Travail",
            "_adalovelace@gmail.com",
            SignInMethod::Goa,
            Presence::Notify,
            None,
        )
        .await
        .unwrap_or_else(|e| panic!("not added: {e}\n{}", daemon.log()));
    client.start_copy(id("travail")).await.unwrap();
    until(&client, &daemon, |s| s == SyncState::UpToDate).await;

    // Checked as they were stored: nothing for the rescan.
    let reader = Reader::open(&bench.store_dir("travail"), &id("travail")).unwrap();
    assert_eq!(found(&reader, "kestrel", &Audience::User).len(), 3);
    assert_eq!(found(&reader, "zanzibar", &Audience::User).len(), 1);
    assert_eq!(found(&reader, "zanzibar", &agent()), Vec::<String>::new());
    assert_eq!(found(&reader, "kestrel", &agent()).len(), 2);
    assert!(!daemon.log().contains("checking stored messages again"));

    // By hand, through the link: the user's alone.
    let projet = found(&reader, "pangolin", &Audience::User).remove(0);
    let secretary = daemon.connect(Origin::Mcp, Some("secretary")).await;
    match secretary.set_apart(id("travail"), &projet, false).await {
        Err(CallError::Answer(problem)) => assert_eq!(problem.code, "not_allowed"),
        other => panic!("an agent brought mail back: {other:?}"),
    }
    match client.set_apart(id("travail"), "t999999", true).await {
        Err(CallError::Answer(problem)) => assert_eq!(problem.code, "no_such_conversation"),
        other => panic!("{other:?}"),
    }
    let answer = client
        .set_apart(id("travail"), &projet, true)
        .await
        .unwrap();
    assert!(answer.words.contains("not for agents"), "{}", answer.words);
    assert_eq!(found(&reader, "kestrel", &agent()).len(), 1);
    assert_eq!(found(&reader, "pangolin", &agent()), Vec::<String>::new());

    // The phone gets a reply in that conversation: held on its way while
    // Gmail is told it joins it.
    proxy.freeze();
    let reply = mail(4, "Re: Projet Kestrel", "Bien reçu, mot ornithorynque.");
    dovecot.append("INBOX", &[(reply.as_slice(), now())]);
    let uids = dovecot.uids("INBOX");
    let first = dovecot.msgid("INBOX", uids[1]);
    let new = dovecot.msgid("INBOX", *uids.last().unwrap());
    proxy.gmail_layer().thread(new, first);
    proxy.thaw();
    let deadline = Instant::now() + PATIENCE;
    while found(&reader, "ornithorynque", &Audience::User).is_empty() {
        assert!(Instant::now() < deadline, "no reply\n{}", daemon.log());
        tokio::time::sleep(Duration::from_millis(50)).await;
    }
    assert_eq!(
        found(&reader, "ornithorynque", &Audience::User),
        std::slice::from_ref(&projet)
    );
    assert_eq!(
        found(&reader, "ornithorynque", &agent()),
        Vec::<String>::new()
    );

    // Brought back.
    client
        .set_apart(id("travail"), &projet, false)
        .await
        .unwrap();
    assert_eq!(found(&reader, "ornithorynque", &agent()), [projet]);
    assert!(!daemon.log().contains("panicked"), "{}", daemon.log());
}

/// Every message of `perso`'s store, checked under the store's rules or
/// not, and its reasons.
fn verdicts(bench: &Bench) -> Vec<(i64, bool, u8)> {
    let sql = rusqlite::Connection::open_with_flags(
        bench.store_dir("perso").join("store.sqlite"),
        rusqlite::OpenFlags::SQLITE_OPEN_READ_ONLY,
    )
    .unwrap();
    let mut statement = sql
        .prepare(
            "SELECT id, apart_version <> 0 AND apart_version = (SELECT apart_version FROM meta),
                    apart
             FROM messages ORDER BY id",
        )
        .unwrap();
    statement
        .query_map([], |r| Ok((r.get(0)?, r.get(1)?, r.get(2)?)))
        .unwrap()
        .map(Result::unwrap)
        .collect()
}

/// What an agent's search for a word every mail holds finds: only
/// messages checked, and clear. Verdicts are read after the search: a
/// message checked and clear stays so, so what was shown is among them.
fn assert_agent_sees_only_checked(bench: &Bench, daemon: &Daemon) -> u64 {
    let reader = Reader::open(&bench.store_dir("perso"), &id("perso")).unwrap();
    let query = owl_query::parse("lorem", Clock::new(Day::new(2026, 11, 22).unwrap())).unwrap();
    let results = reader.query(&query, &agent(), 200, None).unwrap();
    let verdicts = verdicts(bench);
    let clear = verdicts.iter().filter(|v| v.1 && v.2 == 0).count() as u64;
    assert!(
        results.conversations <= clear,
        "an agent sees {} conversations, {clear} checked and clear\n{}",
        results.conversations,
        daemon.log()
    );
    for conversation in &results.page {
        let n = conversation.newest.0;
        let (_, checked, apart) = verdicts[n as usize - 1];
        assert!(
            !conversation.set_apart && checked && apart == 0,
            "an agent sees m{n}, checked {checked}, apart {apart}\n{}",
            daemon.log()
        );
    }
    results.conversations
}

#[tokio::test]
async fn a_kill_mid_rescan_resumes_and_never_shows_unchecked_mail() {
    let mut bench = Bench::new();
    bench.configure(&[account("perso", "Perso")]);
    // Stored before the rules: 20,000 by their headers, one in ten a code;
    // 60 whole, one in six a password.
    const HEADERS: i64 = 20_000;
    const WHOLE: i64 = 60;
    let bodies: Vec<(String, Vec<u8>)> = (1..=WHOLE)
        .map(|n| {
            let body = if n % 6 == 0 {
                format!("lorem {n}, ton mot de passe : Kx-{n}-zz")
            } else {
                format!("lorem {n}, rien de secret.")
            };
            let raw = mail(n as u32, &format!("Note {n}"), &body);
            (body, raw)
        })
        .collect();
    {
        let mut store = Store::open(&bench.store_dir("perso"), &id("perso"), Options::default())
            .unwrap_or_else(|e| panic!("the store does not open: {e}"));
        let subjects: Vec<String> = (1..=HEADERS)
            .map(|n| {
                if n % 10 == 0 {
                    format!("Votre code lorem {n}")
                } else {
                    format!("Note lorem {n}")
                }
            })
            .collect();
        for chunk in subjects.chunks(1_000) {
            let first = store.count().unwrap() as i64;
            let batch: Vec<NewMessage<'_>> = chunk
                .iter()
                .enumerate()
                .map(|(i, subject)| NewMessage {
                    content: Content::Headers { size: 2_000 },
                    internal_date: 1_700_000_000 + (first + i as i64) * 60,
                    subject: subject.clone(),
                    ..NewMessage::default()
                })
                .collect();
            store.put_headers(&batch, None).unwrap();
        }
        for (n, (body, raw)) in bodies.iter().enumerate() {
            store
                .put(&NewMessage {
                    content: Content::Full(raw),
                    // Among the newest: checked early, read from blobs.
                    internal_date: 1_800_000_000 + n as i64,
                    subject: format!("Note {}", n + 1),
                    visible_text: body.clone(),
                    ..NewMessage::default()
                })
                .unwrap();
        }
    }
    let total = (HEADERS + WHOLE) as usize;
    let mut daemon = bench.start().await;
    // Killed as soon as the rescan has checked some, and not all.
    let deadline = Instant::now() + PATIENCE;
    loop {
        let checked = verdicts(&bench).iter().filter(|v| v.1).count();
        assert!(checked < total, "the rescan ended before the kill");
        if checked > 0 {
            break;
        }
        assert!(Instant::now() < deadline, "no rescan\n{}", daemon.log());
        tokio::time::sleep(Duration::from_millis(2)).await;
    }
    daemon.signal(Signal::KILL);
    daemon.ended().await;
    let before = verdicts(&bench).iter().filter(|v| v.1).count();
    assert!(before < total);
    println!("killed with {before} of {total} checked");
    let clear = verdicts(&bench).iter().filter(|v| v.1 && v.2 == 0).count();
    assert_eq!(
        assert_agent_sees_only_checked(&bench, &daemon),
        clear as u64
    );

    // Started again: the rescan resumes, and ends.
    let daemon = bench.start().await;
    let deadline = Instant::now() + PATIENCE;
    while !daemon.log().contains("every message checked again") {
        assert_agent_sees_only_checked(&bench, &daemon);
        assert!(Instant::now() < deadline, "no end\n{}", daemon.log());
        tokio::time::sleep(Duration::from_millis(20)).await;
    }
    let verdicts = verdicts(&bench);
    assert!(verdicts.iter().all(|v| v.1), "{verdicts:?}");
    let secrets: Vec<i64> = verdicts
        .iter()
        .filter(|v| v.2 & SECRET != 0)
        .map(|v| v.0)
        .collect();
    let expected: Vec<i64> = (1..=HEADERS)
        .filter(|n| n % 10 == 0)
        .chain((1..=WHOLE).filter(|n| n % 6 == 0).map(|n| HEADERS + n))
        .collect();
    assert_eq!(secrets, expected);
    assert_eq!(
        assert_agent_sees_only_checked(&bench, &daemon),
        (total - expected.len()) as u64
    );
    assert!(!daemon.log().contains("panicked"), "{}", daemon.log());
}
