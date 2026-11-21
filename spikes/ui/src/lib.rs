//! Shared pieces of spikes 1–3: the fake mail, the timings, the
//! accessibility tree.

pub mod a11y;
pub mod data;

use std::time::{Duration, Instant};

/// Milliseconds, for reports.
pub fn ms(d: Duration) -> f64 {
    d.as_secs_f64() * 1000.0
}

/// p50 / p99 / max of durations, in milliseconds.
pub fn stats(mut v: Vec<Duration>) -> (f64, f64, f64) {
    if v.is_empty() {
        return (0.0, 0.0, 0.0);
    }
    v.sort();
    let at = |q: f64| ms(v[((v.len() as f64 - 1.0) * q).round() as usize]);
    (at(0.5), at(0.99), ms(*v.last().unwrap()))
}

/// The process's resident memory, in MB.
pub fn rss_mb() -> f64 {
    let s = std::fs::read_to_string("/proc/self/status").unwrap_or_default();
    s.lines()
        .find(|l| l.starts_with("VmRSS:"))
        .and_then(|l| l.split_whitespace().nth(1))
        .and_then(|k| k.parse::<f64>().ok())
        .map(|k| k / 1024.0)
        .unwrap_or(0.0)
}

/// When `main` started, for "cold start to first paint".
pub static START: std::sync::OnceLock<Instant> = std::sync::OnceLock::new();

pub fn started() -> Instant {
    *START.get_or_init(Instant::now)
}

/// Whether an environment variable is set to something.
pub fn flag(name: &str) -> bool {
    std::env::var_os(name).is_some_and(|v| !v.is_empty() && v != "0")
}
