//! Pruning (daily-use.md, section 11.3; #144), the clock the test's: only
//! what had to go is gone. Ended records over 30 days, with their
//! targets; never one not ended, one a Plus tard to come or a draft's
//! version names, the user's trash a kept message's erase reads, an undo
//! apart from its record. The feed over 30 days, its floor refusing older
//! cursors. Drafts sent or deleted, the bytes of sends gone 7 days, the
//! fetch log's old rows, then the files no row names. Never a message;
//! `check` passes after. A kill between a step's commit and its files: the
//! next start's sweep removes them.

use std::collections::BTreeSet;
use std::os::unix::process::ExitStatusExt;
use std::process::{Command, Stdio};
use std::time::Instant;

use owl_store::faults::{Fault, arm};
use owl_store::{
    CopyPhase, DraftFields, NewDraft, NewSend, NewVersion, Pace, PruneAt, PruneCursor, PruneStep,
    Pruned, Reader, RecordId, STEP_ROWS, Step, Store, StoreError, Who,
};
use owl_types::{Actor, AgentsDo, DraftId, DraftMode, SentCopy, Written};

use crate::common::{Bench, Mail, account, blob_files};

const DAY: i64 = 24 * 3600;

fn now() -> i64 {
    std::time::SystemTime::now()
        .duration_since(std::time::UNIX_EPOCH)
        .unwrap()
        .as_secs() as i64
}

fn at(now: i64) -> PruneAt {
    PruneAt {
        now,
        follows: i64::MAX,
    }
}

/// Every step until none is left, each within its rows; what they did.
fn prune(store: &mut Store, at: PruneAt) -> Pruned {
    let mut all = Pruned::default();
    let mut cursor = PruneCursor::default();
    loop {
        match store.prune_step(at, cursor).unwrap() {
            PruneStep::Copying => panic!("the copy runs"),
            PruneStep::Did { pruned, next } => {
                // An undo goes with its record: one more at most.
                assert!(pruned.rows() <= 2 * STEP_ROWS as u64, "{pruned:?}");
                all.add(&pruned);
                match next {
                    Some(next) => cursor = next,
                    None => return all,
                }
            }
        }
    }
}

fn count(bench: &Bench, sql: &str) -> i64 {
    bench.sql().query_row(sql, [], |r| r.get(0)).unwrap()
}

fn ids(bench: &Bench, sql: &str) -> Vec<i64> {
    bench
        .sql()
        .prepare(sql)
        .unwrap()
        .query_map([], |r| r.get(0))
        .unwrap()
        .map(Result::unwrap)
        .collect()
}

fn put(store: &mut Store, n: u64) {
    store.put(&Mail::new(n).with_fetch().message()).unwrap();
}

/// A record of the journal, written as its states are: `at` days ago,
/// on `messages`.
fn record(
    bench: &Bench,
    days_ago: i64,
    kind: &str,
    actor: &str,
    state: &str,
    args: &str,
    messages: &[i64],
) -> i64 {
    let sql = bench.sql();
    sql.execute(
        "INSERT INTO journal (at, actor, origin, kind, args, targets, undo, state)
         VALUES (?1, ?2, 'window', ?3, ?4, '[]', '{}', ?5)",
        rusqlite::params![now() - days_ago * DAY, actor, kind, args, state],
    )
    .unwrap();
    let id = sql.last_insert_rowid();
    for message in messages {
        sql.execute(
            "INSERT INTO journal_targets (record, message, state) VALUES (?1, ?2, 'done')",
            [id, *message],
        )
        .unwrap();
    }
    id
}

fn fields(text: &str) -> DraftFields {
    DraftFields {
        to: vec![owl_store::Person {
            name: None,
            address: "ada2@example.com".to_owned(),
        }],
        subject: "Le rapport".to_owned(),
        text: text.to_owned(),
        ..DraftFields::default()
    }
}

fn new_draft(store: &mut Store) -> DraftId {
    let draft = NewDraft {
        mode: DraftMode::New,
        conversation: None,
        answered: None,
        from: owl_store::Person {
            name: None,
            address: "bob@example.org".to_owned(),
        },
        fields: fields("Bonjour"),
        in_reply_to: None,
        references: Vec::new(),
    };
    let rights = owl_store::Rights {
        account: "Travail",
        agents_on: true,
        agents_do: AgentsDo::Drafts,
        agents_read: &owl_store::Audience::User,
    };
    store
        .create_draft(
            &Who::user(),
            &draft,
            &rights,
            &mut Pace::new(),
            Instant::now(),
        )
        .unwrap()
        .draft
}

