//! Spike 10's tests on the product's code (foundations.md, section 3,
//! "Tested by"): kill -9 at each step of a write and at random moments,
//! "no space left" at each step, the kernel's own refusal
//! (`RLIMIT_FSIZE`), SQLite full. After each, the next start finds the
//! store consistent; the account paused at the first refusal.

use std::os::unix::process::ExitStatusExt;
use std::time::Duration;

use owl_store::faults::{Fault, arm};
use owl_store::{Options, Pause, Put, PutError, Step, Store, StoreState};

use crate::common::{Bench, Mail, Writer, account, assert_consistent, blob_files, search};

/// The child the tests below start and kill: writes messages `from..`,
/// says how many it stored and how many were refused.
#[test]
#[ignore = "started by the tests of this file"]
fn writer() {
    let Some(dir) = std::env::var_os("OWL_STORE_DIR") else {
        return;
    };
    let var = |name: &str| std::env::var(name).unwrap();
    let from: u64 = var("OWL_STORE_FROM").parse().unwrap();
    let count: u64 = var("OWL_STORE_COUNT").parse().unwrap();
    let fetch = var("OWL_STORE_FETCH") == "1";
    if let Ok(fault) = std::env::var("OWL_STORE_FAULT") {
        let mut parts = fault.split(':');
        let step = Step::from_name(parts.next().unwrap()).unwrap();
        let fault = match parts.next().unwrap() {
            "kill" => Fault::Kill,
            _ => Fault::NoSpace,
        };
        arm(step, fault, parts.next().unwrap().parse().unwrap());
    }
    // Each mail holds a password, and comes with its verdict (`apart::`).
    let secret = std::env::var("OWL_STORE_SECRET").is_ok();
    let mut store = Store::open(
        std::path::Path::new(&dir),
        &account(&var("OWL_STORE_ACCOUNT")),
        Options::default(),
    )
    .unwrap();
    if secret {
        store.set_apart_version(2).unwrap();
    }
    let (mut stored, mut refused, mut paused) = (0, 0, 0);
    for n in from..from + count {
        let mut mail = Mail::new(n);
        mail.fetch = fetch;
        let mut message = mail.message();
        if secret {
            message.apart = owl_store::Apart {
                reasons: 1,
                version: 2,
            };
        }
        match store.put(&message) {
            Ok(_) => stored += 1,
            Err(PutError::Paused(_)) => paused += 1,
            Err(PutError::Store(_) | PutError::NoSuchMessage(_)) => refused += 1,
        }
    }
    println!(
        "stored={stored} refused={refused} paused={paused} state={}",
        store.state()
    );
}

/// The 3rd of three messages killed at `step`; what the next start finds.
fn killed_at(step: Step, fetch: bool) -> (Bench, crate::common::Consistent) {
    let bench = Bench::new();
    let (status, _) = Writer {
        from: 1,
        count: 3,
        fetch,
        fault: Some(format!("{}:kill:3", step.name())),
        file_size_limit: None,
        bench: &bench,
    }
    .run();
    assert_eq!(
        status.signal(),
        Some(9),
        "{step:?}: the writer was not killed"
    );
    let after = assert_consistent(&bench);
    (bench, after)
}

#[test]
fn kill_at_each_step() {
    for step in Step::ALL {
        let fetch = step == Step::FetchLogged;
        let (bench, after) = killed_at(step, fetch);
        let committed = step == Step::Committed;
        let r = &after.recovered;
        assert_eq!(after.rows, 2 + committed as u64, "{step:?}");
        let tmp_left = matches!(
            step,
            Step::TmpCreated | Step::HalfWritten | Step::Written | Step::FileSynced
        );
        assert_eq!(r.tmp_removed, tmp_left as u64, "{step:?}: {r:?}");
        let orphan = matches!(step, Step::Renamed | Step::DirSynced | Step::InTransaction);
        assert_eq!(r.orphans_swept, orphan as u64, "{step:?}: {r:?}");
        assert_eq!(r.fetch_logged_kept, fetch as u64, "{step:?}: {r:?}");

        // Its index entry came with its row, or neither did.
        let mut store = bench.open();
        let found = search(&store, &Mail::new(3).token(), 10);
        assert_eq!(found.messages, committed as u64, "{step:?}");

        // The store goes on: five more, the killed one among them.
        for n in 3..8 {
            let put = store.put(&Mail::new(n).message()).unwrap();
            assert_eq!(
                matches!(put, Put::Known(_)),
                committed && n == 3,
                "{step:?}"
            );
        }
        drop(store);
        let again = assert_consistent(&bench);
        assert_eq!(again.rows, 7, "{step:?}");
        assert_eq!(again.recovered.orphans_swept, 0, "{step:?}");
    }
}

