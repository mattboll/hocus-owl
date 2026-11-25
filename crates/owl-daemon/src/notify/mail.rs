//! Important mail (daily-use.md, section 1): one notification a
//! conversation, more than three at once in one account grouped, closed
//! once the conversation is done with.

use std::collections::HashSet;

use owl_config::Presence;
use owl_store::{Telling, ToTell};
use owl_types::{AccountId, ConversationId, LocalId};
use tokio::time::Instant;

use super::{GROUPED_PAST, Notifier, Shown, said};

impl Notifier {
    /// One account's look: the done closed, the new told unless something
    /// holds them back.
    pub(super) async fn tell(
        &mut self,
        settings: &owl_config::Account,
        telling: Telling,
        many: bool,
    ) {
        let id = &settings.id;
        let Telling {
            tell,
            waiting,
            done,
        } = telling;
        let still: HashSet<LocalId> = waiting.iter().copied().collect();
        self.waiting
            .retain(|(a, m), _| a != id || still.contains(m));
        for message in waiting {
            self.waiting
                .entry((id.clone(), message))
                .or_insert_with(Instant::now);
        }
        for conversation in done {
            if let Some(open) = self.conversation_id(id, conversation) {
                self.close(open).await;
            }
        }
        if tell.is_empty() {
            return;
        }
        let held = if settings.presence != Presence::Notify {
            Some("the account does not notify")
        } else if self.daemon.windows.focused_on(id) {
            Some("a window shows the account")
        } else if self.present.is_none() {
            Some("no notification server")
        } else {
            None
        };
        if let Some(why) = held {
            tracing::info!(account = %id, conversations = tell.len(), "not notified: {why}");
            return;
        }
        let icon = self.icon(settings.colour.as_str());
        if tell.len() > GROUPED_PAST {
            for told in &tell {
                if let Some(open) = self.conversation_id(id, told.conversation) {
                    self.close(open).await;
                }
            }
            let replaces = self
                .open
                .iter()
                .find(|(_, s)| matches!(s, Shown::Grouped { account } if account == id))
                .map_or(0, |(open, _)| *open);
            let note = said::grouped(&settings.name, &tell, self.lang);
            let shown = Shown::Grouped {
                account: id.clone(),
            };
            self.send(&note, replaces, &icon, true, shown).await;
            return;
        }
        let account = many.then_some(settings.name.as_str());
        for told in tell {
            let replaces = self.conversation_id(id, told.conversation).unwrap_or(0);
            let note = said::conversation(&told, account, self.lang);
            let shown = conversation_shown(id, &told);
            self.send(&note, replaces, &icon, true, shown).await;
        }
    }

    /// The conversations of `account` told and still shown.
    pub(super) fn conversations_of(&self, account: &AccountId) -> Vec<ConversationId> {
        self.open
            .values()
            .filter_map(|s| match s {
                Shown::Conversation {
                    account: a,
                    conversation,
                    ..
                } if a == account => Some(*conversation),
                _ => None,
            })
            .collect()
    }

    /// The notification open for a conversation.
    pub(super) fn conversation_id(
        &self,
        account: &AccountId,
        conversation: ConversationId,
    ) -> Option<u32> {
        self.open.iter().find_map(|(id, s)| match s {
            Shown::Conversation {
                account: a,
                conversation: c,
                ..
            } if a == account && *c == conversation => Some(*id),
            _ => None,
        })
    }
}

fn conversation_shown(account: &AccountId, told: &ToTell) -> Shown {
    Shown::Conversation {
        account: account.clone(),
        conversation: told.conversation,
        messages: told.messages.clone(),
        body: said::subject(told),
    }
}
