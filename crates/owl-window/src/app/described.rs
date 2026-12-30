//! The window for screen readers (window-reading.md, section 13): the
//! tree built from what it shows, handed to the AT-SPI bridge while a
//! screen reader listens, and what a screen reader's click gives.

use std::collections::HashMap;

use iced::Task;

use super::{A11yMsg, Message, Window};
use crate::a11y::{self, Acts, Node, Role, join};
use crate::sidebar;

/// The window on AT-SPI, once its bridge started.
pub(super) struct Accessible {
    bridge: a11y::Bridge,
    listening: bool,
    /// What a screen reader's click on each node gives.
    acts: HashMap<String, Message>,
}

impl Window {
    /// The tree handed to the bridge, while a screen reader listens.
    pub(super) fn describe(&mut self) {
        if !self.accessible.as_ref().is_some_and(|a| a.listening) {
            return;
        }
        let (tree, acts) = self.accessible();
        if let Some(accessible) = &mut self.accessible {
            accessible.acts = acts.on.into_iter().collect();
            accessible.bridge.show(tree);
        }
    }

    pub(super) fn on_a11y(&mut self, msg: A11yMsg) -> Task<Message> {
        match msg {
            A11yMsg::Ready(tell) => {
                let bridge = a11y::Bridge::new(move |event| {
                    let _ = tell.unbounded_send(event);
                });
                self.accessible = Some(Accessible {
                    bridge,
                    listening: false,
                    acts: HashMap::new(),
                });
                if let Some(accessible) = &mut self.accessible {
                    accessible.bridge.focused(true);
                }
                Task::none()
            }
            A11yMsg::Event(a11y::Event::Listening(on)) => {
                if let Some(accessible) = &mut self.accessible {
                    accessible.listening = on;
                    accessible.bridge.forget();
                }
                Task::none()
            }
            A11yMsg::Event(a11y::Event::Asked { key, act }) => {
                let asked = self
                    .accessible
                    .as_ref()
                    .filter(|_| act == a11y::Act::Click)
                    .and_then(|a| a.acts.get(&key).cloned());
                match asked {
                    Some(message) => Task::done(message),
                    None => Task::none(),
                }
            }
            A11yMsg::Focused(on) => {
                if let Some(accessible) = &mut self.accessible {
                    accessible.bridge.focused(on);
                }
                Task::none()
            }
        }
    }