fn version(store: &mut Store, draft: DraftId, id: &str, bytes: &[u8], record: Option<i64>) {
    store
        .add_version(
            draft,
            &NewVersion {
                message_id: id,
                bytes,
                words: 1,
                written: Written::Here,
                record: record.map(RecordId),
            },
        )
        .unwrap();
}

/// The draft's send, held: its entry's id.
fn enqueue(store: &mut Store, draft: DraftId, id: &str, bytes: &[u8]) -> i64 {
    let f = fields("Bonjour");
    let recipients = vec!["ada2@example.com".to_owned()];
    // Its own: another entry never shares them.
    let with_bcc = format!("Bcc: x@example.org\r\n{id}");
    store
        .enqueue(
            draft,
            &NewSend {
                fields: &f,
                message_id: id,
                bytes,
                with_bcc: Some(with_bcc.as_bytes()),
                from: "bob@example.org",
                recipients: &recipients,
                sent_copy: SentCopy::ServerSaves,
            },
        )
        .unwrap()
        .0
        .0
}

/// Nothing lost: every message still here, every file a row names good.
fn intact(bench: &Bench, store: &mut Store, messages: i64) {
    assert_eq!(count(bench, "SELECT count(*) FROM messages"), messages);
    let checked = store.check().unwrap();
    assert_eq!(checked.damaged, Vec::new(), "a message lost its file");
    assert_eq!(checked.altered_blobs, 0);
    assert_eq!(checked.messages, messages as u64);
}

#[test]
fn only_ended_records_over_30_days_go_with_their_targets() {
    let bench = Bench::new();
    let mut store = bench.open();
    for n in 1..=5 {
        put(&mut store, n);
    }
    let (m1, m2, m3, m4, m5) = (1, 2, 3, 4, 5);
    let user = "user";
    let mut gone = Vec::new();
    let mut kept = Vec::new();
    // Ended, 40 days ago: done, cancelled, an undo with its record, a
    // refusal left by Laisser.
    gone.push(record(&bench, 40, "archive", user, "done", "{}", &[m1]));
    gone.push(record(
        &bench,
        40,
        "archive",
        user,
        "cancelled",
        "{}",
        &[m1],
    ));
    let undone = record(&bench, 40, "archive", user, "undone", "{}", &[m1]);
    gone.push(undone);
    gone.push(record(
        &bench,
        40,
        "move_to_inbox",
        user,
        "done",
        &format!("{{\"undoes\":{undone}}}"),
        &[m1],
    ));
    gone.push(record(
        &bench,
        40,
        "archive",
        user,
        "refused",
        "{\"dropped\":true}",
        &[m1],
    ));
    // Not ended, however old: a refusal still shown, waiting, checking,
    // recorded, sending.
    for state in ["refused", "waiting", "checking", "recorded", "sending"] {
        kept.push(record(&bench, 40, "archive", user, state, "{}", &[m1]));
    }
    // A Plus tard to come names one.
    let later = record(&bench, 40, "later", user, "done", "{}", &[m2]);
    kept.push(later);
    bench
        .sql()
        .execute(
            "INSERT INTO later (gm_thrid, due, label, record)
             VALUES (1780000000000000002, ?1, 'Plus tard/2026-12-03', ?2)",
            [now() + DAY, later],
        )
        .unwrap();
    // A draft's version names one.
    let uploaded = record(&bench, 40, "save_draft", user, "done", "{}", &[]);
    kept.push(uploaded);
    let before: BTreeSet<i64> = ids(&bench, "SELECT id FROM journal").into_iter().collect();
    let draft = new_draft(&mut store);
    version(
        &mut store,
        draft,
        "v1@example.org",
        b"version one",
        Some(uploaded),
    );
    // What making the draft recorded, if anything: recent, kept.
    kept.extend(
        ids(&bench, "SELECT id FROM journal")
            .into_iter()
            .filter(|id| !before.contains(id)),
    );
    // The user's trash, a kept message's last gesture: its erase reads it.
    kept.push(record(&bench, 40, "trash", user, "done", "{}", &[m2]));
    // A gesture before a trash goes; the trash and what came after stay.
    gone.push(record(&bench, 40, "archive", user, "done", "{}", &[m3]));
    kept.push(record(&bench, 40, "trash", user, "done", "{}", &[m3]));
    kept.push(record(
        &bench,
        40,
        "move_to_inbox",
        user,
        "done",
        "{}",
        &[m3],
    ));
    // An undo pair split by the 30 days: both stay.
    let split = record(&bench, 40, "archive", user, "undone", "{}", &[m4]);
    kept.push(split);
    kept.push(record(
        &bench,
        10,
        "move_to_inbox",
        user,
        "done",
        &format!("{{\"undoes\":{split}}}"),
        &[m4],
    ));
    // Ten days ago: stays.
    kept.push(record(&bench, 10, "archive", user, "done", "{}", &[m4]));
    // A message erased, its id above every message's: stays, so the id is
    // never given again.
    kept.push(record(&bench, 40, "trash", user, "done", "{}", &[999]));
    // The newest record, ended long ago: stays, its id never given again.
    kept.push(record(
        &bench,
        40,
        "archive",
        "agent:secretaire",
        "done",
        "{}",
        &[m5],
    ));

    let pruned = prune(&mut store, at(now()));
    assert_eq!(pruned.records, gone.len() as u64, "{pruned:?}");
    let left: BTreeSet<i64> = ids(&bench, "SELECT id FROM journal").into_iter().collect();
    assert_eq!(left, kept.iter().copied().collect::<BTreeSet<_>>());
    for id in &gone {
        assert_eq!(
            count(
                &bench,
                &format!("SELECT count(*) FROM journal_targets WHERE record = {id}")
            ),
            0,
            "record {id}'s targets"
        );
    }
    intact(&bench, &mut store, 5);
    // A second pass finds nothing more.
    assert_eq!(prune(&mut store, at(now())).records, 0);
}

