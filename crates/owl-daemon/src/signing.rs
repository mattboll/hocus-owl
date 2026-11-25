//! An account that needs signing in again (daily-use.md, section 4),
//! worked out once for the notifier, the tray and the repair: where its
//! sync stands, by the reasons section 4.1 tells; and what of the user's
//! waits on it, counted once for each change of its store rather than by
//! each of them on each pass.

use std::collections::HashMap;
use std::sync::Mutex;

use owl_store::Unsent;
use owl_sync::Storage;
use owl_types::{AccountId, Reason};

use crate::daemon::{Daemon, lock};
use crate::syncing::Run;
use crate::writer::Writer;

/// Where an account stands with its sign-in.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum SignIn {
    /// It needs signing in again, for a reason section 4.1 tells.
    Needed(Reason),
    /// Signed in: an episode of needing it ends.
    Done,
    /// Signing in, starting, offline, or refused for a reason not told
    /// (`unavailable`: a set-up the window says): an episode goes on.
    Between,
}

impl SignIn {
    /// Needed for a reason GNOME's accounts mend: the repair follows them.
    pub fn mended_by_goa(self) -> bool {
        matches!(
            self,
            SignIn::Needed(Reason::GoaAttention | Reason::GoaMissing | Reason::GoaMailOff)
        )
    }
}

/// The reasons an account is told to be signed in again (section 4.1).
pub fn told(reason: Reason) -> bool {
    matches!(
        reason,
        Reason::GoaAttention
            | Reason::GoaMissing
            | Reason::GoaMailOff
            | Reason::PasswordRefused
            | Reason::AppPasswordRequired
    )
}

/// Each account's waiting count, with the change of its store it was
/// counted at.
#[derive(Debug, Default)]
pub struct Waits(Mutex<HashMap<AccountId, (i64, Unsent)>>);

impl Daemon {
    /// Where `id` stands with its sign-in, from its sync's state.
    pub(crate) fn sign_in(&self, id: &AccountId) -> SignIn {
        match self.running(id).map(|r| r.run) {
            Some(Run::NeedsSignIn(words)) => match words.reason() {
                Some(reason) if told(reason) => SignIn::Needed(reason),
                _ => SignIn::Between,
            },
            Some(Run::Copying | Run::Paused | Run::Limited { .. } | Run::UpToDate) => SignIn::Done,
            _ => SignIn::Between,
        }
    }

    /// What of the user's waits on the account of `writer`: read from its
    /// store once for each change of it, then shared. `None` when the
    /// store would not say.
    pub(crate) async fn unsent(&self, writer: &Writer) -> Option<Unsent> {
        let id = writer.account();
        let seq = *writer.seq().borrow();
        if let Some((at, unsent)) = lock(&self.waits.0).get(id)
            && *at == seq
        {
            return Some(*unsent);
        }
        match writer.run(|store| store.unsent()).await {
            Ok(Ok(unsent)) => {
                lock(&self.waits.0).insert(id.clone(), (seq, unsent));
                Some(unsent)
            }
            Ok(Err(e)) => {
                tracing::error!(account = %id, error = %e, "counting what waits on the account");
                None
            }
            Err(owl_sync::Gone) => None,
        }
    }
}
