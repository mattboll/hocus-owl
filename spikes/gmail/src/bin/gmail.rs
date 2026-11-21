//! Spikes 6, 7 and 12 on the test account, through GOA.
//!
//!   gmail caps            capabilities, ENABLE, special-use mailboxes, HIGHESTMODSEQ
//!   gmail setup           the gesture fixtures: two mails sent to itself, one draft
//!   gmail snap NAME       saves the state the gestures change (state dir: OWL_STATE)
//!   gmail diff A B        what changed between two snapshots
//!   gmail draft-replace   replaces the draft through IMAP, as a client would
//!   gmail labels-timing   times UID FETCH 1:* (X-GM-LABELS) on All Mail
//!   gmail token-refresh   two GOA tokens an hour apart, each logging in (no token printed)

use hocus_owl_spike_gmail::*;
use serde_json::{Value, json};
use std::path::PathBuf;
use std::time::{Duration, Instant};

fn state_dir() -> PathBuf {
    let d = PathBuf::from(std::env::var("OWL_STATE").unwrap_or_else(|_| format!("{}/github/hocus-owl-target/spike-data/gmail", std::env::var("HOME").unwrap_or_default())));
    std::fs::create_dir_all(&d).unwrap();
    d
}

fn print_log(i: &Imap) {
    for l in &i.log {
        println!("{l}");
    }
}

/// The messages the spikes look at: subjects starting with "owl-".
fn owl_messages(i: &mut Imap, mailbox: &str) -> Res<Vec<Value>> {
    i.ok(&format!("EXAMINE \"{mailbox}\" (CONDSTORE)"))?;
    let s = i.ok("UID SEARCH SUBJECT \"owl-\"")?;
    let uids: Vec<String> = s.iter().flat_map(|l| l.text().split_whitespace().skip(2).map(str::to_string).collect::<Vec<_>>()).collect();
    if uids.is_empty() {
        return Ok(vec![]);
    }
    let f = i.ok(&format!("UID FETCH {} (X-GM-MSGID X-GM-THRID X-GM-LABELS FLAGS MODSEQ BODY.PEEK[HEADER.FIELDS (SUBJECT)])", uids.join(",")))?;
    Ok(f.iter()
        .filter(|l| l.text().contains(" FETCH ("))
        .map(|l| {
            let t = l.text();
            let subj = t.lines().find(|x| x.to_ascii_lowercase().starts_with("subject:")).unwrap_or("").trim().to_string();
            json!({
                "uid": fetch_field(&t, "UID"), "msgid": fetch_field(&t, "X-GM-MSGID"), "thrid": fetch_field(&t, "X-GM-THRID"),
                "labels": fetch_field(&t, "X-GM-LABELS").map(|s| redact(&s)), "flags": fetch_field(&t, "FLAGS"), "modseq": fetch_field(&t, "MODSEQ"),
                "subject": subj,
            })
        })
        .collect())
}

fn highest_modseq(un: &[Line]) -> Option<String> {
    un.iter().find_map(|l| fetch_field(&l.text(), "HIGHESTMODSEQ").map(|s| s.trim().trim_end_matches(']').to_string()))
}

