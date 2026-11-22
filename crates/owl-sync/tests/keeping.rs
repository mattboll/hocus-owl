//! Keeping up's catch-ups (copy.md section 7; ticket 3.8), on the bench's
//! Dovecot through the fault proxy, with and without its Gmail layer:
//! "the phone" expunges, flags, archives and labels, and one catch-up
//! matches the server (SYNC-31, SYNC-32), by `VANISHED` where QRESYNC is
//! on, by a UID enumeration where it is not; a cut enumeration marks
//! nothing, an expunged message is kept, `deleted_on_server` and found
//! (SYNC-01); a kill between a catch-up's fetch and its commit leaves its
//! changes applied once (SYNC-33). After each, the server is as the phone
//! left it.

use std::process::{Command, Stdio};

use owl_bench::{DovecotSetup, Gmail, Helper, Locale, Proxy, Sandbox};
use owl_store::faults::{Fault, arm};
use owl_store::{Options, Step, Store};
use owl_sync::clock::TestClock;
use owl_sync::{CatchUp, Caught, CopyError, Outcome, StoreThread, Which};

use crate::bench::{
    Bench, DAY, T0, account, assert_matches, assert_places, body_fetches, connect, count, found,
    mail,
};

const BUDGET: u64 = 2_000_000_000;

/// `n` mails of `seed`, dated a day apart back from T0.
fn mails(seed: u32, n: u32) -> Vec<(Vec<u8>, i64)> {
    (1..=n)
        .map(|i| (mail(seed, i, 1_500, None), T0 - i64::from(i) * DAY))
        .collect()
}

/// One catch-up of `which` over a new session.
async fn catch_up(bench: &Bench<'_>, which: Which, full: bool) -> Result<Caught, CopyError> {
    let storage = StoreThread::spawn(bench.open());
    let clock = bench.clock();
    let mut session = connect(bench.proxy.addr()).await;
    let caught = CatchUp::new(&storage, &clock, crate::bench::settings(BUDGET))
        .run(&mut session, which, full)
        .await;
    let _ = session.logout().await;
    caught
}

fn deleted(bench: &Bench<'_>) -> u64 {
    count(
        &bench.store,
        "SELECT count(*) FROM messages WHERE state = 'deleted_on_server'",
    )
}

/// INBOX and Archive copied whole, then "the phone": 3 expunged, 2
/// flagged, 4 archived (out of INBOX), 2 of Archive labelled.
async fn phone_acts(bench: &Bench<'_>) -> Vec<u32> {
    let inbox = bench.seed("INBOX", &mails(1, 12));
    let archive = bench.seed("Archive", &mails(2, 6));
    bench.start();
    assert_eq!(bench.copy(BUDGET).await, Outcome::Done);
    // Keeping up's start: every flag read, the checkpoints set.
    catch_up(bench, Which::All, true).await.unwrap();
    let phone = bench.dovecot.phone();
    for uid in &inbox[..3] {
        phone.expunge("INBOX", *uid);
    }
    phone.flag("INBOX", inbox[3], "\\Flagged");
    phone.flag("INBOX", inbox[4], "\\Seen");
    for uid in &inbox[5..9] {
        phone.move_to("INBOX", *uid, "Archive");
    }
    phone.flag("Archive", archive[0], "Later");
    phone.flag("Archive", archive[1], "Later");
    inbox
}

