//! Spike 8: a first copy that keeps to a daily budget and resumes after a
//! crash or the next day without fetching any message twice.
//!
//!   copy --plain HOST:PORT USER PASS | --goa
//!        --store DIR --mailbox BOX --budget-mb N [--day D] [--verify]
//!
//! Read-only on the server: EXAMINE and BODY.PEEK only.
//! OWL_DIE_AT=STEP:N aborts at STEP (tmp|fetchlog|done) of the Nth message.

use hocus_owl_spike_gmail::*;
use std::collections::{HashMap, HashSet};
use std::fs::{self, File, OpenOptions};
use std::io::Write;
use std::path::{Path, PathBuf};

#[derive(serde::Serialize, serde::Deserialize, Default)]
struct State {
    uidvalidity: u64,
    day: String,
    bytes_today: u64,
}

fn append_line(p: &Path, s: &str) -> Res<()> {
    let mut f = OpenOptions::new().create(true).append(true).open(p)?;
    f.write_all(s.as_bytes())?;
    f.write_all(b"\n")?;
    f.sync_all()?;
    Ok(())
}

fn write_sync(p: &Path, b: &[u8]) -> Res<()> {
    let mut f = File::create(p)?;
    f.write_all(b)?;
    f.sync_all()?;
    Ok(())
}

fn die_at(step: &str, n: usize) {
    if let Ok(v) = std::env::var("OWL_DIE_AT") {
        if let Some((s, k)) = v.split_once(':') {
            if s == step && k.parse::<usize>().ok() == Some(n) {
                eprintln!("dying at {step} of message #{n}");
                std::process::abort();
            }
        }
    }
}

fn literal(raw: &[u8]) -> Option<&[u8]> {
    let start = raw.windows(3).position(|w| w == b"}\r\n")?;
    let open = raw[..start].iter().rposition(|&c| c == b'{')?;
    let len: usize = std::str::from_utf8(&raw[open + 1..start]).ok()?.parse().ok()?;
    raw.get(start + 3..start + 3 + len)
}

