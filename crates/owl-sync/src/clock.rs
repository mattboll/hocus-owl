//! The copy's clock: UTC seconds for the budget's ledger, whose rolling 24
//! hours must survive restarts (copy.md section 6), and a way to wait for
//! one. The system's waits on the monotonic clock, a minute at a time, so a
//! suspend or a change of the wall clock is seen within a minute.
//!
//! With the `test-clock` feature (tests only), [`TestClock`] keeps its
//! time in a file the test sets, and jumps to the instant a wait asks for:
//! days of budget pass at once, across the kills of S30's tests.

use std::future::Future;
use std::time::{Duration, SystemTime};

/// Where the copy reads the time and waits.
pub trait Clock: Send + Sync {
    /// Seconds since the epoch, UTC.
    fn now(&self) -> i64;

    /// Returns once [`Clock::now`] reaches `at`.
    fn sleep_until(&self, at: i64) -> impl Future<Output = ()> + Send;
}

/// The system's clock.
#[derive(Debug, Clone, Copy, Default)]
pub struct SystemClock;

/// The longest a wait sleeps before it looks at the wall clock again.
const LOOK_EVERY: Duration = Duration::from_secs(60);

impl Clock for SystemClock {
    fn now(&self) -> i64 {
        SystemTime::now()
            .duration_since(SystemTime::UNIX_EPOCH)
            .map(|d| d.as_secs() as i64)
            .unwrap_or(0)
    }

    async fn sleep_until(&self, at: i64) {
        loop {
            let left = at.saturating_sub(self.now());
            if left <= 0 {
                return;
            }
            tokio::time::sleep(Duration::from_secs(left as u64).min(LOOK_EVERY)).await;
        }
    }
}

#[cfg(feature = "test-clock")]
pub use test::TestClock;

#[cfg(feature = "test-clock")]
mod test {
    use std::fs;
    use std::path::{Path, PathBuf};

    use super::Clock;

    /// A clock kept in a file: its time is what the file says, and a wait
    /// moves it forward to the instant asked, at once.
    #[derive(Debug, Clone)]
    pub struct TestClock {
        path: PathBuf,
    }

    impl TestClock {
        /// The clock of `path`, set to `now` unless the file holds a time.
        pub fn at(path: &Path, now: i64) -> TestClock {
            let clock = TestClock {
                path: path.to_owned(),
            };
            if fs::read_to_string(path).is_err() {
                clock.set(now);
            }
            clock
        }

        pub fn set(&self, now: i64) {
            let tmp = self.path.with_extension("tmp");
            if fs::write(&tmp, now.to_string()).is_ok() {
                let _ = fs::rename(&tmp, &self.path);
            }
        }
    }

    impl Clock for TestClock {
        fn now(&self) -> i64 {
            fs::read_to_string(&self.path)
                .ok()
                .and_then(|t| t.trim().parse().ok())
                .unwrap_or(0)
        }

        async fn sleep_until(&self, at: i64) {
            if at > self.now() {
                self.set(at);
            }
            tokio::task::yield_now().await;
        }
    }
}