/// SYNC-31, SYNC-32 on Gmail: one regular catch-up (All Mail, INBOX) and
/// the store's labels and flags are the server's; the expunged three are
/// kept, gone from the server, still found; the archived four lost
/// `\Inbox` and kept their bodies.
#[tokio::test]
async fn gmail_one_catch_up_matches_the_server() {
    let sandbox = Sandbox::new();
    let bench = Bench::new(&sandbox, true);
    phone_acts(&bench).await;
    let before = bench.snapshot();
    let bodies = body_fetches(&bench.proxy.commands()).len();

    let caught = catch_up(&bench, Which::Regular, false).await.unwrap();

    let all_mail = Locale::French.all_mail();
    assert_matches(&bench, all_mail).await;
    assert_places(&bench, "INBOX").await;
    assert_eq!(deleted(&bench), 3, "{caught:?}");
    assert_eq!(count(&bench.store, "SELECT count(*) FROM messages"), 18);
    // Message 2 of seed 1 was expunged: kept, and found.
    assert_eq!(found(&bench.store, "word2 \"message 2 of 1\""), 1);
    assert_eq!(
        count(
            &bench.store,
            "SELECT count(*) FROM labels l JOIN messages m ON m.id = l.message
             WHERE l.label = '\\Inbox' AND m.state = 'present'"
        ),
        5
    );
    assert_eq!(
        count(
            &bench.store,
            "SELECT count(*) FROM labels WHERE label = 'Later'"
        ),
        2
    );
    // The archived kept their Gmail ids: no body fetched again.
    assert_eq!(body_fetches(&bench.proxy.commands()).len(), bodies);
    assert_eq!(bench.snapshot(), before);
}

/// The same on a plain Dovecot, with QRESYNC (`VANISHED`) and without
/// (a UID enumeration): the regular sweep, one pass.
async fn plain_one_catch_up_matches_the_server(hide_qresync: bool) {
    let sandbox = Sandbox::new();
    let dovecot = sandbox.dovecot_with(DovecotSetup { hide_qresync });
    let proxy = Proxy::start(dovecot.addr());
    let bench = Bench::with(&sandbox, dovecot, proxy);
    phone_acts(&bench).await;
    let before = bench.snapshot();

    let caught = catch_up(&bench, Which::Regular, false).await.unwrap();

    assert_matches(&bench, "INBOX").await;
    assert_matches(&bench, "Archive").await;
    assert_eq!(deleted(&bench), 3, "{caught:?}");
    // Archived elsewhere than Gmail: a new place in Archive whose bytes
    // are a stored message's, put back to it, no copy left twice.
    assert_eq!(count(&bench.store, "SELECT count(*) FROM messages"), 18);
    assert_eq!(found(&bench.store, "word2 \"message 2 of 1\""), 1);
    let commands = bench.proxy.commands();
    let vanished = commands.iter().any(|c| c.line.contains("VANISHED"));
    assert_eq!(vanished, !hide_qresync, "VANISHED asked where QRESYNC is");
    let searched = commands.iter().any(|c| c.verb == "UID SEARCH");
    assert_eq!(searched, hide_qresync, "an enumeration without QRESYNC");
    assert_eq!(bench.snapshot(), before);
}

#[tokio::test]
async fn plain_one_catch_up_matches_the_server_with_qresync() {
    plain_one_catch_up_matches_the_server(false).await;
}

#[tokio::test]
async fn plain_one_catch_up_matches_the_server_without_qresync() {
    plain_one_catch_up_matches_the_server(true).await;
}

/// SYNC-01, CONT-31: every flag read again, the answer cut after about
/// 400 of 1,000 UIDs: nothing marked. Then a message expunged by "the
/// phone": kept, `deleted_on_server`, still found.
#[tokio::test]
async fn a_cut_enumeration_marks_nothing() {
    let sandbox = Sandbox::new();
    let dovecot = sandbox.dovecot_with(DovecotSetup { hide_qresync: true });
    let proxy = Proxy::start(dovecot.addr());
    let bench = Bench::with(&sandbox, dovecot, proxy);
    let inbox: Vec<(Vec<u8>, i64)> = (1..=1_000)
        .map(|i| (mail(3, i, 300, None), T0 - i64::from(i) * 60))
        .collect();
    let uids = bench.seed("INBOX", &inbox);
    bench.start();
    assert_eq!(bench.copy(BUDGET).await, Outcome::Done);
    let before = bench.snapshot();

    // `* N FETCH (UID N FLAGS ())` is about 35 bytes: 400 of them.
    let storage = StoreThread::spawn(bench.open());
    let clock = bench.clock();
    let mut session = connect(bench.proxy.addr()).await;
    bench.proxy.cut_after_bytes(Some(14_000));
    let cut = CatchUp::new(&storage, &clock, crate::bench::settings(BUDGET))
        .run(&mut session, Which::All, true)
        .await;
    assert!(matches!(cut, Err(CopyError::Imap(_))), "{cut:?}");
    drop(session);
    drop(storage);
    bench.proxy.cut_after_bytes(None);
    assert_eq!(deleted(&bench), 0);
    assert_eq!(count(&bench.store, "SELECT count(*) FROM locations"), 1_000);
    assert_eq!(bench.snapshot(), before);

    bench.dovecot.phone().expunge("INBOX", uids[6]);
    let before = bench.snapshot();
    catch_up(&bench, Which::All, false).await.unwrap();
    assert_eq!(deleted(&bench), 1);
    assert_eq!(count(&bench.store, "SELECT count(*) FROM messages"), 1_000);
    assert_eq!(found(&bench.store, "word7 \"message 7 of 3\""), 1);
    assert_matches(&bench, "INBOX").await;
    assert_eq!(bench.snapshot(), before);
}

