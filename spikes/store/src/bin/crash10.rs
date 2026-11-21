//! Spike 10: kill -9 and write failures at each step of a message's write;
//! after each, the store is checked as it would be at the next start.
//!
//! crash10 <scratch dir>           runs every case and prints a table
//! crash10 child <dir> <from> <n>  (internal) writes messages from..from+n

use owl_spike_store::corpus::Corpus;
use owl_spike_store::store::{STEPS, Store, raw_of};
use std::os::unix::process::{CommandExt, ExitStatusExt};
use std::path::{Path, PathBuf};
use std::process::Command;
use std::time::{Duration, Instant};

fn child(dir: &Path, from: u64, n: u64) {
    let corpus = Corpus::new();
    let mut st = Store::open(dir).expect("open");
    let (mut ok, mut failed) = (0, 0);
    for id in from..from + n {
        let m = corpus.msg(id);
        // One message in 50 is big (an attachment-sized body).
        let pad = if id % 50 == 0 { 300_000 } else { 0 };
        match st.put(id as i64, &raw_of(&m, pad), &m.subject, &m.body) {
            Ok(()) => ok += 1,
            Err(e) => {
                failed += 1;
                eprintln!("put {id}: {e}");
            }
        }
    }
    println!("ok={ok} failed={failed}");
}

fn run(me: &Path, dir: &Path, from: u64, n: u64, env: &[(&str, &str)], fsize: Option<u64>) -> (std::process::ExitStatus, String) {
    let mut c = Command::new(me);
    c.args(["child", dir.to_str().unwrap(), &from.to_string(), &n.to_string()]);
    for (k, v) in env {
        c.env(k, v);
    }
    if let Some(limit) = fsize {
        // SAFETY: setrlimit and signal are async-signal-safe; run in the
        // child between fork and exec.
        unsafe {
            c.pre_exec(move || {
                let r = libc::rlimit { rlim_cur: limit, rlim_max: limit };
                libc::setrlimit(libc::RLIMIT_FSIZE, &r);
                libc::signal(libc::SIGXFSZ, libc::SIG_IGN);
                Ok(())
            });
        }
    }
    let out = c.output().expect("spawn child");
    (out.status, String::from_utf8_lossy(&out.stdout).trim().to_owned() + &String::from_utf8_lossy(&out.stderr).lines().last().map(|l| format!(" [{l}]")).unwrap_or_default())
}

/// Each committed row's bytes hash as written: re-generate them and compare.
fn bytes_match(dir: &Path) -> (u64, u64) {
    let corpus = Corpus::new();
    let st = Store::open(dir).unwrap();
    let mut q = st.db.prepare("SELECT id, sha FROM messages").unwrap();
    let rows: Vec<(i64, String)> = q.query_map([], |r| Ok((r.get(0)?, r.get(1)?))).unwrap().map(Result::unwrap).collect();
    let mut bad = 0;
    for (id, sha) in &rows {
        let pad = if *id % 50 == 0 { 300_000 } else { 0 };
        if owl_spike_store::store::sha(&raw_of(&corpus.msg(*id as u64), pad)) != *sha {
            bad += 1;
        }
    }
    (rows.len() as u64, bad)
}

fn fresh(root: &Path, name: &str) -> PathBuf {
    let d = root.join(name);
    if d.exists() {
        std::fs::remove_dir_all(&d).unwrap();
    }
    d
}

