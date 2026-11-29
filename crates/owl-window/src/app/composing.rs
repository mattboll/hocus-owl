//! The composer in the window (writing.md, section 2): where it shows
//! (under its conversation, else alone in the reader's pane, the whole
//! window when narrow), its keys (Échap closes it, Ctrl+Enter sends from
//! any of its fields), and what comes of it: Supprimer's toast, whose
//! Annuler brings the draft back.

use iced::{Element, Subscription, Task};

use super::{Message, Window};
use crate::composer::{self, Composing, Told};
use crate::theme::Look;
use crate::triage::Toast;

impl Window {
    /// The composer: open or not, its draft.
    pub fn composer(&self) -> &Composing {
        &self.composing
    }

    pub(super) fn on_composer(&mut self, msg: composer::Msg) -> Task<Message> {
        let account = match &msg {
            composer::Msg::Open(open) => Some(open.account.clone()),
            _ => self.composing.get().map(|c| c.account.clone()),
        };
        let store = account.as_ref().and_then(|id| self.store(id)).cloned();
        let rights = account.as_ref().and_then(|id| self.rights(id)).cloned();
        let cx = composer::Ctx {
            account: rights.as_ref(),
            lang: self.lang,
            client: self.link.client(),
            store: store.as_ref(),
            desktop: &self.desktop,
        };
        let (task, told) = self.composing.update(msg, &cx);
        let task = task.map(Message::Composer);
        match told {
            Some(Told::Discarded { account, journal }) => {
                let words = owl_words::composer::DISCARDED.get(self.lang).to_owned();
                self.triage
                    .said
                    .insert((account.clone(), journal), words.clone());
                self.triage.toast = Some(Toast::new(words, None, vec![account]));
            }
            Some(Told::NotDiscarded(words)) => self.triage.toast = Some(Toast::said(words)),
            // The outbox's bar says it, held, from now on.
            Some(Told::Sent(sent)) => self.sending.sent(sent),
            Some(Told::NotOpened(words)) => self.triage.toast = Some(Toast::said(words)),
            // De chosen: the window shows the account it leaves from.
            Some(Told::From(account)) => return Task::batch([task, self.select(account)]),
            // A key its focus did not take: what it does without it.
            Some(Told::NotMine) => {
                if let Some(otherwise) = self.beside_composer.take() {
                    return Task::batch([task, self.update(otherwise)]);
                }
            }
            None => {}
        }
        task
    }

    /// The composer drawn: alone (`full`), or under its conversation.
    pub(super) fn composer_view(
        &self,
        look: Look,
        full: bool,
    ) -> Option<Element<'_, composer::Msg>> {
        self.composing.view(self.composer_cx(look, full)?)
    }

    /// What the composer's view reads of the window, while one is open.
    pub(super) fn composer_cx(&self, look: Look, full: bool) -> Option<composer::Cx<'_>> {
        let composer = self.composing.get()?;
        Some(composer::Cx {
            look,
            lang: self.lang,
            clock: self.clock,
            account: self.rights(&composer.account),
            full,
            accounts: &self.accounts,
            asides: self.reader.asides(),
        })
    }

    /// Whether the composer shows under the conversation the reader shows:
    /// a reply's, or a forward's, of that conversation, when not narrow.
    pub(super) fn composer_below(&self) -> bool {
        let Some(draft) = self.composing.draft() else {
            return false;
        };
        let Some(composer) = self.composing.get() else {
            return false;
        };
        !self.narrow()
            && draft.conversation.is_some()
            && self.reader.shown().is_some_and(|shown| {
                shown.account == composer.account && Some(shown.conversation) == draft.conversation
            })
    }

    /// Tab, Shift+Tab, Enter or Space with a composer open (daily-use.md,
    /// section 10): Tab asks which widget has the focus, then the composer
    /// moves it; Enter and Space press the button it brought it to. What
    /// the key does without the composer is kept for when its focus is
    /// elsewhere.
    pub(super) fn composer_key(
        &mut self,
        key: composer::Key,
        otherwise: Option<Message>,
    ) -> Task<Message> {
        self.beside_composer = otherwise;
        match key {
            composer::Key::Tab { back } => iced::advanced::widget::operate(
                iced::advanced::widget::operation::focusable::find_focused(),
            )
            .collect()
            .map(move |focused| {
                Message::Composer(composer::Msg::Tab {
                    back,
                    focused: focused.into_iter().next(),
                })
            }),
            composer::Key::Press => self.on_composer(composer::Msg::PressFocused),
            composer::Key::Step { down } => self.on_composer(composer::Msg::Step { down }),
            composer::Key::Across { right } => self.on_composer(composer::Msg::Across { right }),
        }
    }

    /// The composer's keys, while it is open: Échap closes it from any
    /// field (a field takes Escape; out of one, the list's `Back` says
    /// it); Ctrl is followed, for Ctrl+Enter in its fields. The Plus tard
    /// chooser's field, over it, keeps its own Escape.
    pub(super) fn composer_keys(&self) -> Subscription<Message> {
        if !self.composing.is_open() {
            return Subscription::none();
        }
        if self.choosing() {
            return iced::event::listen_with(|event, _, _| match event {
                iced::Event::Keyboard(iced::keyboard::Event::ModifiersChanged(modifiers)) => {
                    Some(Message::Composer(composer::Msg::Ctrl(modifiers.command())))
                }
                _ => None,
            });
        }
        iced::event::listen_with(|event, status, _| {
            use iced::keyboard::{Event, Key, key::Named};
            match event {
                iced::Event::Keyboard(Event::ModifiersChanged(modifiers)) => {
                    Some(Message::Composer(composer::Msg::Ctrl(modifiers.command())))
                }
                iced::Event::Keyboard(Event::KeyPressed {
                    key: Key::Named(Named::Escape),
                    ..
                }) if status == iced::event::Status::Captured => {
                    Some(Message::Composer(composer::Msg::Close))
                }
                // The pointer elsewhere: the focus Tab gave a button goes.
                iced::Event::Mouse(iced::mouse::Event::ButtonPressed(_)) => {
                    Some(Message::Composer(composer::Msg::Pointer))
                }
                // Off Wayland, winit tells a file dropped (on Wayland,
                // `crate::dropped` does).
                iced::Event::Window(iced::window::Event::FileDropped(path)) => {
                    Some(Message::Composer(composer::Msg::FileDropped(path)))
                }
                _ => None,
            }
        })
    }
}
