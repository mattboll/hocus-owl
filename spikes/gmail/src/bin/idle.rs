//! Spike 8: IDLE on the test account's inbox for a day. A mail is sent to
//! itself every OWL_IDLE_EVERY seconds (1200 by default); the delay between
//! the send and IDLE's notice is logged, with every reconnection, error and
//! suspend. One JSON line per event in OWL_IDLE_LOG; no address, no token.

use hocus_owl_spike_gmail::*;
use std::io::Write;
use std::sync::{Arc, Mutex};
use std::time::{Duration, Instant, SystemTime, UNIX_EPOCH};

fn now_ms() -> u128 {
    SystemTime::now().duration_since(UNIX_EPOCH).unwrap().as_millis()
}

fn log(line: serde_json::Value) {
    let p = std::env::var("OWL_IDLE_LOG").unwrap_or_else(|_| format!("{}/github/hocus-owl-target/spike-data/gmail/idle.jsonl", std::env::var("HOME").unwrap_or_default()));
    let mut f = std::fs::OpenOptions::new().create(true).append(true).open(p).unwrap();
    let mut v = line;
    v["t"] = serde_json::json!(now_ms() as u64);
    writeln!(f, "{}", redact(&v.to_string())).unwrap();
}

fn main() {
    let every = Duration::from_secs(std::env::var("OWL_IDLE_EVERY").ok().and_then(|s| s.parse().ok()).unwrap_or(1200));
    let sent: Arc<Mutex<Vec<u128>>> = Arc::default();
    {
        let sent = sent.clone();
        std::thread::spawn(move || loop {
            let ms = now_ms();
            match send_to_self(&format!("owl-idle {ms}"), "Spike 8: IDLE's delay.") {
                Ok(()) => {
                    sent.lock().unwrap().push(ms);
                    log(serde_json::json!({"kind":"sent","id":ms as u64,"send_ms":(now_ms()-ms) as u64}));
                }
                Err(e) => log(serde_json::json!({"kind":"send_error","msg":e.to_string()})),
            }
            std::thread::sleep(every);
        });
    }
    let mut backoff = 5;
    loop {
        let session = Instant::now();
        let r = (|| -> Res<()> {
            let mut i = goa::imap()?;
            i.keep_log = false;
            let sel = i.ok("SELECT \"INBOX\"")?;
            let count = |ls: &[Line]| ls.iter().filter_map(|l| { let t = l.text(); if t.contains(" EXISTS") { t.split_whitespace().nth(1)?.parse::<u32>().ok() } else { None } }).last();
            let mut exists = count(&sel).unwrap_or(0);
            log(serde_json::json!({"kind":"connected"}));
            // A mail that arrived while disconnected is matched now.
            if exists > 0 {
                let f = i.ok(&format!("FETCH {}:{exists} (BODY.PEEK[HEADER.FIELDS (SUBJECT)])", exists.saturating_sub(4).max(1)))?;
                let mut s = sent.lock().unwrap();
                for l in f {
                    let t = l.text();
                    if let Some(p) = t.find("owl-idle ") {
                        let id: u128 = t[p + 9..].split_whitespace().next().unwrap_or("0").parse().unwrap_or(0);
                        if let Some(pos) = s.iter().position(|x| *x == id) {
                            s.remove(pos);
                            log(serde_json::json!({"kind":"arrived","id":id as u64,"delay_ms":(now_ms() - id) as u64,"via":"reconnect"}));
                        }
                    }
                }
            }
            backoff = 5;
            loop {
                // Reconnect with a fresh token from GOA every 50 minutes.
                if session.elapsed() > Duration::from_secs(3000) {
                    log(serde_json::json!({"kind":"reconnect","why":"fresh token"}));
                    return Ok(());
                }
                let wall0 = SystemTime::now();
                let mono0 = Instant::now();
                let got = i.idle_once(Duration::from_secs(1500))?;
                let gap = SystemTime::now().duration_since(wall0).unwrap_or_default().as_secs_f64() - mono0.elapsed().as_secs_f64();
                if gap > 30.0 {
                    log(serde_json::json!({"kind":"suspend","seconds":gap as u64}));
                }
                let noticed = now_ms();
                if let Some(n) = count(&got).filter(|n| *n > exists) {
                    let f = i.ok(&format!("FETCH {}:{n} (BODY.PEEK[HEADER.FIELDS (SUBJECT)])", exists + 1))?;
                    exists = n;
                    let mut s = sent.lock().unwrap();
                    for l in f {
                        let t = l.text();
                        if let Some(p) = t.find("owl-idle ") {
                            let id: u128 = t[p + 9..].split_whitespace().next().unwrap_or("0").parse().unwrap_or(0);
                            if let Some(pos) = s.iter().position(|x| *x == id) {
                                s.remove(pos);
                                log(serde_json::json!({"kind":"arrived","id":id as u64,"delay_ms":(noticed - id) as u64}));
                            }
                        }
                    }
                } else if let Some(n) = count(&got) {
                    exists = n;
                } else if got.is_empty() {
                    log(serde_json::json!({"kind":"idle_renewed"}));
                }
            }
        })();
        if let Err(e) = r {
            log(serde_json::json!({"kind":"error","msg":e.to_string()}));
            std::thread::sleep(Duration::from_secs(backoff));
            backoff = (backoff * 2).min(300);
        }
    }
}