#[test]
fn the_feed_over_30_days_goes_and_its_floor_refuses_older_cursors() {
    let bench = Bench::new();
    let mut store = bench.open();
    for n in 1..=12 {
        put(&mut store, n);
    }
    let last = store.last_seq().unwrap();
    assert!(last >= 12);
    // All but the last three entries are 40 days old.
    bench
        .sql()
        .execute(
            "UPDATE changes SET at = ?1 WHERE seq <= ?2",
            [now() - 40 * DAY, last - 3],
        )
        .unwrap();
    let old = count(
        &bench,
        "SELECT count(*) FROM changes WHERE at < unixepoch() - 86400",
    );

    // What the background process still follows stays.
    let followed = PruneAt {
        follows: last - 6,
        ..at(now())
    };
    let first = prune(&mut store, followed);
    assert_eq!(store.feed_floor().unwrap(), last - 6);
    assert!(first.changes > 0);
    let second = prune(&mut store, at(now()));
    assert_eq!(first.changes + second.changes, old as u64);
    assert_eq!(store.feed_floor().unwrap(), last - 3);
    assert_eq!(store.last_seq().unwrap(), last);
    assert_eq!(
        ids(&bench, "SELECT seq FROM changes"),
        [last - 2, last - 1, last]
    );

    // A cursor below the floor is too old; at it, the rest reads.
    assert!(matches!(
        store.changes_since(last - 4, 100),
        Err(StoreError::FeedPruned { .. })
    ));
    assert_eq!(store.changes_since(last - 3, 100).unwrap().len(), 3);
    let reader = Reader::open(&bench.dir, &bench.account).unwrap();
    assert!(matches!(
        reader.changes_since(0, 100),
        Err(StoreError::FeedPruned { .. })
    ));
    assert_eq!(reader.last_seq().unwrap(), last);

    // Every entry old: the newest stays, and the feed goes on from it.
    bench
        .sql()
        .execute("UPDATE changes SET at = ?1", [now() - 40 * DAY])
        .unwrap();
    prune(&mut store, at(now()));
    assert_eq!(ids(&bench, "SELECT seq FROM changes"), [last]);
    put(&mut store, 13);
    assert!(store.last_seq().unwrap() > last);
    intact(&bench, &mut store, 13);
}

