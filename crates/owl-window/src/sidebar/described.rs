//! The sidebar for screen readers (window-reading.md, section 13).

use owl_link::{AccountRights, CopyAction, Phase};
use owl_types::AgentsRead;
use owl_words::number::grouped;
use owl_words::{a11y, copy_panel as panel, sidebar as words};

use super::{Context, Group, Message, Sidebar, gmail, group_of, in_order, said};
use crate::a11y::{Acts, Node, Role, join};
use crate::list::Place;
use crate::states::{self, AccountState};

impl Sidebar {
    /// The sidebar for screen readers (section 13): its rooms as buttons
    /// (name, state, counts), each followed by its settings' button (the
    /// gear, there whether it shows or not), the account's places with
    /// their counts, the copy panel a polite live region, "Ouvrir dans Gmail".
    pub fn accessible(&self, cx: Context<'_>, acts: &mut Acts<Message>) -> Node {
        let lang = cx.lang;
        let mut side = Node::new("sidebar", Role::Group, words::ACCOUNTS.get(lang));
        if cx
            .current
            .and_then(|id| cx.accounts.iter().find(|a| &a.id == id))
            .is_some_and(|a| group_of(a) != Group::Kept)
        {
            let new = Node::new("new-message", Role::Button, words::NEW_MESSAGE.get(lang))
                .shortcut(lang, crate::shortcut::NEW);
            side = side.child(acts.click(new, Message::NewMessage));
        }
        let add = Node::new("add-account", Role::Button, words::ADD_ACCOUNT.get(lang));
        side = side.child(acts.click(add, Message::AddAccount));
        let accounts = in_order(cx.accounts);
        let count = accounts.len();
        for (n, account) in accounts.into_iter().enumerate() {
            let (line, _) = self.room_line(cx, account);
            let inbox = self
                .counts
                .get(&account.id)
                .map(|c| c.inbox)
                .unwrap_or_default();
            let unread = if inbox.unread > 0 {
                a11y::unread_n(lang, inbox.unread)
            } else {
                String::new()
            };
            let important = if inbox.important > 0 {
                a11y::important_n(lang, inbox.important)
            } else {
                String::new()
            };
            let name = join(&[account.name.as_str(), &line, &unread, &important]);
            let room = Node::new(format!("room:{}", account.id), Role::Button, name)
                .selected(cx.current == Some(&account.id))
                .set(n + 1, count);
            side = side.child(acts.click(room, Message::Room(account.id.clone())));
            let settings = Node::new(
                format!("settings:{}", account.id),
                Role::Button,
                words::settings(lang, account.name.as_str()),
            );
            side = side.child(acts.click(settings, Message::Settings(account.id.clone())));
        }
        let Some(account) = cx
            .current
            .and_then(|id| cx.accounts.iter().find(|a| &a.id == id))
        else {
            return side;
        };
        let counts = self.counts.get(&account.id).copied().unwrap_or_default();
        let mut places = vec![
            (Place::Inbox, counts.inbox.unread, true),
            (Place::Later, counts.later, false),
            (Place::Drafts, cx.drafts, false),
            (Place::Sent, 0, false),
        ];
        if cx.waiting > 0 {
            places.push((Place::Outbox, cx.waiting, false));
        }
        places.push((Place::AllMail, counts.all_mail, false));
        if account.agents_read == AgentsRead::AllButSetApart && counts.set_apart > 0 {
            places.push((Place::SetApart, counts.set_apart, false));
        }
        if counts.junk {
            places.push((Place::Spam, counts.spam, false));
        }
        for (place, n, unread) in places {
            let count = match (n, unread) {
                (0, _) => String::new(),
                (n, true) => a11y::unread_n(lang, n),
                (n, false) => grouped(lang, n),
            };
            let node = Node::new(
                format!("place:{place:?}"),
                Role::Button,
                join(&[place.title(lang), &count]),
            )
            .selected(cx.place == place);
            side = side.child(acts.click(node, Message::Place(place)));
        }
        if let Some(panel) = self.copy_described(cx, account, acts) {
            side = side.child(panel);
        }
        if gmail(account) {
            let open = Node::new(
                "open-in-gmail",
                Role::Button,
                words::open_in_gmail(lang, account.name.as_str()),
            );
            side = side.child(acts.click(open, Message::OpenInGmail(account.id.clone())));
        }
        side
    }

    /// The copy panel, while the copy runs: what it says, politely, and
    /// Pause or Reprendre.
    fn copy_described(
        &self,
        cx: Context<'_>,
        account: &AccountRights,
        acts: &mut Acts<Message>,
    ) -> Option<Node> {
        if group_of(account) == Group::Kept {
            return None;
        }
        let sync = cx.states.get(&account.id)?;
        if matches!(sync.copy.phase, Phase::NotStarted | Phase::Done) {
            return None;
        }
        let lang = cx.lang;
        let state = AccountState::of(sync, &self.clock);
        let (_, pill) = state.pill(&said(lang, account));
        let name = join(&[
            &panel::title(lang, account.name.as_str()),
            &panel::percent(lang, states::copied_percent(sync)),
            &pill,
        ]);
        let mut node = Node::new("copy", Role::Status, name).polite();
        if state.pausable() {
            let (words, action) = if state == AccountState::Paused {
                (panel::RESUME, CopyAction::Resume)
            } else {
                (panel::PAUSE, CopyAction::Pause)
            };
            let button = Node::new("copy:action", Role::Button, words.get(lang));
            node = node.child(acts.click(button, Message::Copy(account.id.clone(), action)));
        }
        Some(node)
    }
}
