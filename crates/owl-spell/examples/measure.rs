//! The [?] measurements of gmail-misses.md 5.1: load time and memory of
//! the system's fr and en dictionaries, the cost to check and to suggest.
//! `cargo run --release -p owl-spell --example measure` (on CPUs 0-3).

#![allow(
    clippy::unwrap_used,
    clippy::expect_used,
    clippy::indexing_slicing,
    reason = "a measurement"
)]

use std::time::Instant;

fn rss_kb() -> u64 {
    std::fs::read_to_string("/proc/self/status")
        .unwrap()
        .lines()
        .find_map(|l| {
            l.strip_prefix("VmRSS:")
                .map(|v| v.trim().trim_end_matches(" kB").parse().unwrap())
        })
        .unwrap()
}

fn main() {
    for (name, words, bad) in [
        (
            "fr",
            [
                "aujourd'hui",
                "école",
                "acompte",
                "maquettes",
                "signature",
                "semaines",
                "délai",
                "partir",
            ],
            [
                "accompte",
                "ecole",
                "maquete",
                "sémaines",
                "dellai",
                "partire",
                "signatur",
                "aujourdhui",
            ],
        ),
        (
            "en_US",
            [
                "receive",
                "mockups",
                "agreed",
                "Monday",
                "weeks",
                "deadline",
                "signature",
                "holds",
            ],
            [
                "recieve", "mokups", "agred", "Mondey", "weks", "deadlin", "signatur", "holdz",
            ],
        ),
    ] {
        let before = rss_kb();
        let t = Instant::now();
        let aff = std::fs::read_to_string(format!("/usr/share/hunspell/{name}.aff")).unwrap();
        let dic = std::fs::read_to_string(format!("/usr/share/hunspell/{name}.dic")).unwrap();
        let d = spellbook::Dictionary::new(&aff, &dic).unwrap();
        let load = t.elapsed();
        drop((aff, dic));
        let mem = rss_kb() - before;
        let n = 20_000;
        let t = Instant::now();
        let mut ok = 0;
        for i in 0..n {
            ok += usize::from(d.check(words[i % 8]));
            ok += usize::from(d.check(bad[i % 8]));
        }
        let check = t.elapsed() / (2 * n as u32);
        let mut s = Vec::new();
        let t = Instant::now();
        let mut worst = std::time::Duration::ZERO;
        for w in bad {
            let t1 = Instant::now();
            s.clear();
            d.suggest(w, &mut s);
            worst = worst.max(t1.elapsed());
            println!("  {w} -> {:?}", &s[..s.len().min(5)]);
        }
        let sugg = t.elapsed() / 8;
        println!(
            "{name}: load {load:?}, +{} MB RSS, check {check:?}/word ({ok}), suggest mean {sugg:?} worst {worst:?}",
            mem / 1024
        );
    }
}