/// With the fetch log, a blob durable before its message's row is kept for
/// adoption; before its fetch row, it is an orphan like any other.
#[test]
fn a_fetch_logged_blob_is_kept() {
    for (step, kept) in [
        (Step::DirSynced, false),
        (Step::FetchLogged, true),
        (Step::InTransaction, true),
        (Step::Committed, false),
    ] {
        let (bench, after) = killed_at(step, true);
        let r = &after.recovered;
        assert_eq!(r.fetch_logged_kept, kept as u64, "{step:?}: {r:?}");
        assert_eq!(
            r.orphans_swept,
            (step == Step::DirSynced) as u64,
            "{step:?}: {r:?}"
        );
        assert_eq!(
            blob_files(&bench.dir),
            2 + (step != Step::DirSynced) as usize
        );
        // Adopted: stored without being written again.
        let mut store = bench.open();
        store.put(&Mail::new(3).with_fetch().message()).unwrap();
        drop(store);
        let again = assert_consistent(&bench);
        assert_eq!(
            (again.rows, again.recovered.fetch_logged_kept),
            (3, 0),
            "{step:?}"
        );
    }
}

#[test]
fn kill_at_random_moments() {
    let bench = Bench::new();
    // A fixed sequence of waits from 5 to 255 ms, as spike 10's.
    let mut seed = 7u64;
    let mut next = 1;
    let (mut swept, mut tmp) = (0, 0);
    // Rows whose bytes were checked after an earlier kill: nothing rewrites
    // a blob, so later starts only need their file still there.
    let mut checked = 0;
    for round in 0..40 {
        seed = seed
            .wrapping_mul(6364136223846793005)
            .wrapping_add(1442695040888963407);
        let wait = 5 + (seed >> 33) % 250;
        let mut writer = Writer {
            from: next,
            count: 3000,
            fetch: round % 2 == 0,
            fault: None,
            file_size_limit: None,
            bench: &bench,
        }
        .spawn();
        std::thread::sleep(Duration::from_millis(wait));
        writer.child().kill().unwrap();
        writer.child().wait().unwrap();

        // The next start.
        let mut store = bench.open();
        swept += store.recovered().orphans_swept;
        tmp += store.recovered().tmp_removed;
        assert_eq!(std::fs::read_dir(bench.dir.join("tmp")).unwrap().count(), 0);
        let rows = rows_by_n(&bench);
        for (id, n) in &rows {
            if id.0 > checked {
                assert_eq!(
                    store.read_raw(*id).unwrap(),
                    Mail::new(*n).raw,
                    "message {n}"
                );
            } else {
                let hash = owl_store::hash_of(&Mail::new(*n).raw).to_string();
                let path = bench
                    .dir
                    .join("blobs")
                    .join(&hash[..2])
                    .join(format!("{hash}.zst"));
                assert!(path.is_file(), "round {round}: message {n} lost its file");
            }
        }
        checked = rows.iter().map(|(id, _)| id.0).max().unwrap_or(0);
        assert_eq!(
            index_ids(&bench),
            rows.iter().map(|(id, _)| id.0).collect(),
            "round {round}: a message without its index entry, or the reverse"
        );
        next = rows.iter().map(|(_, n)| n + 1).max().unwrap_or(1);
    }
    // And the full check, every blob hashed.
    let after = assert_consistent(&bench);
    assert!(after.rows > 40, "only {} messages in 40 runs", after.rows);
    eprintln!(
        "40 kills: {} rows, {tmp} temporary files and {swept} orphans cleaned",
        after.rows
    );
}

fn index_ids(bench: &Bench) -> std::collections::BTreeSet<i64> {
    let sql = bench.sql();
    let mut s = sql.prepare("SELECT rowid FROM fts_messages").unwrap();
    s.query_map([], |r| r.get(0))
        .unwrap()
        .map(Result::unwrap)
        .collect()
}

fn rows_by_n(bench: &Bench) -> Vec<(owl_types::LocalId, u64)> {
    let sql = bench.sql();
    let mut s = sql.prepare("SELECT id, gm_msgid FROM messages").unwrap();
    s.query_map([], |r| {
        Ok((owl_types::LocalId(r.get(0)?), Mail::n_of(r.get(1)?)))
    })
    .unwrap()
    .map(Result::unwrap)
    .collect()
}