fn main() {
    let args: Vec<String> = std::env::args().collect();
    if args.get(1).map(String::as_str) == Some("child") {
        child(Path::new(&args[2]), args[3].parse().unwrap(), args[4].parse().unwrap());
        return;
    }
    let root = PathBuf::from(&args[1]);
    std::fs::create_dir_all(&root).unwrap();
    let me = std::env::current_exe().unwrap();

    println!("## kill -9 at each step, on the 3rd of 3 messages, then the next start");
    println!("| step | child | rows | tmp removed | orphans swept | missing | bad hash | 5 more after |");
    for step in STEPS {
        let dir = fresh(&root, &format!("crash-{step}"));
        let (st, _) = run(&me, &dir, 1, 3, &[("OWL_CRASH_AT", step), ("OWL_FAULT_ON", "3")], None);
        let killed = st.signal() == Some(libc::SIGKILL);
        let c = Store::open(&dir).unwrap().recover().unwrap();
        let (after, _) = run(&me, &dir, 100, 5, &[], None);
        let c2 = Store::open(&dir).unwrap().recover().unwrap();
        println!(
            "| {step} | {} | {} | {} | {} | {} | {} | {after}, {} rows, {} missing |",
            if killed { "killed" } else { "NOT killed" },
            c.rows, c.tmp_removed, c.orphans_swept, c.missing, c.bad_hash, c2.rows, c2.missing
        );
    }

    println!("\n## \"No space left\" injected at each step of the 3rd message (the writer goes on)");
    println!("| step | child says | rows | tmp left | orphans | missing |");
    for step in &STEPS[..STEPS.len() - 1] {
        let dir = fresh(&root, &format!("enospc-{step}"));
        let (_, out) = run(&me, &dir, 1, 5, &[("OWL_FAIL_AT", step), ("OWL_FAULT_ON", "3")], None);
        let c = Store::open(&dir).unwrap().recover().unwrap();
        println!("| {step} | {out} | {} | {} | {} | {} |", c.rows, c.tmp_removed, c.orphans_swept, c.missing);
    }

    println!("\n## A real write limit from the kernel (RLIMIT_FSIZE: EFBIG on blobs and on SQLite's files)");
    for limit in [200_000u64, 1_000_000, 3_000_000] {
        let dir = fresh(&root, &format!("fsize-{limit}"));
        let (_, out) = run(&me, &dir, 1, 400, &[], Some(limit));
        let c = Store::open(&dir).unwrap().recover().unwrap();
        let (after, _) = run(&me, &dir, 1000, 20, &[], None);
        let c2 = Store::open(&dir).unwrap().recover().unwrap();
        let (rows, bad) = bytes_match(&dir);
        println!(
            "limit {limit} B: child {out}; next start: {} rows, {} tmp removed, {} orphans swept, {} missing, {} bad; then without limit: {after}; {} rows, {} missing; bytes re-hashed: {rows} rows, {bad} differ",
            c.rows, c.tmp_removed, c.orphans_swept, c.missing, c.bad_hash, c2.rows, c2.missing
        );
    }

    println!("\n## SQLite full (max_page_count) after the blob is durable");
    {
        let dir = fresh(&root, "sqlite-full");
        let mut st = Store::open(&dir).unwrap();
        let corpus = Corpus::new();
        st.db.execute_batch("PRAGMA max_page_count=40").unwrap();
        let (mut ok, mut full) = (0, 0);
        for id in 1..300u64 {
            let m = corpus.msg(id);
            match st.put(id as i64, &raw_of(&m, 0), &m.subject, &m.body) {
                Ok(()) => ok += 1,
                Err(_) => full += 1,
            }
        }
        drop(st);
        let c = Store::open(&dir).unwrap().recover().unwrap();
        println!("{ok} written, {full} refused (database full); next start: {} rows, {} orphans swept, {} missing, {} bad", c.rows, c.orphans_swept, c.missing, c.bad_hash);
    }

    println!("\n## kill -9 from outside at random moments, 40 times, on one store");
    {
        let dir = fresh(&root, "random");
        let mut seed = 7u64;
        let mut next = 0u64;
        let (mut swept, mut tmp) = (0, 0);
        let t = Instant::now();
        for _ in 0..40 {
            seed = seed.wrapping_mul(6364136223846793005).wrapping_add(1442695040888963407);
            let wait = 5 + (seed >> 33) % 250;
            let mut c = Command::new(&me);
            c.args(["child", dir.to_str().unwrap(), &next.to_string(), "3000"]);
            let mut ch = c.stdout(std::process::Stdio::null()).stderr(std::process::Stdio::null()).spawn().unwrap();
            std::thread::sleep(Duration::from_millis(wait));
            unsafe { libc::kill(ch.id() as i32, libc::SIGKILL) };
            let _ = ch.wait();
            let r = Store::open(&dir).unwrap().recover().unwrap();
            assert_eq!(r.missing + r.bad_hash, 0, "inconsistent after a kill: {r:?}");
            swept += r.orphans_swept;
            tmp += r.tmp_removed;
            // The next run starts after the highest id written.
            let st = Store::open(&dir).unwrap();
            next = st.db.query_row("SELECT coalesce(max(id), 0) + 1 FROM messages", [], |r| r.get::<_, i64>(0)).unwrap() as u64;
        }
        let (rows, bad) = bytes_match(&dir);
        println!("40 kills in {:.1} s: {rows} rows, all files present and hashing right, {bad} rows whose bytes differ from what was written; {tmp} temp files and {swept} orphans cleaned at the starts", t.elapsed().as_secs_f64());
    }
}