#[test]
fn drafts_sent_or_deleted_and_old_sends_lose_their_rows_and_bytes() {
    let bench = Bench::new();
    let mut store = bench.open();
    for n in 1..=3 {
        put(&mut store, n);
    }
    let blobs_of = |bench: &Bench, draft: DraftId| -> Vec<String> {
        let sql = bench.sql();
        let mut out: Vec<String> = Vec::new();
        for table in ["draft_versions", "draft_attachments"] {
            let mut s = sql
                .prepare(&format!("SELECT blob FROM {table} WHERE draft = ?1"))
                .unwrap();
            out.extend(
                s.query_map([draft.0], |r| r.get::<_, String>(0))
                    .unwrap()
                    .map(Result::unwrap),
            );
        }
        out
    };
    let exists = |hash: &str| {
        bench
            .dir
            .join("blobs")
            .join(&hash[..2])
            .join(format!("{hash}.zst"))
            .is_file()
    };
    // Sent 40 days ago, its entry sent 8 days ago: its versions and files
    // go, its row stays (the entry's conversation reads it), the entry's
    // bytes go and its row stays.
    let sent = new_draft(&mut store);
    store
        .attach(
            &Actor::User,
            sent,
            "devis.pdf",
            "application/pdf",
            b"%PDF devis",
        )
        .unwrap();
    version(
        &mut store,
        sent,
        "sent-v1@example.org",
        b"sent version",
        None,
    );
    let sent_entry = enqueue(&mut store, sent, "sent-1@example.org", b"the sent bytes");
    let sent_blobs = blobs_of(&bench, sent);
    // Deleted 40 days ago, a version holding the same bytes as a message
    // (not its copy on the server: another Message-ID): the
    // draft goes whole, the file stays (the message names it).
    let deleted = new_draft(&mut store);
    let shared = Mail::new(2).raw;
    version(&mut store, deleted, "shared@example.org", &shared, None);
    let shared_hash = owl_store::hash_of(&shared).to_string();
    // Deleted 10 days ago: stays.
    let recent = new_draft(&mut store);
    // Refused 40 days ago: its entry stays whole.
    let refused = new_draft(&mut store);
    let refused_entry = enqueue(
        &mut store,
        refused,
        "refused-1@example.org",
        b"refused bytes",
    );
    // Sent 3 days ago: its bytes stay.
    let lately = new_draft(&mut store);
    let lately_entry = enqueue(&mut store, lately, "lately-1@example.org", b"lately bytes");
    // Alive, its versions: the first its base, the second replaced, the
    // third the newest, all 40 days old.
    let alive = new_draft(&mut store);
    for (n, bytes) in [
        (1, &b"alive one"[..]),
        (2, b"alive two"),
        (3, b"alive three"),
    ] {
        version(
            &mut store,
            alive,
            &format!("alive-v{n}@example.org"),
            bytes,
            None,
        );
    }
    let sql = bench.sql();
    let long_ago = now() - 40 * DAY;
    sql.execute(
        "UPDATE drafts SET state = 'sent', saved_at = ?2 WHERE id = ?1",
        [sent.0, long_ago],
    )
    .unwrap();
    sql.execute(
        "UPDATE drafts SET state = 'discarded', saved_at = ?2 WHERE id = ?1",
        [deleted.0, long_ago],
    )
    .unwrap();
    sql.execute(
        "UPDATE drafts SET state = 'discarded', saved_at = ?2 WHERE id = ?1",
        [recent.0, now() - 10 * DAY],
    )
    .unwrap();
    for (entry, state, ago) in [
        (sent_entry, "sent", 8),
        (refused_entry, "rejected", 40),
        (lately_entry, "sent", 3),
    ] {
        sql.execute(
            "UPDATE outbox SET state = ?2, held_at = ?3, sent_at = ?3 WHERE id = ?1",
            rusqlite::params![entry, state, now() - ago * DAY],
        )
        .unwrap();
    }
    sql.execute(
        "UPDATE draft_versions SET saved_at = ?2, gm_msgid = 77 + number,
                state = CASE number WHEN 3 THEN 'on_server' ELSE 'replaced' END
         WHERE draft = ?1",
        [alive.0, long_ago],
    )
    .unwrap();
    sql.execute(
        "UPDATE drafts SET base_gm_msgid = 78 WHERE id = ?1",
        [alive.0],
    )
    .unwrap();
    let entry_blobs: Vec<String> = ids_text(
        &bench,
        &format!(
            "SELECT blob FROM outbox WHERE id = {sent_entry} UNION SELECT blob_with_bcc FROM outbox WHERE id = {sent_entry}"
        ),
    );
    let alive_two = ids_text(
        &bench,
        &format!(
            "SELECT blob FROM draft_versions WHERE draft = {} AND number = 2",
            alive.0
        ),
    );

    let pruned = prune(&mut store, at(now()));
    assert_eq!(
        (pruned.drafts, pruned.versions, pruned.sends),
        (2, 1, 1),
        "{pruned:?}"
    );
    let drafts: BTreeSet<i64> = ids(&bench, "SELECT id FROM drafts").into_iter().collect();
    assert_eq!(
        drafts,
        [sent.0, recent.0, refused.0, lately.0, alive.0]
            .into_iter()
            .collect()
    );
    assert!(blobs_of(&bench, sent).is_empty());
    for hash in sent_blobs.iter().chain(&entry_blobs).chain(&alive_two) {
        assert!(!exists(hash), "{hash} stays");
    }
    assert!(exists(&shared_hash), "a message's bytes went");
    assert_eq!(
        ids(
            &bench,
            &format!(
                "SELECT number FROM draft_versions WHERE draft = {} ORDER BY number",
                alive.0
            )
        ),
        [1, 3]
    );
    let entries = |id: i64| {
        count(
            &bench,
            &format!(
                "SELECT (blob IS NOT NULL) + (blob_with_bcc IS NOT NULL) FROM outbox WHERE id = {id}"
            ),
        )
    };
    assert_eq!(
        (
            entries(sent_entry),
            entries(refused_entry),
            entries(lately_entry)
        ),
        (0, 2, 2)
    );
    let entry = store
        .outbox_entry(owl_types::OutboxId(sent_entry))
        .unwrap()
        .unwrap();
    assert_eq!(
        (entry.blob, entry.message_id.as_str()),
        (None, "sent-1@example.org")
    );
    assert_eq!(
        pruned.blobs,
        (sent_blobs.len() + entry_blobs.len() + alive_two.len()) as u64
    );
    assert!(pruned.bytes > 0);
    intact(&bench, &mut store, 3);
    // Nothing left for the sweep: every file went, or a row names it.
    drop(store);
    let mut store = bench.open();
    assert_eq!(store.recovered().orphans_swept, 0);
    intact(&bench, &mut store, 3);
}