fn main() -> Res<()> {
    let a: Vec<String> = std::env::args().collect();
    match a.get(1).map(String::as_str) {
        Some("caps") => {
            let mut i = goa::imap()?;
            let _ = i.cmd("CAPABILITY");
            let _ = i.cmd("ENABLE QRESYNC");
            let _ = i.cmd("ENABLE CONDSTORE");
            let _ = i.cmd("LIST \"\" \"*\" RETURN (SPECIAL-USE)");
            let all = special(&mut i, "\\All")?;
            let _ = i.cmd(&format!("SELECT \"{all}\" (CONDSTORE)"));
            let _ = i.cmd("ID (\"name\" \"hocus-owl-spike\")");
            print_log(&i);
        }
        Some("setup") => {
            send_to_self("owl-label-test", "A mail for the phone to label (spike 6).")?;
            send_to_self("owl-snooze-test", "A mail for the phone to snooze (spike 6).")?;
            let mut i = goa::imap()?;
            let drafts = special(&mut i, "\\Drafts")?;
            let id = test_account().unwrap();
            let msg = format!("From: {id}\r\nTo: {id}\r\nSubject: owl-draft-test\r\nMIME-Version: 1.0\r\nContent-Type: text/plain; charset=utf-8\r\n\r\nVersion 1, written through IMAP.\r\n");
            i.append(&drafts, "\\Draft \\Seen", msg.as_bytes())?;
            println!("sent owl-label-test and owl-snooze-test; draft owl-draft-test saved in the drafts mailbox");
        }
        Some("snap") => {
            let name = a.get(2).ok_or("NAME")?;
            let mut i = goa::imap()?;
            i.keep_log = false;
            let all = special(&mut i, "\\All")?;
            let drafts = special(&mut i, "\\Drafts")?;
            let un = i.ok(&format!("EXAMINE \"{all}\" (CONDSTORE)"))?;
            let hm_all = highest_modseq(&un);
            let un = i.ok("EXAMINE \"INBOX\" (CONDSTORE)")?;
            let hm_inbox = highest_modseq(&un);
            let mut boxes = vec![];
            for l in i.ok("LIST \"\" \"*\"")? {
                boxes.push(redact(l.text().trim()));
            }
            let snap = json!({
                "at": std::time::SystemTime::now().duration_since(std::time::UNIX_EPOCH)?.as_secs(),
                "highestmodseq_all": hm_all, "highestmodseq_inbox": hm_inbox,
                "all_mail": owl_messages(&mut i, &all)?,
                "inbox": owl_messages(&mut i, "INBOX")?,
                "drafts": owl_messages(&mut i, &drafts)?,
                "mailboxes": boxes,
            });
            let p = state_dir().join(format!("{name}.json"));
            std::fs::write(&p, serde_json::to_vec_pretty(&snap)?)?;
            println!("{}", serde_json::to_string_pretty(&snap)?);
        }
        Some("diff") => {
            let rd = |n: &str| -> Res<Value> { Ok(serde_json::from_slice(&std::fs::read(state_dir().join(format!("{n}.json")))?)?) };
            let (x, y) = (rd(a.get(2).ok_or("A")?)?, rd(a.get(3).ok_or("B")?)?);
            for k in ["highestmodseq_all", "highestmodseq_inbox"] {
                println!("{k}: {} → {}", x[k], y[k]);
            }
            for k in ["all_mail", "inbox", "drafts"] {
                println!("{k}:\n  before {}\n  after  {}", x[k], y[k]);
            }
            let bx: Vec<&Value> = x["mailboxes"].as_array().unwrap().iter().collect();
            for m in y["mailboxes"].as_array().unwrap() {
                if !bx.contains(&m) {
                    println!("new mailbox: {m}");
                }
            }
        }
        Some("draft-replace") => {
            // What a client does to save a new version: APPEND the new one,
            // then flag the old one \Deleted and UID EXPUNGE it.
            let mut i = goa::imap()?;
            let drafts = special(&mut i, "\\Drafts")?;
            i.ok(&format!("SELECT \"{drafts}\""))?;
            let s = i.ok("UID SEARCH SUBJECT \"owl-draft-test\"")?;
            let old: Vec<String> = s.iter().flat_map(|l| l.text().split_whitespace().skip(2).map(str::to_string).collect::<Vec<_>>()).collect();
            let id = test_account().unwrap();
            let msg = format!("From: {id}\r\nTo: {id}\r\nSubject: owl-draft-test\r\nMIME-Version: 1.0\r\nContent-Type: text/plain; charset=utf-8\r\n\r\nVersion 3, written through IMAP after the phone's edit.\r\n");
            let t = i.append(&drafts, "\\Draft \\Seen", msg.as_bytes())?;
            if !old.is_empty() {
                i.ok(&format!("UID STORE {} +FLAGS (\\Deleted)", old.join(",")))?;
                i.ok(&format!("UID EXPUNGE {}", old.join(",")))?;
            }
            print_log(&i);
            println!("# appended {} ; old UIDs {:?} expunged", redact(&t.text()), old);
        }
        Some("labels-timing") => {
            let mut i = goa::imap()?;
            i.keep_log = false;
            let all = special(&mut i, "\\All")?;
            let un = i.ok(&format!("EXAMINE \"{all}\""))?;
            let exists = un.iter().find_map(|l| l.text().split_whitespace().nth(1).filter(|_| l.text().contains("EXISTS")).map(str::to_string));
            let t = Instant::now();
            let f = i.ok("UID FETCH 1:* (X-GM-LABELS)")?;
            let ms = t.elapsed().as_millis();
            let t2 = Instant::now();
            let g = i.ok("UID FETCH 1:* (FLAGS)")?;
            let ms2 = t2.elapsed().as_millis();
            println!("{{\"exists\":{},\"labels_lines\":{},\"labels_ms\":{ms},\"flags_lines\":{},\"flags_ms\":{ms2}}}", exists.unwrap_or_default(), f.len(), g.len());
        }
        Some("token-refresh") => {
            let id = test_account().ok_or("OWL_TEST_ACCOUNT")?;
            let conn = zbus::blocking::Connection::session()?;
            let acc = goa::find(&conn, &id)?.ok_or("not in GOA")?;
            let wait = Duration::from_secs(a.get(2).map(|s| s.parse().unwrap()).unwrap_or(3700));
            for round in 0..2 {
                let (tok, exp) = goa::token(&conn, &acc.path)?;
                let h = sha256_hex(tok.as_bytes());
                let mut i = Imap::connect_tls("imap.gmail.com", 993)?;
                let ok = i.xoauth2(&id, &tok).is_ok();
                println!("{{\"round\":{round},\"expires_in_s\":{exp},\"token_fingerprint\":\"{}\",\"login_ok\":{ok}}}", &h[..8]);
                if round == 0 {
                    std::thread::sleep(wait);
                }
            }
        }
        _ => eprintln!("gmail caps|setup|snap NAME|diff A B|draft-replace|labels-timing|token-refresh [SECS]"),
    }
    Ok(())
}
