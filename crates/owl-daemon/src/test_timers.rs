//! Test-only timers: a test shortens the background process's real waits
//! with these variables (milliseconds), so that the suite does not wait
//! the spec's seconds again and again. Unset or unreadable, the spec's
//! value. The bench sets them for every daemon it starts (owl-harness);
//! nothing else ever does, and a release build reads none
//! (`owl_link::test_switch`; docs/dev/reference.md, "Test-only features").

use std::sync::LazyLock;
use std::time::Duration;

/// Envoyer's hold (spec: `owl_types::HOLD`).
const HOLD: &str = "OWL_TEST_HOLD_MS";
/// How long IDLE's wakes are gathered before a catch-up.
const GATHER: &str = "OWL_TEST_GATHER_MS";
/// How often the notifier and the tray look at the stores again.
const LOOK: &str = "OWL_TEST_LOOK_MS";
/// How long the short notification a button leaves stays (Annuler).
const UNDO: &str = "OWL_TEST_UNDO_MS";
/// How often the due drafts are looked for (the upload pass).
const UPLOADS: &str = "OWL_TEST_UPLOADS_MS";
/// Set: each pass of the notifier and of the drafts' uploads is logged
/// with the store's `seq` it read, so that a test proving that nothing
/// comes waits for a pass past its own change instead of sleeping.
const PASSES: &str = "OWL_TEST_PASSES";

static LOOK_EVERY: LazyLock<Option<Duration>> = LazyLock::new(|| millis(LOOK));
static UNDO_FOR: LazyLock<Option<Duration>> = LazyLock::new(|| millis(UNDO));
static UPLOADS_EVERY: LazyLock<Option<Duration>> = LazyLock::new(|| millis(UPLOADS));
static PASSES_LOGGED: LazyLock<bool> =
    LazyLock::new(|| owl_link::test_switch::var(PASSES).is_some());

fn millis(name: &str) -> Option<Duration> {
    let ms = owl_link::test_switch::var(name)?.parse::<u64>().ok()?;
    Some(Duration::from_millis(ms))
}

pub(crate) fn hold(spec: Duration) -> Duration {
    millis(HOLD).unwrap_or(spec)
}

pub(crate) fn gather(spec: Duration) -> Duration {
    millis(GATHER).unwrap_or(spec)
}

pub(crate) fn look(spec: Duration) -> Duration {
    LOOK_EVERY.unwrap_or(spec)
}

pub(crate) fn undo(spec: Duration) -> Duration {
    UNDO_FOR.unwrap_or(spec)
}

pub(crate) fn uploads(spec: Duration) -> Duration {
    UPLOADS_EVERY.unwrap_or(spec)
}

/// Whether a test asked for each pass to be logged with its `seq`.
pub(crate) fn passes() -> bool {
    *PASSES_LOGGED
}