#[test]
fn no_space_at_each_step() {
    let steps = [
        (Step::TmpCreated, false),
        (Step::HalfWritten, false),
        (Step::Written, false),
        (Step::FileSynced, false),
        (Step::Renamed, false),
        (Step::DirSynced, false),
        (Step::FetchLogged, true),
        (Step::InTransaction, false),
    ];
    for (step, fetch) in steps {
        let bench = Bench::new();
        let mut store = bench.open();
        arm(step, Fault::NoSpace, 3);
        let mail = |n| {
            let m = Mail::new(n);
            if fetch { m.with_fetch() } else { m }
        };
        for n in 1..3 {
            store.put(&mail(n).message()).unwrap();
        }
        let refused = store.put(&mail(3).message()).unwrap_err();
        assert!(matches!(refused, PutError::Store(_)), "{step:?}: {refused}");
        assert_eq!(
            store.state(),
            StoreState::Paused(Pause::DiskFull),
            "{step:?}"
        );
        assert_eq!(store.state().to_string(), "paused: disk full");
        // No more blobs once paused.
        let files = blob_files(&bench.dir);
        assert!(matches!(
            store.put(&mail(4).message()),
            Err(PutError::Paused(Pause::DiskFull))
        ));
        assert_eq!(
            blob_files(&bench.dir),
            files,
            "{step:?}: a blob written while paused"
        );
        // The temporary file went at once.
        assert_eq!(
            std::fs::read_dir(bench.dir.join("tmp")).unwrap().count(),
            0,
            "{step:?}"
        );
        // Space is back: the store goes on.
        assert!(store.resume_if_space(), "{step:?}");
        for n in 4..6 {
            store.put(&mail(n).message()).unwrap();
        }
        drop(store);
        let after = assert_consistent(&bench);
        assert_eq!(after.rows, 4, "{step:?}");
        let orphan = matches!(step, Step::Renamed | Step::DirSynced | Step::InTransaction);
        assert_eq!(after.recovered.orphans_swept, orphan as u64, "{step:?}");
        assert_eq!(after.recovered.fetch_logged_kept, fetch as u64, "{step:?}");
    }
}

/// A real refusal from the kernel, on our blobs and SQLite's files alike:
/// the writer stops at the first, leaving at most one orphan.
#[test]
fn a_file_size_limit_pauses_the_writer() {
    for limit in [1_000_000u64, 3_000_000] {
        let bench = Bench::new();
        let (status, said) = Writer {
            from: 1,
            count: 400,
            fetch: false,
            fault: None,
            file_size_limit: Some(limit),
            bench: &bench,
        }
        .run();
        assert!(status.success(), "{limit}: {status:?}");
        eprintln!("RLIMIT_FSIZE {limit}: {said}");
        let field = |name: &str| -> u64 {
            said.split(' ')
                .find_map(|f| f.strip_prefix(&format!("{name}=")))
                .unwrap_or_else(|| panic!("{limit}: the writer said {said:?}"))
                .parse()
                .unwrap()
        };
        let stored = field("stored");
        assert!(stored > 0 && stored < 400, "{limit}: {said}");
        assert_eq!(
            field("refused"),
            1,
            "{limit}: one refusal, then the pause: {said}"
        );
        assert_eq!(field("paused"), 399 - stored, "{limit}: {said}");
        // EFBIG: "disk full" on a blob, a disk error from SQLite.
        assert!(said.contains("state=paused: disk "), "{limit}: {said}");
        let after = assert_consistent(&bench);
        assert_eq!(after.rows, stored, "{limit}");
        assert!(
            after.recovered.orphans_swept <= 1,
            "{limit}: {:?}",
            after.recovered
        );

        // Without the limit, the store goes on, and every byte is right.
        let (_, said) = Writer {
            from: 1_000,
            count: 20,
            fetch: false,
            fault: None,
            file_size_limit: None,
            bench: &bench,
        }
        .run();
        assert!(said.starts_with("stored=20 "), "{limit}: {said}");
        let mut store = bench.open();
        for (id, n) in rows_by_n(&bench) {
            assert_eq!(
                store.read_raw(id).unwrap(),
                Mail::new(n).raw,
                "{limit}: message {n}"
            );
        }
    }
}

#[test]
fn sqlite_full_pauses_the_writer() {
    let bench = Bench::new();
    let mut store = bench.open();
    let pages: u32 = bench
        .sql()
        .query_row("PRAGMA page_count", [], |r| r.get(0))
        .unwrap();
    store.limit_pages(pages + 30).unwrap();
    let mut n = 1;
    let first = loop {
        match store.put(&Mail::new(n).message()) {
            Ok(_) => n += 1,
            Err(e) => break e,
        }
        assert!(n < 10_000, "the database never filled");
    };
    assert!(matches!(first, PutError::Store(_)), "{first}");
    assert_eq!(store.state(), StoreState::Paused(Pause::DiskFull));
    let files = blob_files(&bench.dir);
    for m in n + 1..n + 20 {
        assert!(matches!(
            store.put(&Mail::new(m).message()),
            Err(PutError::Paused(_))
        ));
    }
    assert_eq!(blob_files(&bench.dir), files);
    drop(store);
    let after = assert_consistent(&bench);
    assert_eq!(after.rows, n - 1);
    assert_eq!(after.recovered.orphans_swept, 1);
}
