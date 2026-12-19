//! The process's long tasks, watched (#248). One that ends while the
//! process runs, or panics, has left it alive by half: the main loop then
//! stops the process with a failure, after saying which task it was, so
//! that its unit starts it again (`Restart=on-failure`, daily-use.md
//! section 3.1). A stop asked for (a signal, the session's end, an
//! upgrade) ends them itself, through [`Tasks::stop`]: never a failure.

use std::future::{Future, poll_fn};
use std::pin::Pin;
use std::task::Poll;

use tokio::task::JoinHandle;

/// Whether a task may finish by itself while the process runs.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Life {
    /// Lives as long as the process: its end is a failure.
    Process,
    /// May find nothing to do and end (no session's bus; the bus refused
    /// the tray's icon): only its panic is a failure.
    MayEnd,
}

/// How a task ended that should not have.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Failed {
    Returned(&'static str),
    Panicked(&'static str),
}

struct Task {
    name: &'static str,
    life: Life,
    handle: JoinHandle<()>,
}

/// The long tasks, each by its name.
#[derive(Default)]
pub struct Tasks(Vec<Task>);

impl Tasks {
    pub fn spawn<F>(&mut self, name: &'static str, life: Life, task: F)
    where
        F: Future<Output = ()> + Send + 'static,
    {
        #[cfg(debug_assertions)]
        let task = fault::armed(name, task);
        self.0.push(Task {
            name,
            life,
            handle: tokio::spawn(task),
        });
    }

    /// The first task to end that should not have. One that may end and
    /// did is let go; with none failing, never ready. Cancel-safe: a task
    /// leaves the set only in the poll that returns, or logs, its end.
    pub async fn failed(&mut self) -> Failed {
        poll_fn(|cx| {
            let mut i = 0;
            while let Some(task) = self.0.get_mut(i) {
                let Poll::Ready(ended) = Pin::new(&mut task.handle).poll(cx) else {
                    i += 1;
                    continue;
                };
                let Task { name, life, .. } = self.0.swap_remove(i);
                match (ended, life) {
                    (Ok(()), Life::MayEnd) => {
                        tracing::info!(task = name, "a task ended: nothing for it to do");
                    }
                    (Ok(()), Life::Process) => return Poll::Ready(Failed::Returned(name)),
                    // Only `stop` aborts, and it takes the task out first:
                    // an error is a panic.
                    (Err(_), _) => return Poll::Ready(Failed::Panicked(name)),
                }
            }
            Poll::Pending
        })
        .await
    }

    /// Stops `name`'s task, if it still runs, and waits until it has.
    pub async fn stop(&mut self, name: &str) {
        let Some(i) = self.0.iter().position(|t| t.name == name) else {
            return;
        };
        let task = self.0.swap_remove(i);
        task.handle.abort();
        let _ = task.handle.await;
    }
}

/// `work`'s output, or `None` when it panicked: a part that may fail
/// alone (an account's sync, #287) goes on after its own panic. The panic
/// hook has logged the place; the message is dropped unread.
pub async fn caught<T>(work: impl Future<Output = T>) -> Option<T> {
    let mut work = std::pin::pin!(work);
    poll_fn(|cx| {
        match std::panic::catch_unwind(std::panic::AssertUnwindSafe(|| work.as_mut().poll(cx))) {
            Ok(Poll::Ready(out)) => Poll::Ready(Some(out)),
            Ok(Poll::Pending) => Poll::Pending,
            Err(_) => Poll::Ready(None),
        }
    })
    .await
}

/// A test's panic, a task's or an account's sync's (their switches never
/// read in a release build). Its words the log must never show: a
/// panic's message may quote a mail. The log says its caller's place.
#[track_caller]
pub fn test_panic() -> ! {
    #[allow(clippy::panic, reason = "a test's panic, to show it is caught")]
    {
        panic!("a test's panic, words the log never shows");
    }
}

/// Test-only (docs/dev/reference.md, "Test-only features"): a task made
/// to die, by its name, as it starts. Absent from a release build, so
/// from the package.
#[cfg(debug_assertions)]
mod fault {
    use std::future::Future;

    /// The task named here panics.
    const PANICS: &str = "OWL_TEST_TASK_PANICS";
    /// The task named here returns.
    const ENDS: &str = "OWL_TEST_TASK_ENDS";

    pub(super) async fn armed(name: &'static str, task: impl Future<Output = ()>) {
        let named = |var: &str| owl_link::test_switch::var(var).is_some_and(|v| v == name);
        if named(PANICS) {
            super::test_panic();
        }
        if named(ENDS) {
            return;
        }
        task.await;
    }
}
