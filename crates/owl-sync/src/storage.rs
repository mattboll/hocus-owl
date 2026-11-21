//! Where the sync reaches its store: SQLite and disk work never run on the
//! event loop (CLAUDE.md), but on the thread that owns the store, and come
//! back owned. [`Storage`] is that thread seen from the sync; the
//! background process's writer can be one, and [`StoreThread`] is a
//! thread of its own, for the sync's tests and until then.

use std::future::Future;
use std::sync::mpsc;
use std::thread::JoinHandle;

use owl_store::Store;
use tokio::sync::oneshot;

/// The store's thread has stopped: nothing more reaches the store.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct Gone;

/// A store on a thread of its own.
pub trait Storage: Send + Sync {
    /// Queues `job` on the store's thread at once, in the order of the
    /// calls, and gives a future of its answer: a caller may queue several
    /// before waiting for the first.
    fn run<T, F>(&self, job: F) -> impl Future<Output = Result<T, Gone>> + Send + 'static
    where
        F: FnOnce(&mut Store) -> T + Send + 'static,
        T: Send + 'static;
}

/// A store shared with others, as the background process's writer is.
impl<T: Storage> Storage for std::sync::Arc<T> {
    fn run<U, F>(&self, job: F) -> impl Future<Output = Result<U, Gone>> + Send + 'static
    where
        F: FnOnce(&mut Store) -> U + Send + 'static,
        U: Send + 'static,
    {
        (**self).run(job)
    }
}

type Job = Box<dyn FnOnce(&mut Store) + Send>;

/// A thread that owns one store and runs its jobs in order.
#[derive(Debug)]
pub struct StoreThread {
    jobs: Option<mpsc::Sender<Job>>,
    thread: Option<JoinHandle<()>>,
}

impl StoreThread {
    pub fn spawn(mut store: Store) -> StoreThread {
        let (jobs, queue) = mpsc::channel::<Job>();
        let thread = std::thread::Builder::new()
            .name("owl-store".into())
            .spawn(move || {
                for job in queue {
                    job(&mut store);
                }
            })
            .ok();
        if thread.is_none() {
            tracing::error!("cannot start the store's thread");
        }
        StoreThread {
            jobs: thread.as_ref().map(|_| jobs),
            thread,
        }
    }
}

impl Storage for StoreThread {
    fn run<T, F>(&self, job: F) -> impl Future<Output = Result<T, Gone>> + Send + 'static
    where
        F: FnOnce(&mut Store) -> T + Send + 'static,
        T: Send + 'static,
    {
        let (reply, answer) = oneshot::channel();
        let queued = self.jobs.as_ref().is_some_and(|jobs| {
            jobs.send(Box::new(move |store: &mut Store| {
                let _ = reply.send(job(store));
            }))
            .is_ok()
        });
        async move {
            if !queued {
                return Err(Gone);
            }
            answer.await.map_err(|_| Gone)
        }
    }
}

impl Drop for StoreThread {
    /// The jobs queued are done, then the store closes.
    fn drop(&mut self) {
        drop(self.jobs.take());
        if let Some(thread) = self.thread.take() {
            let _ = thread.join();
        }
    }
}
