//! Pruning in the background process (daily-use.md, section 11.2; #144):
//! a pass at its time (the test's: `OWL_TEST_PRUNE`), on the store's
//! writer, never a message; the log counts it by table, `hocus-owl status`
//! says it; `hocus-owl check` passes after; a `changes` cursor from before
//! the pruned feed is too old.

use std::time::{Duration, Instant, SystemTime, UNIX_EPOCH};

use owl_link::CallError;
use owl_types::Origin;

use crate::common::{Bench, WAIT, account, id};

const DAY: i64 = 24 * 3600;

fn now() -> i64 {
    SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .unwrap()
        .as_secs() as i64
}

/// The store as it would be after 40 days: three records done then, a
/// newer one, and the change feed of then.
fn forty_days_on(bench: &Bench) -> i64 {
    let sql =
        rusqlite::Connection::open(bench.store_dir("travail").join(owl_store::DATABASE)).unwrap();
    for (days, message) in [(40, 1), (40, 2), (40, 3), (1, 1)] {
        sql.execute(
            "INSERT INTO journal (at, actor, origin, kind, args, targets, undo, state)
             VALUES (?1, 'user', 'window', 'mark_read', '{}', '[]', '{}', 'done')",
            [now() - days * DAY],
        )
        .unwrap();
        let record = sql.last_insert_rowid();
        sql.execute(
            "INSERT INTO journal_targets (record, message, state) VALUES (?1, ?2, 'done')",
            [record, message],
        )
        .unwrap();
    }
    sql.execute("UPDATE changes SET at = ?1", [now() - 40 * DAY])
        .unwrap();
    sql.query_row("SELECT count(*) FROM changes", [], |r| r.get(0))
        .unwrap()
}

fn status_words(bench: &Bench) -> String {
    let out = bench
        .sandbox
        .ours("hocus-owl")
        .arg("status")
        .output()
        .expect("hocus-owl runs");
    assert!(out.status.success());
    String::from_utf8_lossy(&out.stdout).into_owned()
}

#[tokio::test(flavor = "current_thread")]
async fn a_pass_at_its_time_prunes_no_message_and_status_says_it() {
    let bench = Bench::new();
    bench.configure(&[account("travail", "Travail")]);
    bench.seed("travail", 3);
    let feed = forty_days_on(&bench);
    assert!(feed >= 3);
    let asked = Instant::now();
    let daemon = bench.start_with(&[("OWL_TEST_PRUNE", "700,3600000")]).await;
    daemon.logged("pruned").await;
    let took = asked.elapsed();
    assert!(took >= Duration::from_millis(700), "pruned after {took:?}");
    let log = daemon.log();
    let line = log.lines().find(|l| l.contains("pruned")).unwrap();
    assert!(
        line.contains("records=3") && line.contains("account=travail"),
        "{line}"
    );

    let user = daemon.connect(Origin::Cli, None).await;
    let status = user.status().await.unwrap();
    let pruned = status.accounts[0].pruned.clone().expect("the pass said");
    assert_eq!((pruned.records, pruned.drafts), (3, 0));
    // Every old entry, but the newest when no entry came since the start:
    // the feed goes on from it.
    let feed = feed as u64;
    assert!(
        (feed - 1..=feed).contains(&pruned.changes),
        "{} of {feed}",
        pruned.changes
    );
    assert!(
        status_words(&bench).contains("Pruned under an hour ago: 3 records, 0 drafts, 0 B."),
        "{}",
        status_words(&bench)
    );
    let checked = user.check(id("travail")).await.unwrap();
    assert_eq!((checked.messages, checked.damaged.len()), (3, 0));

    // A cursor from before the floor: too old, in the MCP's words.
    let Err(CallError::Answer(problem)) = user
        .changes(Some("travail"), Some("travail:1".to_owned()))
        .await
    else {
        panic!("a pruned cursor was read");
    };
    assert_eq!(problem.code, "old_cursor");
    let fresh = user.changes(Some("travail"), None).await.unwrap();
    let after = user
        .changes(Some("travail"), Some(fresh.cursor))
        .await
        .unwrap();
    assert!(after.changes.is_empty());
    // One pass a day: nothing more meanwhile.
    tokio::time::sleep(WAIT / 10).await;
    assert_eq!(
        daemon.log().matches("pruned").count(),
        1,
        "{}",
        daemon.log()
    );
}
