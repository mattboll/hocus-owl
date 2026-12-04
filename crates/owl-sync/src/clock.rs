//! The copy's clock: UTC seconds for the budget's ledger, whose rolling 24
//! hours must survive restarts (copy.md section 6), and a way to wait for
//! one. The system's waits on the monotonic clock, a minute at a time, so a
//! suspend or a change of the wall clock is seen within a minute.
//!
//! With the `test-clock` feature (tests only), [`TestClock`] keeps its
//! time in a file the test sets, and jumps to the instant a wait asks for:
//! days of budget pass at once, across the kills of S30's tests.

use std::future::Future;
use std::time::Duration;

/// Where the copy reads the time and waits.
pub trait Clock: Send + Sync {
    /// Seconds since the epoch, UTC.
    fn now(&self) -> i64;

    /// Returns once [`Clock::now`] reaches `at`.
    fn sleep_until(&self, at: i64) -> impl Future<Output = ()> + Send;

    /// How long the machine has been suspended since it started: the
    /// boot-time clock's lead over the monotonic one. A jump means a resume
    /// (copy.md section 7, SYNC-51).
    fn suspended(&self) -> Duration;
}

/// The system's clock.
#[derive(Debug, Clone, Copy, Default)]
pub struct SystemClock;

/// The longest a wait sleeps before it looks at the wall clock again.
const LOOK_EVERY: Duration = Duration::from_secs(60);

impl Clock for SystemClock {
    fn now(&self) -> i64 {
        owl_types::wall::secs()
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

    #[cfg(target_os = "linux")]
    fn suspended(&self) -> Duration {
        use rustix::time::{ClockId, clock_gettime};
        let at = |id| {
            let t = clock_gettime(id);
            Duration::new(
                t.tv_sec.max(0) as u64,
                t.tv_nsec.clamp(0, 999_999_999) as u32,
            )
        };
        at(ClockId::Boottime).saturating_sub(at(ClockId::Monotonic))
    }

    /// No boot-time clock elsewhere (macOS: CLOCK_MONOTONIC counts sleep,
    /// CLOCK_UPTIME_RAW does not, docs/spikes/14-macos.md): until that
    /// port, no resume is seen and the copy finds out by its timeouts.
    #[cfg(not(target_os = "linux"))]
    fn suspended(&self) -> Duration {
        Duration::ZERO
    }
}

#[cfg(feature = "test-clock")]
pub use test::TestClock;

#[cfg(feature = "test-clock")]
mod test {
    use std::fs;
    use std::path::{Path, PathBuf};
    use std::time::Duration;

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

        /// The machine sleeps for `secs` and wakes: the boot-time clock
        /// moves ahead of the monotonic one (the wall clock too).
        pub fn suspend(&self, secs: i64) {
            let path = self.path.with_extension("suspended");
            let before: i64 = fs::read_to_string(&path)
                .ok()
                .and_then(|t| t.trim().parse().ok())
                .unwrap_or(0);
            let tmp = self.path.with_extension("suspended.tmp");
            if fs::write(&tmp, (before + secs).to_string()).is_ok() {
                let _ = fs::rename(&tmp, &path);
            }
            self.set(self.now() + secs);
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

        fn suspended(&self) -> Duration {
            let secs: i64 = fs::read_to_string(self.path.with_extension("suspended"))
                .ok()
                .and_then(|t| t.trim().parse().ok())
                .unwrap_or(0);
            Duration::from_secs(secs.max(0) as u64)
        }
    }
}
