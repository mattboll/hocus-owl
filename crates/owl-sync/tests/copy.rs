//! The first copy (copy.md section 6; ticket 3.7), on the bench's Dovecot
//! through the fault proxy, with and without its Gmail layer: each body
//! fetched once (SYNC-10), hidden mail warned and never complete (SYNC-30),
//! UIDVALIDITY re-mapped without a body fetched again (SYNC-02),
//! checkpoints erased and the disk refusing (SYNC-08), the pause kept
//! across restarts. After each, the server is as it was.

use std::collections::{BTreeMap, BTreeSet};

use owl_bench::Sandbox;
use owl_imap::Class;
use owl_store::faults::{Fault, arm};
use owl_store::{CopyPhase, Step};
use owl_sync::survey::Warning;
use owl_sync::{Copy, CopyError, Outcome, StoreThread, set_paused};

use crate::bench::{
    BUDGET, Bench, DAY, PATIENCE, T0, body_fetches, connect, count, full_blobs, mail, mails, sha,
    size_of,
};

fn hashes(mails: &[(Vec<u8>, i64)]) -> BTreeMap<String, u64> {
    let mut out = BTreeMap::new();
    for (raw, _) in mails {
        *out.entry(sha(raw)).or_default() += 1;
    }
    out
}

/// SYNC-10, CONT-45: 50 messages, 20 with 2 to 4 labels, plus their INBOX
/// and Drafts places: 50 rows, 50 blobs, each body fetched once, in All
/// Mail.
#[tokio::test]
async fn gmail_labels_and_places_fetch_each_body_once() {
    let sandbox = Sandbox::new();
    let bench = Bench::new(&sandbox, true);
    let inbox = mails(1, 30, |i| size_of(i) / 4);
    let archive = mails(2, 15, |i| size_of(i) / 4);
    let drafts = mails(3, 5, |i| size_of(i) / 4);
    let inbox_uids = bench.seed("INBOX", &inbox);
    bench.seed("Archive", &archive);
    bench.seed("Drafts", &drafts);
    let labels = ["Work", "Family", "Travel", "Receipts"];
    for (i, uid) in inbox_uids.iter().take(20).enumerate() {
        for label in &labels[..2 + i % 3] {
            bench.dovecot.phone().flag("INBOX", *uid, label);
        }
    }
    let before = bench.snapshot();
    bench.start();

    assert_eq!(bench.copy(BUDGET).await, Outcome::Done);

    let mut all = inbox.clone();
    all.extend(archive);
    all.extend(drafts);
    assert_eq!(full_blobs(&bench.store), hashes(&all));
    assert_eq!(count(&bench.store, "SELECT count(*) FROM messages"), 50);
    assert_eq!(
        count(
            &bench.store,
            "SELECT count(*) FROM messages WHERE content = 'full'"
        ),
        50
    );
    let fetches = body_fetches(&bench.proxy.commands());
    let all_mail = owl_bench::Locale::French.all_mail();
    let mut asked = BTreeMap::new();
    for f in &fetches {
        assert_eq!(
            f.mailbox, all_mail,
            "a body fetched elsewhere than All Mail"
        );
        for uid in &f.uids {
            *asked.entry(*uid).or_insert(0) += 1;
        }
    }
    assert_eq!(asked.len(), 50);
    assert!(asked.values().all(|n| *n == 1), "{asked:?}");
    // INBOX's and Drafts' places, beside All Mail's.
    assert_eq!(
        count(
            &bench.store,
            "SELECT count(*) FROM locations l JOIN mailboxes b ON b.id = l.mailbox
             WHERE b.name = 'INBOX'"
        ),
        30
    );
    assert_eq!(
        count(
            &bench.store,
            "SELECT count(*) FROM locations l JOIN mailboxes b ON b.id = l.mailbox
             WHERE b.special_use = '\\Drafts'"
        ),
        5
    );
    // The labels "the phone" set, on 20 messages.
    assert_eq!(
        count(
            &bench.store,
            "SELECT count(DISTINCT message) FROM labels WHERE label IN ('Work', 'Family')"
        ),
        20
    );
    assert_eq!(
        count(
            &bench.store,
            "SELECT count(*) FROM labels WHERE label = 'Receipts'"
        ),
        6
    );
    assert_eq!(bench.snapshot(), before);
}

