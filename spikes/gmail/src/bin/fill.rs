//! Fills a mailbox with generated mail through IMAP APPEND (no SMTP: Gmail
//! limits sending to a few hundred a day; APPEND only uses storage).
//!
//!   fill --plain HOST:PORT USER PASS | --goa   --mailbox BOX --count N
//!        [--min-kb A --max-kb B] [--pause-ms P]

use hocus_owl_spike_gmail::*;
use rand::Rng;
use std::time::Duration;

const WORDS: &[&str] = &["devis", "réunion", "facture", "été", "projet", "livraison", "planning", "maquette", "Œuvre", "lundi", "review", "meeting", "invoice", "deploy", "release", "draft", "notes", "budget"];

fn main() -> Res<()> {
    let a: Vec<String> = std::env::args().collect();
    let arg = |k: &str| a.iter().position(|x| x == k).and_then(|i| a.get(i + 1)).cloned();
    let mailbox = arg("--mailbox").unwrap_or_else(|| "INBOX".into());
    let count: usize = arg("--count").ok_or("--count")?.parse()?;
    let min_kb: usize = arg("--min-kb").map(|s| s.parse().unwrap()).unwrap_or(1);
    let max_kb: usize = arg("--max-kb").map(|s| s.parse().unwrap()).unwrap_or(8);
    let pause = Duration::from_millis(arg("--pause-ms").map(|s| s.parse().unwrap()).unwrap_or(0));
    let mut imap = if a.iter().any(|x| x == "--goa") {
        goa::imap()?
    } else {
        let i = a.iter().position(|x| x == "--plain").ok_or("--plain HOST:PORT USER PASS")?;
        let (h, p) = a[i + 1].split_once(':').ok_or("HOST:PORT")?;
        let mut c = Imap::connect_plain(h, p.parse()?)?;
        c.login(&a[i + 2], &a[i + 3])?;
        c
    };
    imap.keep_log = false;
    let mut rng = rand::rng();
    let t0 = std::time::Instant::now();
    let mut bytes = 0;
    for n in 0..count {
        let kb = rng.random_range(min_kb..=max_kb);
        let mut body = String::new();
        while body.len() < kb * 1024 {
            body.push_str(WORDS[rng.random_range(0..WORDS.len())]);
            body.push(if rng.random_ratio(1, 12) { '\n' } else { ' ' });
        }
        let day = 1 + n % 28;
        let msg = format!(
            "From: Spike Sender <sender{}@example.org>\r\nTo: Test <test@example.org>\r\nSubject: Spike mail {n} — {}\r\nDate: {:02} Oct 2026 10:{:02}:00 +0000\r\nMessage-ID: <spike-{n}-{}@hocus-owl.invalid>\r\nMIME-Version: 1.0\r\nContent-Type: text/plain; charset=utf-8\r\nContent-Transfer-Encoding: 8bit\r\n\r\n{}\r\n",
            n % 37,
            WORDS[n % WORDS.len()],
            day,
            n % 60,
            rng.random::<u64>(),
            body.replace('\n', "\r\n")
        );
        imap.append(&mailbox, "\\Seen", msg.as_bytes())?;
        bytes += msg.len();
        if !pause.is_zero() {
            std::thread::sleep(pause);
        }
        if (n + 1) % 500 == 0 {
            eprintln!("{} appended, {:.1} MB, {:.0} s", n + 1, bytes as f64 / 1e6, t0.elapsed().as_secs_f64());
        }
    }
    println!("{{\"appended\":{count},\"mb\":{:.2},\"secs\":{:.1}}}", bytes as f64 / 1e6, t0.elapsed().as_secs_f64());
    Ok(())
}