/// SYNC-08 while keeping up: the disk refuses a new mail's body and the
/// store pauses; mail that comes while it is paused is not stored, and
/// the catch-up must not move its UIDNEXT past it: once space is back,
/// every message of the server has its place.
#[tokio::test]
async fn mail_that_comes_while_paused_is_caught_up_later() {
    let sandbox = Sandbox::new();
    let dovecot = sandbox.dovecot_with(DovecotSetup {
        hide_qresync: false,
    });
    let proxy = Proxy::start(dovecot.addr());
    let bench = Bench::with(&sandbox, dovecot, proxy);
    bench.seed("INBOX", &mails(1, 3));
    bench.start();
    assert_eq!(bench.copy(BUDGET).await, Outcome::Done);
    catch_up(&bench, Which::All, true).await.unwrap();

    // One writer across both catch-ups, as the runner keeps it: its
    // pause lasts until the copy finds space again.
    let storage = StoreThread::spawn(bench.open());
    let clock = bench.clock();
    let catch_up_paused = async || {
        let mut session = connect(bench.proxy.addr()).await;
        let caught = CatchUp::new(&storage, &clock, crate::bench::settings(BUDGET))
            .run(&mut session, Which::Regular, false)
            .await;
        let _ = session.logout().await;
        caught
    };
    bench.seed("INBOX", &mails(2, 2));
    arm(Step::Written, Fault::NoSpace, 1);
    let _ = catch_up_paused().await;
    bench.seed("INBOX", &mails(3, 1));
    let _ = catch_up_paused().await;
    drop(storage);

    assert_eq!(bench.copy(BUDGET).await, Outcome::Done);
    catch_up(&bench, Which::Regular, false).await.unwrap();
    assert_places(&bench, "INBOX").await;
}

/// SYNC-02 while the store is paused for a full disk (#78): a catch-up
/// re-maps a mailbox whose UIDVALIDITY changed, every place matched, and
/// goes on; the pause is not a corrupt store. Once space is back, every
/// message has its place under the new UIDVALIDITY, none doubled.
#[tokio::test]
async fn a_uidvalidity_changed_while_paused_is_re_mapped() {
    let sandbox = Sandbox::new();
    let bench = Bench::new(&sandbox, false);
    bench.seed("INBOX", &mails(1, 4));
    bench.start();
    assert_eq!(bench.copy(BUDGET).await, Outcome::Done);
    catch_up(&bench, Which::All, true).await.unwrap();

    // One writer across both catch-ups, as the runner keeps it: paused by
    // the first, still paused in the second.
    let storage = StoreThread::spawn(bench.open());
    let clock = bench.clock();
    let catch_up_paused = async || {
        let mut session = connect(bench.proxy.addr()).await;
        let caught = CatchUp::new(&storage, &clock, crate::bench::settings(BUDGET))
            .run(&mut session, Which::All, false)
            .await;
        let _ = session.logout().await;
        caught
    };
    bench.seed("INBOX", &mails(2, 1));
    arm(Step::Written, Fault::NoSpace, 1);
    let _ = catch_up_paused().await;
    bench.dovecot.phone().bump_uid_validity("INBOX");
    let caught = catch_up_paused().await;
    assert!(caught.is_ok(), "{caught:?}");
    drop(storage);

    assert_eq!(bench.copy(BUDGET).await, Outcome::Done);
    catch_up(&bench, Which::All, false).await.unwrap();
    assert_places(&bench, "INBOX").await;
    assert_eq!(count(&bench.store, "SELECT count(*) FROM messages"), 5);
    let validity = bench.dovecot.uid_validity("INBOX");
    assert_eq!(
        count(
            &bench.store,
            &format!(
                "SELECT count(*) FROM locations l JOIN mailboxes b ON b.id = l.mailbox
                 WHERE b.name = 'INBOX' AND b.uidvalidity = {validity}"
            )
        ),
        5
    );
}