fn main() -> Res<()> {
    let a: Vec<String> = std::env::args().collect();
    let arg = |k: &str| a.iter().position(|x| x == k).and_then(|i| a.get(i + 1)).cloned();
    let store = PathBuf::from(arg("--store").ok_or("--store")?);
    let mailbox = arg("--mailbox").unwrap_or_else(|| "INBOX".into());
    let budget = arg("--budget-mb").map(|s| s.parse::<u64>().unwrap()).unwrap_or(1500) * 1_000_000;
    let day = arg("--day").unwrap_or_else(|| "day-1".into());
    let verify = a.iter().any(|x| x == "--verify");

    let mut imap = if a.iter().any(|x| x == "--goa") {
        goa::imap()?
    } else {
        let hp = arg("--plain").ok_or("--plain HOST:PORT USER PASS")?;
        let i = a.iter().position(|x| x == "--plain").unwrap();
        let (h, p) = hp.split_once(':').ok_or("HOST:PORT")?;
        let mut c = Imap::connect_plain(h, p.parse()?)?;
        c.login(&a[i + 2], &a[i + 3])?;
        c
    };
    imap.keep_log = false;

    let un = imap.ok(&format!("EXAMINE \"{mailbox}\""))?;
    let uv: u64 = un.iter().find_map(|l| { let t = l.text(); fetch_field(&t, "UIDVALIDITY").and_then(|v| v.trim_end_matches(']').parse().ok()) }).ok_or("no UIDVALIDITY")?;

    let lst = imap.ok("UID FETCH 1:* (RFC822.SIZE)")?;
    let mut sizes: HashMap<u32, u64> = HashMap::new();
    for l in &lst {
        let t = l.text();
        if let (Some(u), Some(s)) = (fetch_field(&t, "UID"), fetch_field(&t, "RFC822.SIZE")) {
            sizes.insert(u.parse()?, s.parse()?);
        }
    }

    let state_p = store.join("state.json");
    let done_p = store.join("done.log");
    let fetch_p = store.join("fetch.log");
    fs::create_dir_all(store.join("tmp"))?;
    fs::create_dir_all(store.join("objects"))?;
    let mut st: State = fs::read(&state_p).ok().and_then(|b| serde_json::from_slice(&b).ok()).unwrap_or_default();
    if st.uidvalidity != 0 && st.uidvalidity != uv {
        return Err(format!("UIDVALIDITY changed ({} → {uv}): a new copy is needed, nothing is deleted", st.uidvalidity).into());
    }
    st.uidvalidity = uv;
    // The day's bytes come from the durable fetch log, not from a state
    // saved now and then: a crash must not reset the budget.
    st.day = day.clone();
    st.bytes_today = fs::read_to_string(&fetch_p).unwrap_or_default().lines().filter_map(|l| {
        let mut w = l.split(' ');
        let (_, len, d) = (w.next()?, w.next()?, w.next()?);
        (d == day).then(|| len.parse::<u64>().ok()).flatten()
    }).sum();

    let mut done: HashMap<u32, String> = HashMap::new();
    for line in fs::read_to_string(&done_p).unwrap_or_default().lines() {
        if let Some((u, h)) = line.split_once(' ') {
            done.insert(u.parse()?, h.to_string());
        }
    }

    if verify {
        // Every message on the server is in the store, whole, and none was
        // fetched twice.
        let mut seen = HashSet::new();
        let mut dups = 0;
        for line in fs::read_to_string(&fetch_p).unwrap_or_default().lines() {
            if line.ends_with("recovered") {
                continue; // taken from disk after a crash, not fetched
            }
            let u: u32 = line.split(' ').next().unwrap().parse()?;
            if !seen.insert(u) {
                dups += 1;
            }
        }
        let mut bad = 0;
        let mut missing = 0;
        for u in sizes.keys() {
            let Some(h) = done.get(u) else { missing += 1; continue };
            let (un, _) = imap.cmd(&format!("UID FETCH {u} BODY.PEEK[]"))?;
            let body = un.iter().find_map(|l| literal(&l.raw).map(|b| b.to_vec())).ok_or("no body")?;
            let on_disk = fs::read(store.join("objects").join(h)).unwrap_or_default();
            if sha256_hex(&body) != *h || sha256_hex(&on_disk) != *h {
                bad += 1;
            }
        }
        let tmp_left = fs::read_dir(store.join("tmp"))?.count();
        println!("{{\"server\":{},\"stored\":{},\"missing\":{missing},\"bad\":{bad},\"fetched_twice\":{dups},\"fetches\":{},\"tmp_left\":{tmp_left}}}", sizes.len(), done.len(), seen.len() + dups);
        return Ok(());
    }

    // Recovery: a message whose fetch completed but was not recorded is
    // taken as it is (its size matches); a partial one is dropped.
    for e in fs::read_dir(store.join("tmp"))? {
        let e = e?;
        let u: u32 = e.file_name().to_string_lossy().parse()?;
        let b = fs::read(e.path())?;
        if let Some(h) = done.get(&u) {
            let obj = store.join("objects").join(h);
            if !obj.exists() { fs::rename(e.path(), obj)?; } else { fs::remove_file(e.path())?; }
        } else if sizes.get(&u) == Some(&(b.len() as u64)) {
            let h = sha256_hex(&b);
            append_line(&fetch_p, &format!("{u} {} {day} recovered", b.len()))?;
            append_line(&done_p, &format!("{u} {h}"))?;
            fs::rename(e.path(), store.join("objects").join(&h))?;
            done.insert(u, h);
            eprintln!("recovered UID {u} without fetching it again");
        } else {
            fs::remove_file(e.path())?;
            eprintln!("dropped a partial UID {u}");
        }
    }

    let mut todo: Vec<u32> = sizes.keys().copied().filter(|u| !done.contains_key(u)).collect();
    todo.sort_unstable_by(|a, b| b.cmp(a)); // newest first
    let mut n = 0;
    for u in todo {
        let size = sizes[&u];
        if st.bytes_today + size > budget {
            fs::write(&state_p, serde_json::to_vec(&st)?)?;
            println!("{{\"stopped\":\"budget\",\"day\":\"{}\",\"bytes_today\":{},\"left\":{}}}", st.day, st.bytes_today, sizes.len() - done.len());
            std::process::exit(3);
        }
        n += 1;
        let (un, _) = imap.cmd(&format!("UID FETCH {u} BODY.PEEK[]"))?;
        let body = un.iter().find_map(|l| literal(&l.raw).map(|b| b.to_vec())).ok_or("no body")?;
        let tmp = store.join("tmp").join(u.to_string());
        write_sync(&tmp, &body)?;
        die_at("tmp", n);
        append_line(&fetch_p, &format!("{u} {} {day}", body.len()))?;
        die_at("fetchlog", n);
        let h = sha256_hex(&body);
        append_line(&done_p, &format!("{u} {h}"))?;
        die_at("done", n);
        let obj = store.join("objects").join(&h);
        if obj.exists() { fs::remove_file(&tmp)?; } else { fs::rename(&tmp, &obj)?; }
        done.insert(u, h);
        st.bytes_today += body.len() as u64;
        if n % 50 == 0 {
            fs::write(&state_p, serde_json::to_vec(&st)?)?;
        }
    }
    fs::write(&state_p, serde_json::to_vec(&st)?)?;
    println!("{{\"stopped\":\"complete\",\"stored\":{},\"bytes_today\":{}}}", done.len(), st.bytes_today);
    Ok(())
}