fn ids_text(bench: &Bench, sql: &str) -> Vec<String> {
    bench
        .sql()
        .prepare(sql)
        .unwrap()
        .query_map([], |r| r.get(0))
        .unwrap()
        .map(Result::unwrap)
        .collect()
}

#[test]
fn the_fetch_log_s_rows_go_after_48_hours_when_a_message_holds_their_bytes() {
    let bench = Bench::new();
    let mut store = bench.open();
    for n in 1..=4 {
        put(&mut store, n);
    }
    let now = now();
    let sql = bench.sql();
    let day = |ago: i64| -> String {
        sql.query_row(
            "SELECT date(?1, 'unixepoch', 'localtime')",
            [now - ago * DAY],
            |r| r.get(0),
        )
        .unwrap()
    };
    // Three days old, two of them; today's, two.
    sql.execute("UPDATE fetches SET day = ?1 WHERE uid <= 2", [day(3)])
        .unwrap();
    sql.execute("UPDATE fetches SET day = ?1 WHERE uid > 2", [day(0)])
        .unwrap();
    // Bytes no message names yet, old: kept, to be adopted at start.
    let orphan = "ab".repeat(32);
    sql.execute(
        "INSERT INTO fetches (mailbox, uidvalidity, uid, size, blob, day)
         VALUES ('[Gmail]/All Mail', 7, 99, 10, ?1, ?2)",
        [orphan.as_str(), day(5).as_str()],
    )
    .unwrap();
    let pruned = prune(&mut store, at(now));
    assert_eq!((pruned.fetches, pruned.blobs), (2, 0), "{pruned:?}");
    assert_eq!(
        ids(&bench, "SELECT uid FROM fetches ORDER BY uid"),
        [3, 4, 99]
    );
    intact(&bench, &mut store, 4);
}

