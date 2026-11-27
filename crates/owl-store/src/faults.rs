//! The steps of a message's write (spike 10) and of a gesture's, and,
//! with the `faults` feature only, hooks at each that kill the writer or
//! make the disk refuse. Without the feature the hooks are gone from the
//! code.

#[cfg(not(feature = "faults"))]
use std::io;

/// Where a message's write is: the blob's steps in order, then its rows.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub enum Step {
    /// The temporary file exists, empty.
    TmpCreated,
    /// Half the compressed bytes are in it.
    HalfWritten,
    Written,
    /// The temporary file is durable.
    FileSynced,
    /// Renamed into `blobs/`.
    Renamed,
    /// The rename is durable: the blob is.
    DirSynced,
    /// The fetch log's row is committed (only when the write has one).
    FetchLogged,
    /// The message's rows and index entry are written, not committed.
    InTransaction,
    Committed,
    /// A gesture's record is committed, not yet applied to the view
    /// (foundations.md, section 6). Not a step of a message's write: not
    /// in [`Step::ALL`], and its `nth` counts gestures.
    GestureRecorded,
    /// A catch-up's changes and checkpoint are written, not committed
    /// (SYNC-33). Not a step of a message's write either; its `nth` counts
    /// catch-ups.
    CaughtUp,
    /// A step of a record sent is committed, the next not yet sent
    /// (SYNC-06). Its `nth` counts steps.
    GestureStep,
    /// An outbox entry's move is committed (writing.md section 11, S30),
    /// or its copy's in a plain server's Sent (`appending`, `pending`
    /// again). Its `nth` counts moves.
    OutboxMoved,
    /// A pruning step is committed, the files no row names any more not
    /// yet removed (daily-use.md, section 11). Its `nth` counts steps.
    Prune,
}

impl Step {
    /// The steps of a message's write.
    pub const ALL: [Step; 9] = [
        Step::TmpCreated,
        Step::HalfWritten,
        Step::Written,
        Step::FileSynced,
        Step::Renamed,
        Step::DirSynced,
        Step::FetchLogged,
        Step::InTransaction,
        Step::Committed,
    ];

    pub fn name(self) -> &'static str {
        match self {
            Step::TmpCreated => "tmp-created",
            Step::HalfWritten => "half-written",
            Step::Written => "written",
            Step::FileSynced => "file-synced",
            Step::Renamed => "renamed",
            Step::DirSynced => "dir-synced",
            Step::FetchLogged => "fetch-logged",
            Step::InTransaction => "in-transaction",
            Step::Committed => "committed",
            Step::GestureRecorded => "gesture-recorded",
            Step::CaughtUp => "caught-up",
            Step::GestureStep => "gesture-step",
            Step::OutboxMoved => "outbox-moved",
            Step::Prune => "prune",
        }
    }

    pub fn from_name(name: &str) -> Option<Step> {
        Step::ALL.into_iter().find(|s| s.name() == name)
    }
}

#[cfg(feature = "faults")]
pub use armed::{Fault, arm};

#[cfg(feature = "faults")]
mod armed {
    use std::io;
    use std::sync::Mutex;
    use std::sync::atomic::{AtomicU64, Ordering};

    use super::Step;

    /// What happens at the armed step.
    #[derive(Debug, Clone, Copy, PartialEq, Eq)]
    pub enum Fault {
        /// Exactly what `kill -9` does, at exactly that point.
        Kill,
        /// The disk says "no space left" (ENOSPC).
        NoSpace,
    }

    /// The armed fault: at which step of which write.
    static ARMED: Mutex<Option<(Step, Fault, u64)>> = Mutex::new(None);
    static PUTS: AtomicU64 = AtomicU64::new(0);
    static GESTURES: AtomicU64 = AtomicU64::new(0);
    static CATCH_UPS: AtomicU64 = AtomicU64::new(0);
    static STEPS: AtomicU64 = AtomicU64::new(0);
    static MOVES: AtomicU64 = AtomicU64::new(0);
    static PRUNES: AtomicU64 = AtomicU64::new(0);

    /// `fault` at `step` of the `nth` write (or gesture) from now, counted
    /// from 1.
    pub fn arm(step: Step, fault: Fault, nth: u64) {
        *ARMED.lock().unwrap_or_else(|e| e.into_inner()) = Some((step, fault, nth));
        PUTS.store(0, Ordering::Relaxed);
        GESTURES.store(0, Ordering::Relaxed);
        CATCH_UPS.store(0, Ordering::Relaxed);
        STEPS.store(0, Ordering::Relaxed);
        MOVES.store(0, Ordering::Relaxed);
        PRUNES.store(0, Ordering::Relaxed);
    }

    pub(crate) fn next_put() {
        PUTS.fetch_add(1, Ordering::Relaxed);
    }

    pub(crate) fn next_gesture() {
        GESTURES.fetch_add(1, Ordering::Relaxed);
    }

    pub(crate) fn next_catch_up() {
        CATCH_UPS.fetch_add(1, Ordering::Relaxed);
    }

    pub(crate) fn next_step() {
        STEPS.fetch_add(1, Ordering::Relaxed);
    }

    pub(crate) fn next_move() {
        MOVES.fetch_add(1, Ordering::Relaxed);
    }

    pub(crate) fn next_prune() {
        PRUNES.fetch_add(1, Ordering::Relaxed);
    }

    pub(crate) fn hook(step: Step) -> io::Result<()> {
        let armed = *ARMED.lock().unwrap_or_else(|e| e.into_inner());
        let count = match step {
            Step::GestureRecorded => &GESTURES,
            Step::CaughtUp => &CATCH_UPS,
            Step::GestureStep => &STEPS,
            Step::OutboxMoved => &MOVES,
            Step::Prune => &PRUNES,
            _ => &PUTS,
        };
        match armed {
            Some((at, fault, nth)) if at == step && nth == count.load(Ordering::Relaxed) => {
                match fault {
                    Fault::Kill => {
                        let _ = rustix::process::kill_process(
                            rustix::process::getpid(),
                            rustix::process::Signal::KILL,
                        );
                        // SIGKILL cannot be caught; should it not land,
                        // still end here, as a crash would.
                        std::process::abort();
                    }
                    Fault::NoSpace => Err(io::Error::from_raw_os_error(
                        rustix::io::Errno::NOSPC.raw_os_error(),
                    )),
                }
            }
            _ => Ok(()),
        }
    }
}

#[cfg(feature = "faults")]
pub(crate) use armed::{
    hook, next_catch_up, next_gesture, next_move, next_prune, next_put, next_step,
};

#[cfg(not(feature = "faults"))]
#[inline(always)]
pub(crate) fn hook(_: Step) -> io::Result<()> {
    Ok(())
}

#[cfg(not(feature = "faults"))]
#[inline(always)]
pub(crate) fn next_put() {}

#[cfg(not(feature = "faults"))]
#[inline(always)]
pub(crate) fn next_gesture() {}

#[cfg(not(feature = "faults"))]
#[inline(always)]
pub(crate) fn next_catch_up() {}

#[cfg(not(feature = "faults"))]
#[inline(always)]
pub(crate) fn next_step() {}

#[cfg(not(feature = "faults"))]
#[inline(always)]
pub(crate) fn next_move() {}

#[cfg(not(feature = "faults"))]
#[inline(always)]
pub(crate) fn next_prune() {}