/// The child the test below starts: one catch-up, the store's writer
/// killed (SIGKILL) between its changes and their commit.
#[test]
#[ignore = "started by the tests of this file"]
fn child() {
    let Some(store) = std::env::var_os("OWL_SYNC_STORE") else {
        return;
    };
    let addr = std::env::var("OWL_SYNC_PROXY").unwrap().parse().unwrap();
    let clock = TestClock::at(
        std::path::Path::new(&std::env::var("OWL_SYNC_CLOCK").unwrap()),
        T0,
    );
    let runtime = tokio::runtime::Builder::new_current_thread()
        .enable_all()
        .build()
        .unwrap();
    runtime.block_on(async {
        let store = Store::open(
            std::path::Path::new(&store),
            &account(),
            Options { reserve: 1_000_000 },
        )
        .unwrap();
        let storage = StoreThread::spawn(store);
        owl_store::faults::arm(owl_store::Step::CaughtUp, owl_store::faults::Fault::Kill, 1);
        let mut session = connect(addr).await;
        let _ = CatchUp::new(&storage, &clock, crate::bench::settings(BUDGET))
            .run(&mut session, Which::Regular, false)
            .await;
    });
    println!("not killed");
}

/// SYNC-33: a kill between a catch-up's fetch and its commit. At the next
/// one the changes are applied, once: the store matches the server, and
/// the new mail the killed one stored whole is not fetched again.
#[test]
fn a_kill_before_a_catch_up_commits_loses_nothing() {
    let sandbox = Sandbox::new();
    let dovecot = sandbox.gmail_dovecot();
    let proxy = Proxy::gmail(dovecot.addr(), Gmail::new(Locale::French));
    let bench = Bench::with(&sandbox, dovecot, proxy);
    let runtime = tokio::runtime::Builder::new_current_thread()
        .enable_all()
        .build()
        .unwrap();
    let inbox = runtime.block_on(phone_acts(&bench));
    let new = bench.seed("INBOX", &mails(4, 2));
    let phone = bench.dovecot.phone();
    phone.flag("INBOX", inbox[10], "\\Flagged");
    let before = bench.snapshot();

    let mut command = Command::new(std::env::current_exe().unwrap());
    command
        .args(["keeping::child", "--exact", "--ignored", "--nocapture"])
        .env_clear()
        .envs(bench.sandbox.vars())
        .env("OWL_SYNC_STORE", &bench.store)
        .env("OWL_SYNC_PROXY", bench.proxy.addr().to_string())
        .env("OWL_SYNC_CLOCK", &bench.clock)
        .stdout(Stdio::piped())
        .stderr(Stdio::null());
    let mut child = Helper::spawn("catch-up", command);
    let status = child.child().wait().unwrap();
    assert!(!status.success(), "the catch-up was not killed");
    // Nothing of the killed catch-up's changes is committed.
    assert_eq!(deleted(&bench), 0);
    let killed_bodies = body_fetches(&bench.proxy.commands()).len();

    runtime.block_on(async {
        catch_up(&bench, Which::Regular, false).await.unwrap();
        assert_matches(&bench, Locale::French.all_mail()).await;
        assert_places(&bench, "INBOX").await;
    });
    assert_eq!(deleted(&bench), 3);
    assert_eq!(count(&bench.store, "SELECT count(*) FROM messages"), 20);
    let fetches = body_fetches(&bench.proxy.commands());
    assert_eq!(fetches.len(), killed_bodies, "a new mail fetched twice");
    assert_eq!(new.len(), 2);
    assert_eq!(bench.snapshot(), before);
}