#[test]
fn nothing_is_pruned_while_the_first_copy_runs() {
    let bench = Bench::new();
    let mut store = bench.open();
    put(&mut store, 1);
    record(&bench, 40, "archive", "user", "done", "{}", &[1]);
    record(&bench, 40, "archive", "user", "done", "{}", &[1]);
    let mut state = store.sync_state().unwrap();
    state.phase = CopyPhase::Recent;
    store.set_sync_state(&state).unwrap();
    assert_eq!(
        store.prune_step(at(now()), PruneCursor::default()).unwrap(),
        PruneStep::Copying
    );
    state.phase = CopyPhase::Done;
    store.set_sync_state(&state).unwrap();
    assert_eq!(prune(&mut store, at(now())).records, 1);
}

/// The child the kill test starts: prunes the store, killed at the first
/// step's files.
#[test]
#[ignore = "started by the tests of this file"]
fn pruner() {
    let Some(dir) = std::env::var_os("OWL_PRUNE_DIR") else {
        return;
    };
    let now: i64 = std::env::var("OWL_PRUNE_NOW").unwrap().parse().unwrap();
    let mut store = Store::open(
        std::path::Path::new(&dir),
        &account("travail"),
        owl_store::Options::default(),
    )
    .unwrap();
    arm(Step::Prune, Fault::Kill, 1);
    prune(&mut store, at(now));
}

#[test]
fn a_kill_between_a_step_and_its_files_leaves_them_to_the_sweep() {
    let bench = Bench::new();
    let mut store = bench.open();
    put(&mut store, 1);
    // Two sends 8 days gone: their bytes are the first step that frees
    // files.
    let mut freed = BTreeSet::new();
    for n in 1..=2 {
        let draft = new_draft(&mut store);
        let entry = enqueue(
            &mut store,
            draft,
            &format!("s{n}@example.org"),
            format!("bytes {n}").as_bytes(),
        );
        bench
            .sql()
            .execute(
                "UPDATE outbox SET state = 'sent', sent_at = ?2 WHERE id = ?1",
                [entry, now() - 8 * DAY],
            )
            .unwrap();
        freed.extend(ids_text(
            &bench,
            &format!("SELECT blob FROM outbox WHERE id = {entry} UNION SELECT blob_with_bcc FROM outbox WHERE id = {entry}"),
        ));
    }
    let files = blob_files(&bench.dir);
    drop(store);

    let status = Command::new(std::env::current_exe().unwrap())
        .args(["prune::pruner", "--exact", "--ignored", "--nocapture"])
        .env_clear()
        .envs(bench.sandbox.vars())
        .env("OWL_PRUNE_DIR", &bench.dir)
        .env("OWL_PRUNE_NOW", now().to_string())
        .stdout(Stdio::null())
        .stderr(Stdio::null())
        .status()
        .unwrap();
    assert_eq!(status.signal(), Some(9), "{status:?}");
    // The step committed, its files still there.
    assert_eq!(
        count(&bench, "SELECT count(*) FROM outbox WHERE blob IS NULL"),
        2
    );
    assert_eq!(blob_files(&bench.dir), files);

    let mut store = bench.open();
    assert_eq!(store.recovered().orphans_swept, freed.len() as u64);
    assert_eq!(blob_files(&bench.dir), files - freed.len());
    intact(&bench, &mut store, 1);
}