/// SYNC-30, CONT-47: All Mail hidden from IMAP, then an All Mail of
/// exactly 1,000: a warning, never complete, nothing marked gone.
#[tokio::test]
async fn hidden_mail_is_warned_and_never_complete() {
    let sandbox = Sandbox::new();
    let bench = Bench::new(&sandbox, true);
    bench.seed("INBOX", &mails(1, 8, |i| size_of(i) / 4));
    bench.seed("Archive", &mails(2, 4, |i| size_of(i) / 4));
    let before = bench.snapshot();
    bench.start();
    bench.proxy.gmail_layer().hide_all_mail(true);

    assert_eq!(
        bench.copy(BUDGET).await,
        Outcome::Incomplete(vec![Warning::AllMailHidden])
    );
    let state = bench.open().sync_state().unwrap();
    assert_ne!(state.phase, CopyPhase::Done);
    assert_eq!(state.warnings.as_deref(), Some(r#"["all_mail_hidden"]"#));
    // What shows is here, each message once by its Gmail id.
    assert_eq!(count(&bench.store, "SELECT count(*) FROM messages"), 12);
    assert_eq!(
        count(
            &bench.store,
            "SELECT count(*) FROM messages WHERE state <> 'present'"
        ),
        0
    );
    assert_eq!(bench.snapshot(), before);

    // All Mail shows again: nothing fetched twice, complete.
    bench.proxy.gmail_layer().hide_all_mail(false);
    let fetched = body_fetches(&bench.proxy.commands()).len();
    assert_eq!(bench.copy(BUDGET).await, Outcome::Done);
    assert_eq!(body_fetches(&bench.proxy.commands()).len(), fetched);
    assert_eq!(count(&bench.store, "SELECT count(*) FROM messages"), 12);
}

#[tokio::test]
async fn an_all_mail_of_exactly_1000_is_a_folder_limit() {
    let sandbox = Sandbox::new();
    let bench = Bench::new(&sandbox, true);
    let small: Vec<(Vec<u8>, i64)> = (1..=1000)
        .map(|i| (mail(7, i, 600, None), T0 - i64::from(i) * 3600))
        .collect();
    bench.seed("INBOX", &small);
    let before = bench.snapshot();
    bench.start();

    assert_eq!(
        bench.copy(BUDGET).await,
        Outcome::Incomplete(vec![Warning::FolderLimit])
    );
    let state = bench.open().sync_state().unwrap();
    assert_ne!(state.phase, CopyPhase::Done);
    assert_eq!(state.warnings.as_deref(), Some(r#"["folder_limit"]"#));
    assert_eq!(full_blobs(&bench.store), hashes(&small));
    assert_eq!(
        count(
            &bench.store,
            "SELECT count(*) FROM messages WHERE state <> 'present'"
        ),
        0
    );
    assert_eq!(bench.snapshot(), before);
}

/// SYNC-02, CONT-48, on Gmail: Trash's UIDVALIDITY changes with its
/// bodies stored; its places are found again by `X-GM-MSGID`, and no body
/// is fetched again.
#[tokio::test]
async fn gmail_uidvalidity_bumped_fetches_no_body_again() {
    let sandbox = Sandbox::new();
    let bench = Bench::new(&sandbox, true);
    bench.seed("INBOX", &mails(1, 6, |i| size_of(i) / 4));
    bench.seed("Trash", &mails(2, 6, |i| size_of(i) / 4));
    bench.start();
    assert_eq!(bench.copy(BUDGET).await, Outcome::Done);
    let fetched = body_fetches(&bench.proxy.commands()).len();
    let blobs = full_blobs(&bench.store);

    bench.dovecot.phone().bump_uid_validity("Trash");
    let validity = bench.dovecot.uid_validity("Trash");
    let before = bench.snapshot();
    assert_eq!(bench.copy(BUDGET).await, Outcome::Done);

    assert_eq!(body_fetches(&bench.proxy.commands()).len(), fetched);
    assert_eq!(full_blobs(&bench.store), blobs);
    assert_eq!(count(&bench.store, "SELECT count(*) FROM messages"), 12);
    assert_eq!(
        count(
            &bench.store,
            &format!(
                "SELECT count(*) FROM locations l JOIN mailboxes b ON b.id = l.mailbox
                 WHERE b.special_use = '\\Trash' AND b.uidvalidity = {validity}"
            )
        ),
        6
    );
    assert_eq!(
        count(
            &bench.store,
            "SELECT count(*) FROM messages WHERE state <> 'present'"
        ),
        0
    );
    assert_eq!(bench.snapshot(), before);
}

/// SYNC-02 off Gmail: re-matched by content; two sharing a Message-ID are
/// left unmatched, fetched again, and their bytes go back to their
/// messages: nothing doubled, nothing lost.
#[tokio::test]
async fn plain_uidvalidity_bumped_rematches_by_content() {
    let sandbox = Sandbox::new();
    let bench = Bench::new(&sandbox, false);
    let mut inbox = mails(1, 10, |i| size_of(i) / 4);
    inbox.push((mail(1, 101, 3_000, Some("same@example.com")), T0 - DAY));
    inbox.push((mail(1, 102, 5_000, Some("same@example.com")), T0 - DAY));
    let uids = bench.seed("INBOX", &inbox);
    bench.start();
    assert_eq!(bench.copy(BUDGET).await, Outcome::Done);
    let fetched = body_fetches(&bench.proxy.commands()).len();
    let blobs = full_blobs(&bench.store);
    assert_eq!(blobs, hashes(&inbox));
    // Off Gmail, each message is put in a conversation as it is copied.
    assert_eq!(
        count(
            &bench.store,
            "SELECT count(*) FROM messages WHERE thread IS NULL"
        ),
        0
    );

    bench.dovecot.phone().bump_uid_validity("INBOX");
    let before = bench.snapshot();
    assert_eq!(bench.copy(BUDGET).await, Outcome::Done);

    let again: BTreeSet<u32> = body_fetches(&bench.proxy.commands())[fetched..]
        .iter()
        .flat_map(|f| f.uids.clone())
        .collect();
    assert_eq!(again, BTreeSet::from([uids[10], uids[11]]));
    assert_eq!(full_blobs(&bench.store), blobs);
    assert_eq!(count(&bench.store, "SELECT count(*) FROM messages"), 12);
    let validity = bench.dovecot.uid_validity("INBOX");
    assert_eq!(
        count(
            &bench.store,
            &format!(
                "SELECT count(*) FROM locations l JOIN mailboxes b ON b.id = l.mailbox
                 WHERE b.name = 'INBOX' AND b.uidvalidity = {validity}"
            )
        ),
        12
    );
    assert_eq!(
        count(
            &bench.store,
            "SELECT count(*) FROM messages WHERE state <> 'present'"
        ),
        0
    );
    assert_eq!(bench.snapshot(), before);
}

/// SYNC-08: the checkpoints erased, a fresh comparison: nothing fetched
/// whole again, nothing marked gone.
async fn checkpoints_erased(gmail: bool) {
    let sandbox = Sandbox::new();
    let bench = Bench::new(&sandbox, gmail);
    let inbox = mails(1, 20, |i| size_of(i) / 4);
    bench.seed("INBOX", &inbox);
    let before = bench.snapshot();
    bench.start();
    assert_eq!(bench.copy(BUDGET).await, Outcome::Done);
    let fetched = body_fetches(&bench.proxy.commands()).len();

    {
        let db = rusqlite::Connection::open(bench.store.join(owl_store::DATABASE)).unwrap();
        db.execute_batch(
            "UPDATE mailboxes SET headers_floor = NULL;
             UPDATE sync_state SET phase = 'headers';",
        )
        .unwrap();
    }
    assert_eq!(bench.copy(BUDGET).await, Outcome::Done);
    assert_eq!(body_fetches(&bench.proxy.commands()).len(), fetched);
    assert_eq!(full_blobs(&bench.store), hashes(&inbox));
    assert_eq!(count(&bench.store, "SELECT count(*) FROM messages"), 20);
    assert_eq!(
        count(
            &bench.store,
            "SELECT count(*) FROM messages WHERE state <> 'present'"
        ),
        0
    );
    assert_eq!(bench.snapshot(), before);
}

#[tokio::test]
async fn checkpoints_erased_plain() {
    checkpoints_erased(false).await;
}

#[tokio::test]
async fn checkpoints_erased_gmail() {
    checkpoints_erased(true).await;
}

/// SYNC-08: the disk refuses mid-copy: the copy pauses, then resumes with
/// space back, every message whole and as the server has it.
async fn disk_refused(gmail: bool) {
    let sandbox = Sandbox::new();
    let bench = Bench::new(&sandbox, gmail);
    let inbox = mails(1, 20, |i| size_of(i) / 4);
    bench.seed("INBOX", &inbox);
    let before = bench.snapshot();
    bench.start();
    // The 7th message's blob, half written.
    arm(Step::Written, Fault::NoSpace, 7);
    assert_eq!(bench.copy(BUDGET).await, Outcome::DiskFull);
    let whole = count(
        &bench.store,
        "SELECT count(*) FROM messages WHERE content = 'full'",
    );
    assert!(whole < 20, "{whole} whole");

    assert_eq!(bench.copy(BUDGET).await, Outcome::Done);
    assert_eq!(full_blobs(&bench.store), hashes(&inbox));
    let checked = bench.open().check().unwrap();
    assert_eq!(checked.altered_blobs, 0);
    assert!(checked.damaged.is_empty());
    assert_eq!(bench.snapshot(), before);
}

#[tokio::test]
async fn disk_refused_plain() {
    disk_refused(false).await;
}

#[tokio::test]
async fn disk_refused_gmail() {
    disk_refused(true).await;
}

/// A paused copy stays paused across restarts; resumed, it ends.
#[tokio::test]
async fn a_pause_is_kept_across_restarts() {
    let sandbox = Sandbox::new();
    let bench = Bench::new(&sandbox, false);
    bench.seed("INBOX", &mails(1, 5, |i| size_of(i) / 4));
    bench.start();
    {
        let storage = StoreThread::spawn(bench.open());
        set_paused(&storage, true).await.unwrap();
    }
    assert_eq!(bench.copy(BUDGET).await, Outcome::Paused);
    assert_eq!(body_fetches(&bench.proxy.commands()).len(), 0);
    {
        let storage = StoreThread::spawn(bench.open());
        set_paused(&storage, false).await.unwrap();
    }
    assert_eq!(bench.copy(BUDGET).await, Outcome::Done);
}

/// Not started: the copy waits for the user's go, and fetches nothing.
#[tokio::test]
async fn nothing_is_copied_before_the_go() {
    let sandbox = Sandbox::new();
    let bench = Bench::new(&sandbox, true);
    bench.seed("INBOX", &mails(1, 3, |i| size_of(i) / 4));
    assert_eq!(bench.copy(BUDGET).await, Outcome::WaitingToStart);
    assert!(bench.proxy.commands().iter().all(|c| c.verb != "UID FETCH"));
}

/// Gmail's bandwidth limit stops the run with its class: the runner stops
/// the whole account for an hour at least.
#[tokio::test]
async fn gmail_s_limit_stops_the_run() {
    let sandbox = Sandbox::new();
    let bench = Bench::new(&sandbox, true);
    bench.seed("INBOX", &mails(1, 3, |i| size_of(i) / 4));
    bench.start();
    bench.proxy.gmail_layer().limit_next("UID FETCH");
    let storage = StoreThread::spawn(bench.open());
    let clock = bench.clock();
    let copy = Copy::new(&storage, &clock, crate::bench::settings(BUDGET));
    let mut session = connect(bench.proxy.addr()).await;
    match copy.run(&mut session).await {
        Err(CopyError::Imap(e)) => assert!(matches!(e.class(), Class::Limited { .. }), "{e}"),
        other => panic!("{other:?}"),
    }
}

/// A server whose EXAMINE leaves out UIDVALIDITY once headers are stored
/// (#77): the copy stops with its answer unusable, never loops.
#[tokio::test]
async fn an_examine_without_uidvalidity_stops_the_copy() {
    let sandbox = Sandbox::new();
    let bench = Bench::new(&sandbox, false);
    bench.seed("INBOX", &mails(1, 5, |i| size_of(i) / 4));
    bench.start();
    let storage = StoreThread::spawn(bench.open());
    let clock = bench.clock();
    // The headers fit the budget, not every body.
    let copy = Copy::new(&storage, &clock, crate::bench::settings(14_000));
    let mut session = connect(bench.proxy.addr()).await;
    let outcome = copy.run(&mut session).await.unwrap();
    assert!(matches!(outcome, Outcome::Limited { .. }), "{outcome:?}");
    let _ = session.logout().await;
    assert!(
        count(
            &bench.store,
            "SELECT count(*) FROM messages WHERE content = 'headers'"
        ) > 0
    );

    bench.proxy.hide_in_answers("EXAMINE", "[UIDVALIDITY ");
    let copy = Copy::new(&storage, &clock, crate::bench::settings(BUDGET));
    let mut session = connect(bench.proxy.addr()).await;
    let ran = tokio::time::timeout(PATIENCE, copy.run(&mut session))
        .await
        .expect("the copy ends");
    match ran {
        Err(e @ CopyError::Unusable(_)) => {
            assert!(e.to_string().contains("UIDVALIDITY"), "{e}");
        }
        other => panic!("{other:?}"),
    }
}
