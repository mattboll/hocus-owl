//! A send stuck or refused (daily-use.md, section 5): told once each
//! state it reaches, closed once it moves on.

use owl_config::Provider;
use owl_store::StuckSends;
use owl_types::{AccountId, OutboxId, OutboxState};

use super::{Notifier, Shown, said};

impl Notifier {
    /// One account's sends stuck: those moved on closed, the new told
    /// unless a window shows the account.
    pub(super) async fn tell_stuck(
        &mut self,
        settings: &owl_config::Account,
        stuck: StuckSends,
        many: bool,
    ) {
        let id = &settings.id;
        for entry in stuck.done {
            let open = self.open.iter().find_map(|(n, shown)| match shown {
                Shown::Stuck {
                    account, entry: e, ..
                } if account == id && *e == entry => Some(*n),
                _ => None,
            });
            if let Some(open) = open {
                self.close(open).await;
            }
        }
        if stuck.tell.is_empty() {
            return;
        }
        let held = if self.daemon.windows.focused_on(id) {
            Some("a window shows the account")
        } else if self.present.is_none() {
            Some("no notification server")
        } else {
            None
        };
        if let Some(why) = held {
            tracing::info!(account = %id, sends = stuck.tell.len(), "not notified: {why}");
            return;
        }
        let gmail = settings.provider == Provider::Gmail;
        let account = many.then_some(settings.name.as_str());
        let icon = self.icon(settings.colour.as_str());
        for send in stuck.tell {
            let note = said::stuck(&send, account, gmail, self.lang);
            let shown = Shown::Stuck {
                account: id.clone(),
                entry: send.entry,
                state: send.state,
            };
            self.send(&note, 0, &icon, true, shown).await;
        }
    }

    /// The sends of `account` told and still shown, with the state they
    /// were told in.
    pub(super) fn stuck_of(&self, account: &AccountId) -> Vec<(OutboxId, OutboxState)> {
        self.open
            .values()
            .filter_map(|s| match s {
                Shown::Stuck {
                    account: a,
                    entry,
                    state,
                } if a == account => Some((*entry, *state)),
                _ => None,
            })
            .collect()
    }
}
