//! Writing in the window (writing.md, sections 6 and 8): its entry points
//! (Nouveau message and `c` from the account shown; Répondre, À tous,
//! Transférer and `r` `a` `f` on what the reader shows), Brouillons and
//! its rows, and the outbox: its bars, `z` during the hold, a draft back
//! in its composer.

use iced::Task;
use owl_store::Audience;
use owl_types::{AccountId, ConversationId};

use super::{Message, Window, Write};
use crate::composer::{self, Open};
use crate::list::{self, Opened};
use crate::sending::{self, Told};
use crate::theme::Look;
use crate::triage::Toast;

impl Window {
    /// Brouillons and the outbox: what is kept, the bars.
    pub fn sending(&self) -> &sending::Sending {
        &self.sending
    }

    pub(super) fn sending_cx(&self, look: Look) -> sending::Cx<'_> {
        sending::Cx {
            look,
            lang: self.lang,
            clock: &self.clock,
            accounts: &self.accounts,
            states: &self.states,
        }
    }

    pub(super) fn on_sending(&mut self, msg: sending::Msg) -> Task<Message> {
        if let sending::Msg::ConversationRead { open, shown } = msg {
            return self.open_with(open, shown);
        }
        // An entry moved: what the store keeps is read again, for Boîte
        // d'envoi and the bars' words.
        let again = match &msg {
            sending::Msg::Event(event) => self.recount(&event.account.clone()),
            _ => Task::none(),
        };
        let cx = sending::Ctx {
            lang: self.lang,
            client: self.link.client(),
            clock: &self.clock,
        };
        let (task, told) = self.sending.update(msg, &cx);
        let task = Task::batch([again, task.map(Message::Sending)]);
        match told {
            Some(Told::Open(open)) => Task::batch([task, self.open_draft(open)]),
            Some(Told::Refused(words)) => {
                self.triage.toast = Some(Toast::said(words));
                task
            }
            None => task,
        }
    }

    /// The composer on `open`; a draft answering a conversation shows it in
    /// the reader too, the composer under it (Brouillons' rows).
    fn open_draft(&mut self, open: Open) -> Task<Message> {
        let shown = self.reader.shown().is_some_and(|s| {
            s.account == open.account && Some(s.conversation) == open.conversation
        });
        match open.conversation {
            Some(conversation) if !shown && open.draft.is_some() => {
                self.show_conversation(open, conversation)
            }
            _ => self.on_composer(composer::Msg::Open(open)),
        }
    }

    /// `conversation` in the reader, its newest message read from the
    /// store first; then the composer on `open`.
    fn show_conversation(&mut self, open: Open, conversation: ConversationId) -> Task<Message> {
        let Some(store) = self.store(&open.account).cloned() else {
            return self.on_composer(composer::Msg::Open(open));
        };
        Task::perform(
            async move {
                let newest = store
                    .try_read(move |r| r.conversation_for(conversation, &Audience::User))
                    .await
                    .ok()
                    .flatten()
                    .and_then(|c| c.messages.last().map(|m| m.id));
                (open, conversation, newest)
            },
            |(open, conversation, newest)| {
                Message::Sending(sending::Msg::ConversationRead {
                    open,
                    shown: newest.map(|message| Opened {
                        conversation,
                        message,
                        named: false,
                    }),
                })
            },
        )
    }

    /// A draft's conversation read: shown in the reader, where the list
    /// shows it; the composer opens under it.
    fn open_with(&mut self, open: Open, shown: Option<Opened>) -> Task<Message> {
        if let Some(opened) = shown
            && self.current.as_ref() == Some(&open.account)
        {
            self.search.clear();
            self.list.open_elsewhere(opened);
        }
        let followed = self.follow_list();
        Task::batch([followed, self.on_composer(composer::Msg::Open(open))])
    }

    /// `c`, Nouveau message: from the account shown. `r`, `a`, `f`: on the
    /// conversation the reader shows, its newest message not the user's.
    pub(super) fn write(&mut self, write: Write) -> Task<Message> {
        let open = match write {
            Write::New => {
                let Some(account) = self.current.clone().filter(|a| self.writes(a)) else {
                    return Task::none();
                };
                Open::new(account)
            }
            Write::Reply | Write::ReplyAll | Write::Forward => {
                let Some(shown) = self.reader.shown() else {
                    return Task::none();
                };
                let (account, conversation) = (shown.account.clone(), shown.conversation);
                if !self.writes(&account) {
                    return Task::none();
                }
                match write {
                    Write::Reply => Open::reply(account, conversation, None),
                    Write::ReplyAll => Open::reply_all(account, conversation, None),
                    _ => Open::forward(account, conversation, None),
                }
            }
        };
        self.on_composer(composer::Msg::Open(open))
    }

    /// A `mailto:` link from the desktop (daily-use.md, section 6.3): a new
    /// message from the account shown, else the sidebar's first that sends,
    /// its De a choice until the first keystroke. One that does not decode
    /// is refused whole: a banner says so.
    pub(super) fn open_mailto(&mut self, link: String) -> Task<Message> {
        if owl_compose::mailto(&link).is_err() {
            tracing::info!("a mailto: link from the desktop does not decode");
            self.bad_link = true;
            return Task::none();
        }
        self.bad_link = false;
        let sends =
            |id: &AccountId| self.writes(id) && self.rights(id).is_some_and(composer::sends);
        let account = self.current.clone().filter(|id| sends(id)).or_else(|| {
            crate::sidebar::in_order(&self.accounts)
                .into_iter()
                .map(|a| a.id.clone())
                .find(|id| sends(id))
        });
        let Some(account) = account else {
            tracing::info!("no account sends: a mailto: link opens nothing");
            return Task::none();
        };
        let shown = self.select(account.clone());
        let open = composer::Msg::Open(Open::mailto(account, link, true));
        Task::batch([shown, self.on_composer(open)])
    }

    /// Whether `account` writes: the background process answers, and it is
    /// not a kept copy (no server to send to).
    pub(crate) fn writes(&self, account: &AccountId) -> bool {
        matches!(self.link, super::Link::Up(_))
            && self
                .rights(account)
                .is_none_or(|a| crate::sidebar::group_of(a) != crate::sidebar::Group::Kept)
    }

    /// `z`: a send still in its hold first (section 10), cancelled.
    pub(super) fn cancel_held(&mut self) -> Option<Task<Message>> {
        let held = self.sending.held()?;
        let msg = sending::Msg::Do {
            account: held.account.clone(),
            entry: held.entry,
            action: owl_link::OutboxAction::Cancel,
        };
        Some(self.on_sending(msg))
    }

    /// Whether the list's pane shows Brouillons or Boîte d'envoi.
    pub(super) fn writing_place(&self) -> Option<list::Place> {
        let place = self.list.place();
        (!self.search.is_shown() && place.writing()).then_some(place)
    }
}