    /// The window for screen readers (section 13), built from what it
    /// shows: its name, the banners (polite), the search field, the
    /// state, ✕ (Fermer la fenêtre), the sidebar, the list, the search,
    /// Brouillons or Boîte d'envoi, the reader, the outbox's bars and the
    /// toast (polite), and a sheet open as a modal dialog; with what each
    /// node's click gives.
    pub fn accessible(&self) -> (a11y::Tree, Acts<Message>) {
        let lang = self.lang;
        let look = self.look();
        let mut acts: Acts<Message> = Acts::default();
        let account = self.current.as_ref().and_then(|id| self.rights(id));
        let mut tree = a11y::Tree::new(join(&[
            owl_types::NAME,
            account.map(|a| a.name.as_str()).unwrap_or_default(),
        ]));
        for (n, said) in self.banners_said().into_iter().enumerate() {
            let mut banner = Node::new(format!("banner:{n}"), Role::Status, said.title).polite();
            if let Some(line) = said.line {
                banner = banner.describe(line);
            }
            for (a, (words, message, _)) in said.actions.into_iter().enumerate() {
                let button = Node::new(format!("banner:{n}:{a}"), Role::Button, words);
                banner = banner.child(acts.click(button, message));
            }
            tree.nodes.push(banner);
        }
        tree.nodes.push(
            Node::new("search-field", Role::TextField, self.placeholder(account))
                .value(self.search.draft()),
        );
        if let Some((account, state)) = self.current_state() {
            let (_, words) = state.pill(&sidebar::said(lang, account));
            tree.nodes
                .push(Node::new("state", Role::Status, words).polite());
        }
        let close = Node::new(
            "close-window",
            Role::Button,
            owl_words::window::CLOSE.get(lang),
        );
        tree.nodes.push(acts.click(close, Message::Close));
        if !self.narrow() {
            let mut side = Acts::default();
            tree.nodes
                .push(self.sidebar.accessible(self.side_context(look), &mut side));
            acts.extend(side.map(Message::Sidebar));
        }
        let mut focus = None;
        if let Some(account) = account.filter(|a| self.store(&a.id).is_some()) {
            if let Some(place) = self.writing_place() {
                // Brouillons and Boîte d'envoi, in the list's place.
                let cx = self.sending_cx(look);
                let mut kept = Acts::default();
                tree.nodes.push(if place == crate::list::Place::Drafts {
                    let open = self.composing.draft().map(|d| d.id);
                    self.sending.drafts_accessible(cx, account, open, &mut kept)
                } else {
                    self.sending.outbox_accessible(cx, account)
                });
                acts.extend(kept.map(Message::Sending));
            } else if self.search.is_shown() {
                let mut found = Acts::default();
                if let Some(node) = self.search.accessible(lang, &mut found) {
                    tree.nodes.push(node);
                }
                acts.extend(found.map(Message::Search));
                focus = self.search.cursor_key();
            } else {
                let mut listed = Acts::default();
                tree.nodes.push(self.list.accessible(
                    lang,
                    account.name.as_str(),
                    sidebar::gmail(account),
                    self.offers(&account.id),
                    self.sending.kept(&account.id),
                    self.filling(&account.id),
                    self.unsubscribing.held_of(&account.id),
                    &mut listed,
                ));
                acts.extend(listed.map(Message::List));
                focus = self.list.cursor_key();
            }
            let cx = self.reader_view_cx(look, account);
            let mut read = Acts::default();
            // A composer alone in the pane stands in the reader's place.
            let alone = !self.composer_below() && self.composer_cx(look, true).is_some();
            let described = if alone {
                None
            } else {
                self.reader.accessible(cx, &mut read)
            };
            if let Some(described) = described {
                tree.nodes.push(described.node);
                tree.subtrees = described.subtrees;
                focus = described.focus.or(focus);
            } else if !alone && self.opened().is_none() && !self.asleep(&account.id) {
                // Rien d'ouvert: its words, and Nouveau message for an
                // account that sends.
                let writes = crate::sidebar::group_of(account) != crate::sidebar::Group::Kept;
                let words = owl_words::reader::NOTHING_OPEN.get(lang);
                let mut empty = Node::new("reader:nothing-open", Role::Group, words);
                if writes {
                    let new = Node::new(
                        "reader:new-message",
                        Role::Button,
                        owl_words::sidebar::NEW_MESSAGE.get(lang),
                    );
                    empty = empty.child(
                        acts.click(new, Message::Sidebar(crate::sidebar::Message::NewMessage)),
                    );
                }
                tree.nodes.push(empty);
            }
            if let Some(sheet) = self.reader.link_sheet_accessible(lang, &mut read) {
                focus = Some(sheet.key.clone());
                tree.nodes.push(sheet);
            }
            acts.extend(read.map(Message::Reader));
        }
        if let Some(cx) = self.composer_cx(look, !self.composer_below()) {
            let mut composed = Acts::default();
            if let Some(node) = self.composing.accessible(cx, &mut composed) {
                tree.nodes.push(node);
            }
            acts.extend(composed.map(Message::Composer));
        }
        // The outbox's bars, newest first, then the toast, as the foot
        // shows them.
        let mut bars = Acts::default();
        tree.nodes.extend(
            self.sending
                .bars_accessible(self.sending_cx(look), &mut bars),
        );
        acts.extend(bars.map(Message::Sending));
        // The toast: said as it comes, with Ouvrir, Annuler and ✕.
        if let Some(toast) = &self.triage.toast {
            use crate::triage::Msg;
            let mut node = Node::new("toast", Role::Status, toast.words.clone()).polite();
            if let Some(line) = &toast.line {
                node = node.describe(line.clone());
            }
            if let Some(open) = &toast.open {
                let button =
                    Node::new("toast:open", Role::Button, owl_words::toast::OPEN.get(lang));
                node = node.child(acts.click(
                    button,
                    Message::Sending(crate::sending::Msg::OpenDraft {
                        account: open.account.clone(),
                        draft: open.draft,
                        conversation: open.conversation,
                    }),
                ));
            }
            if toast.undoes() {
                let undo = Node::new("toast:undo", Role::Button, owl_words::toast::UNDO.get(lang));
                node = node.child(acts.click(undo, Message::Triage(Msg::Undo)));
            }
            let close = Node::new(
                "toast:close",
                Role::Button,
                owl_words::toast::CLOSE.get(lang),
            );
            node = node.child(acts.click(close, Message::Triage(Msg::Close)));
            tree.nodes.push(node);
        }
        // The Plus tard picker: a modal dialog, its chooser's field focused.
        if let Some(picker) = &self.triage.picker {
            let mut picked = Acts::default();
            tree.nodes
                .push(picker.accessible(lang, &self.clock, &mut picked));
            acts.extend(picked.map(|msg| Message::Triage(crate::triage::Msg::Later(msg))));
            focus = Some(picker.focus().to_owned());
        }
        if let Some(sheet) = self.sheets.accessible(self.around(), &mut acts) {
            focus = Some(sheet.key.clone());
            tree.nodes.push(sheet);
        }
        tree.focus = focus;
        (tree, acts)
    }
}

/// The accessibility bridge's channel: its sender given to the window,
/// then what AccessKit's thread tells.
pub(super) fn a11y_events() -> impl iced::futures::Stream<Item = A11yMsg> {
    use iced::futures::{SinkExt, StreamExt};
    iced::stream::channel(16, async |mut out| {
        let (tell, mut told) = iced::futures::channel::mpsc::unbounded();
        if out.send(A11yMsg::Ready(tell)).await.is_err() {
            return;
        }
        while let Some(event) = told.next().await {
            if out.send(A11yMsg::Event(event)).await.is_err() {
                return;
            }
        }
    })
}
