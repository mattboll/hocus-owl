//! An account that needs signing in again (daily-use.md, section 4.1):
//! told once an episode, when it notifies or something of the user's
//! waits on it; its notification closed once it signs in again.

use owl_config::{Presence, Provider};
use owl_store::Unsent;
use owl_types::{AccountId, Reason};

use super::{Notifier, Shown, said};
use crate::signing::SignIn;

/// An account needing signing in again, from its sync's entering that
/// state to its signing in (section 4.1).
#[derive(Debug, Clone, Copy, Default)]
pub(super) struct Episode {
    /// Told, or seen in a window focused on the account: never told again
    /// in this episode.
    pub(super) told: bool,
}

impl Notifier {
    /// An account that needs signing in again (section 4.1): told once
    /// an episode, when it notifies or something of the user's waits on
    /// it, and no window is focused on it; the episode ends when it signs
    /// in again, and its notification goes.
    pub(super) async fn signing_in(
        &mut self,
        settings: &owl_config::Account,
        writer: &crate::writer::Writer,
        reading: SignIn,
    ) {
        let id = &settings.id;
        let reason = match reading {
            SignIn::Needed(reason) => reason,
            SignIn::Done => {
                if self.episodes.remove(id).is_some() {
                    tracing::info!(account = %id, "signed in again: its notification goes");
                    if let Some(open) = self.sign_in_id(id) {
                        self.close(open).await;
                    }
                }
                return;
            }
            SignIn::Between => return,
        };
        let episode = self.episodes.entry(id.clone()).or_insert_with(|| {
            tracing::info!(account = %id, "the account needs signing in again");
            Episode::default()
        });
        // A window on it says it in its banner.
        if self.daemon.windows.focused_on(id) {
            episode.told = true;
        }
        let told = episode.told;
        let open = self.sign_in_id(id);
        if told && (open.is_none() || settings.presence != Presence::OnDemand) {
            return;
        }
        let Some(unsent) = self.daemon.unsent(writer).await else {
            return;
        };
        if let Some(open) = open {
            // Turned "À la demande" with nothing waiting: it never interrupts.
            if !unsent.any() {
                self.close(open).await;
            }
            return;
        }
        if settings.presence != Presence::Notify && !unsent.any() {
            return;
        }
        if let Some(episode) = self.episodes.get_mut(id) {
            episode.told = true;
        }
        if self.present.is_none() {
            tracing::info!(account = %id, "not notified: no notification server");
            return;
        }
        self.tell_sign_in(settings, reason, unsent).await;
    }

    pub(super) async fn tell_sign_in(
        &mut self,
        settings: &owl_config::Account,
        reason: Reason,
        unsent: Unsent,
    ) {
        let gmail = settings.provider == Provider::Gmail;
        let note = said::sign_in(&settings.name, reason, gmail, unsent, self.lang);
        let icon = self.icon(settings.colour.as_str());
        let shown = Shown::SignIn {
            account: settings.id.clone(),
        };
        self.send(&note, 0, &icon, true, shown).await;
    }

    /// The notification saying `account` needs signing in.
    pub(super) fn sign_in_id(&self, account: &AccountId) -> Option<u32> {
        self.open.iter().find_map(|(id, s)| match s {
            Shown::SignIn { account: a } if a == account => Some(*id),
            _ => None,
        })
    }
}
