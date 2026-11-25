//! The wall clock, one reading for every program: what people read and
//! what a store stamps (when mail came, when the user looked). Timeouts,
//! backoff and expiry take the monotonic clock instead. Before the epoch
//! (a clock set wrong) reads as 0.

use std::time::{SystemTime, UNIX_EPOCH};

/// Seconds since the epoch.
pub fn secs() -> i64 {
    SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .map_or(0, |d| d.as_secs() as i64)
}

/// Milliseconds since the epoch: two moments within a second told apart
/// (daily-use.md, section 7.2).
pub fn millis() -> i64 {
    SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .map_or(0, |d| d.as_millis() as i64)
}