/// Pruning's budget (section 11.3): spike 9's corpus, a year of records
/// (100,000, an undo in fifty, a trash in two hundred) and of the change
/// feed (2 million entries): each step under 50 ms, the whole pass under
/// a minute. A benchmark, run on purpose, on a quiet machine:
///
/// ```sh
/// OWL_BUDGET_MESSAGES=150000 taskset -c 0-3 cargo nextest run -p owl-store \
///     prune::budget --run-ignored only --no-capture
/// ```
#[test]
#[ignore = "a benchmark, run on purpose"]
fn budget() {
    let n: i64 = std::env::var("OWL_BUDGET_MESSAGES")
        .ok()
        .and_then(|v| v.parse().ok())
        .unwrap_or(150_000);
    let bench = Bench::new();
    let corpus = crate::corpus::Corpus::new();
    let (mut store, built) = crate::search::spike_9_store(&bench, &corpus, n as u64);
    let now = now();
    let year = 365 * DAY;
    let mut sql = bench.sql();
    let tx = sql.transaction().unwrap();
    {
        let mut record = tx
            .prepare(
                "INSERT INTO journal (at, actor, origin, kind, args, targets, undo, state)
                 VALUES (?1, 'user', 'window', ?2, ?3, '[]', '{}', ?4)",
            )
            .unwrap();
        let mut target = tx
            .prepare("INSERT OR IGNORE INTO journal_targets (record, message, state) VALUES (?1, ?2, 'done')")
            .unwrap();
        let mut rng = crate::corpus::Rng::new(7);
        let mut undone = None;
        for i in 0..100_000_i64 {
            let at = now - year + i * (year / 100_000);
            let (kind, args, state) = match (i % 200, i % 50, undone.take()) {
                (_, _, Some(record)) => {
                    ("move_to_inbox", format!("{{\"undoes\":{record}}}"), "done")
                }
                (0, _, None) => ("trash", "{}".to_owned(), "done"),
                (_, 0, None) => ("archive", "{}".to_owned(), "undone"),
                _ => ("mark_read", "{}".to_owned(), "done"),
            };
            record
                .execute(rusqlite::params![at, kind, args, state])
                .unwrap();
            let id = tx.last_insert_rowid();
            if state == "undone" {
                undone = Some(id);
            }
            for _ in 0..1 + rng.below(3) {
                target
                    .execute([id, 1 + rng.below(n as u64) as i64])
                    .unwrap();
            }
        }
    }
    tx.execute(
        "WITH RECURSIVE c (i) AS (SELECT 1 UNION ALL SELECT i + 1 FROM c WHERE i < 2000000)
         INSERT INTO changes (what, message, at)
         SELECT 'place', 1 + i % ?1, ?2 + i * (?3 / 2000000) FROM c",
        rusqlite::params![n, now - year, year],
    )
    .unwrap();
    // The corpus's own entries came first: a year old too (the feed is in
    // the order of time).
    tx.execute(
        "UPDATE changes SET at = ?1 WHERE at > ?2",
        rusqlite::params![now - year - 1, now - DAY],
    )
    .unwrap();
    tx.commit().unwrap();
    drop(sql);
    println!(
        "{n} messages in {:.1} s, then 100,000 records and 2,000,000 feed entries",
        built.as_secs_f64()
    );

    let started = Instant::now();
    let mut times: std::collections::BTreeMap<&str, Vec<std::time::Duration>> =
        std::collections::BTreeMap::new();
    let mut all = Pruned::default();
    let mut cursor = PruneCursor::default();
    loop {
        let step = Instant::now();
        let PruneStep::Did { pruned, next } = store.prune_step(at(now), cursor).unwrap() else {
            panic!("the copy runs");
        };
        let kind = if pruned.records > 0 {
            "records"
        } else if pruned.changes > 0 {
            "feed"
        } else if pruned.rows() > 0 {
            "other"
        } else {
            "none left"
        };
        times.entry(kind).or_default().push(step.elapsed());
        all.add(&pruned);
        match next {
            Some(next) => cursor = next,
            None => break,
        }
    }
    let pass = started.elapsed();
    let ms = |d: std::time::Duration| d.as_secs_f64() * 1e3;
    let mut max = std::time::Duration::ZERO;
    for (kind, times) in &mut times {
        times.sort();
        max = max.max(*times.last().unwrap());
        println!(
            "{kind}: {} steps, p50 {:.1} ms, p99 {:.1} ms, max {:.1} ms",
            times.len(),
            ms(times[times.len() / 2]),
            ms(times[times.len() * 99 / 100]),
            ms(*times.last().unwrap()),
        );
    }
    println!("the pass: {:.1} s; {all:?}", pass.as_secs_f64());
    assert!(all.records > 80_000 && all.changes > 1_800_000, "{all:?}");
    assert!(
        max < std::time::Duration::from_millis(50),
        "a step took {max:?}"
    );
    assert!(
        pass < std::time::Duration::from_secs(60),
        "the pass took {pass:?}"
    );
}
