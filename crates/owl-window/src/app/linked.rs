//! The link to the background process as the window follows it
//! (window-reading.md, sections 2 and 3): connected, its accounts and
//! their stores opened; gone, no state shown; its events, each account's
//! state, its accounts, its changes.

use std::path::Path;

use iced::Task;
use owl_link::{Event, Request, ShowSheet, WindowRequest};
use owl_types::AccountId;

use super::{Link, Message, Window, reader_cx};
use crate::link::LinkEvent;
use crate::list::Place;
use crate::sheets;
use crate::stores::Store;

impl Window {
    pub(super) fn on_link(&mut self, event: LinkEvent) -> Task<Message> {
        match event {
            LinkEvent::Started { .. } => {
                self.unlinked(Link::Starting);
                Task::none()
            }
            LinkEvent::Connected(connection) => {
                self.accounts = connection.accounts.accounts.clone();
                self.agents_on = connection.accounts.agents_on;
                self.told_appearance(connection.accounts.appearance);
                crate::composer::spell::set_own(&connection.accounts.spelling);
                for account in &connection.status.accounts {
                    if let Some(sync) = &account.sync {
                        self.states.insert(account.id.clone(), sync.clone());
                    }
                }
                // Reconnected, the stores open stay as they are.
                let stores: Vec<_> = connection
                    .welcome
                    .accounts
                    .iter()
                    .filter(|at| self.store(&at.id).is_none())
                    // The welcome names each store's database: its folder
                    // is the store.
                    .map(|at| {
                        let dir = at
                            .store
                            .parent()
                            .map_or_else(|| self.paths.store_dir(&at.id), Path::to_owned);
                        (at.id.clone(), dir)
                    })
                    .collect();
                self.link = Link::Up(connection);
                let shown = if self.choose_current() {
                    self.show_list(Place::Inbox)
                } else {
                    Task::none()
                };
                // The stores open counted again: changes came meanwhile.
                let open: Vec<AccountId> = self.stores.keys().cloned().collect();
                let mut tasks: Vec<Task<Message>> =
                    open.iter().map(|id| self.recount(id)).collect();
                tasks.extend(stores.into_iter().map(|(id, dir)| self.open(id, dir)));
                tasks.push(shown);
                tasks.push(self.caught_up());
                // A background process started since knows nothing of it.
                if let Some(errno) = self.reader_refused {
                    tasks.push(self.ask(Request::Window(WindowRequest::ReaderRefused { errno })));
                }
                // Nor of the composer open: its draft is taken back.
                tasks.push(self.on_composer(crate::composer::Msg::Relinked));
                // The draft the window before it had open (`--draft`).
                if let (Some(draft), Some(account)) =
                    (self.start_draft.take(), self.current.clone())
                {
                    tasks.push(self.on_sending(crate::sending::Msg::OpenDraft {
                        account,
                        draft,
                        conversation: self.reveal.as_ref().map(|(_, c, _)| *c),
                    }));
                }
                // The desktop's `mailto:` link it was started on.
                if let Some(link) = self.start_mailto.take() {
                    tasks.push(self.open_mailto(link));
                }
                let version = match &self.link {
                    Link::Up(connection) => connection.welcome.version.clone(),
                    _ => String::new(),
                };
                tasks.push(self.welcomed(&version));
                let sheet = self.started_sheet();
                Task::batch(tasks).chain(self.sheets_linked()).chain(sheet)
            }
            LinkEvent::Event(event) => self.on_event(*event),
            LinkEvent::Gone => {
                self.unlinked(Link::Gone);
                Task::none()
            }
            LinkEvent::NotStarted => {
                self.unlinked(Link::NotStarted);
                Task::none()
            }
            LinkEvent::Refused(problem) => {
                let upgrade = self.refused_upgrade(&problem);
                self.unlinked(Link::Refused(problem));
                upgrade
            }
        }
    }

    /// A notification's click with no window open: its sheet over the
    /// account (`--sheet`), once the account's settings are known.
    fn started_sheet(&mut self) -> Task<Message> {
        let known = self
            .current
            .as_ref()
            .is_some_and(|account| self.rights(account).is_some_and(|r| r.settings.is_some()));
        match (known, self.current.clone()) {
            (true, Some(account)) => match self.start_sheet.take() {
                Some(sheet) => self.open_sheet(sheet, account),
                None => Task::none(),
            },
            _ => Task::none(),
        }
    }

    /// The sheet a notification's click names, over `account`.
    fn open_sheet(&mut self, sheet: ShowSheet, account: AccountId) -> Task<Message> {
        match sheet {
            ShowSheet::Reconnect => Task::done(Message::Sheet(sheets::Msg::OpenReconnect(account))),
        }
    }

    /// No background process answers: the window knows no account's
    /// state (no pill, never a stale one); the banner says why.
    pub(super) fn unlinked(&mut self, link: Link) {
        self.link = link;
        self.states.clear();
    }

    pub(super) fn on_event(&mut self, event: Event) -> Task<Message> {
        match event {
            Event::Sync { account, sync } => {
                let was_offline = self.offline(&account);
                self.states.insert(account.clone(), *sync);
                self.state_changed(&account, was_offline);
                Task::none()
            }
            // The tray's click while the window is in front.
            Event::Close => self.close("the tray's click"),
            // Its draft saved, the new program runs in its place.
            Event::Upgrading { .. } => self.upgrade("the background process is upgrading"),
            Event::Show {
                account,
                conversation,
                message,
                activation_token,
                sheet,
                place,
                outbox,
                mailto,
            } => {
                let shown = match &account {
                    Some(account) => self.select(account.clone()),
                    None => Task::none(),
                };
                let opened = match (&account, conversation) {
                    (Some(account), Some(conversation)) => {
                        self.reveal_conversation(account.clone(), conversation, message)
                    }
                    _ => Task::none(),
                };
                // A send stuck: Boîte d'envoi, its entry's bar first.
                if let (Some(account), Some(entry)) = (&account, outbox) {
                    self.sending.put_first(account.clone(), entry.0);
                }
                let placed = match (&account, place.map(Place::from)) {
                    (Some(_), Some(place)) => self.show_place(place),
                    _ => Task::none(),
                };
                // A sign-in that expired: the account's reconnecting sheet.
                let sheet = match (account, sheet) {
                    (Some(account), Some(sheet)) => self.open_sheet(sheet, account),
                    _ => Task::none(),
                };
                let focus = match activation_token {
                    Some(token) => iced::window::latest()
                        .and_then(move |id| super::activated(id, token.clone())),
                    None => iced::window::latest().and_then(iced::window::gain_focus),
                };
                // A `mailto:` link from the desktop: a new message on it.
                let written = match mailto {
                    Some(link) => self.open_mailto(link),
                    None => Task::none(),
                };
                Task::batch([shown, opened, placed, sheet, written, focus])
            }
            Event::Accounts(answer) => {
                self.accounts = answer.accounts;
                self.agents_on = answer.agents_on;
                self.told_appearance(answer.appearance);
                // The spell-check's own words: the text open checked again.
                let spelled = if crate::composer::spell::set_own(&answer.spelling) {
                    self.on_composer(crate::composer::Msg::SpellAgain)
                } else {
                    Task::none()
                };
                let known: Vec<AccountId> = self.accounts.iter().map(|a| a.id.clone()).collect();
                self.stores.retain(|id, _| known.contains(id));
                self.sidebar.keep_only(&known);
                self.sending.keep_only(&known);
                // Another account, its inbox; the same, read again: its
                // rights may have changed what is set apart, and which
                // senders' images show.
                let shown = if self.choose_current() {
                    Task::batch([self.show_list(Place::Inbox), self.caught_up()])
                } else {
                    let shown = self.show_list(self.list.place());
                    let account = self.reader_account();
                    let cx = reader_cx(self.lang, &self.link, &self.accounts, account.as_ref());
                    let images = self.reader.accounts(cx.account).map(Message::Reader);
                    let again = self.reader.changed(&cx).map(Message::Reader);
                    Task::batch([shown, images, again])
                };
                let counted: Vec<Task<Message>> = known.iter().map(|id| self.recount(id)).collect();
                let first = if self.accounts.is_empty() && !self.sheets.is_open() {
                    self.sheets_linked()
                } else {
                    Task::none()
                };
                // A new account: its store, its changes.
                let new: Vec<AccountId> = known
                    .into_iter()
                    .filter(|id| !self.stores.contains_key(id))
                    .collect();
                let client = self.link.client();
                let opened = new.into_iter().map(|id| {
                    let dir = self.paths.store_dir(&id);
                    let open = self.open(id.clone(), dir);
                    match &client {
                        Some(client) => {
                            let client = client.clone();
                            let subscribed = Task::perform(
                                async move { client.subscribe(id, 0).await.map(drop) },
                                |answer| {
                                    if let Err(e) = answer {
                                        tracing::warn!(error = %e, "following a new account");
                                    }
                                    Message::Done
                                },
                            );
                            Task::batch([open, subscribed])
                        }
                        None => open,
                    }
                });
                let opened: Vec<Task<Message>> = opened.collect();
                let sheet = {
                    let (sheets, ctx) = self.sheets_with_ctx();
                    sheets.accounts(&ctx)
                };
                let started = self.started_sheet();
                Task::batch(
                    opened
                        .into_iter()
                        .chain(counted)
                        .chain([shown, first, sheet, started, spelled]),
                )
            }
            Event::Changed { account, kinds, .. } => {
                // Bodies, attachments' texts and index entries alone change
                // no count, no row and no mail held whole: during a copy,
                // nearly every change (smoothness.md, section 1.3).
                let content_only = kinds.content_only();
                let counted = if content_only {
                    Task::none()
                } else {
                    self.recount(&account)
                };
                let searched = self.search.changed(&account).map(Message::Search);
                let listed = if self.current.as_ref() == Some(&account)
                    && (!content_only || self.list.waits_for_bodies())
                {
                    let lists = self
                        .state(&account)
                        .is_some_and(|sync| sync.copy.phase == owl_link::Phase::Headers);
                    self.list.copy_lists(lists);
                    self.list.changed().map(Message::List)
                } else {
                    Task::none()
                };
                let waits = |shown: &crate::reader::Shown| {
                    shown.mails.iter().any(|mail| mail.read.headers_only)
                };
                // What the reader shows may be another account's.
                let read = if self.reader_account().as_ref() == Some(&account)
                    && (!content_only || self.reader.shown().is_some_and(waits))
                {
                    let cx = reader_cx(self.lang, &self.link, &self.accounts, Some(&account));
                    self.reader.changed(&cx).map(Message::Reader)
                } else {
                    Task::none()
                };
                Task::batch([listed, counted, read, searched])
            }
            Event::DesktopAccounts(list) => self.sheet(sheets::Msg::Desktop(list)),
            Event::Survey(survey) => self.sheet(sheets::Msg::Survey(survey)),
            // An agent's gesture is toasted; the rows follow the store
            // through `changed`.
            Event::Gesture(gesture) => self.on_gesture(&gesture),
            // The composer's foot; the rows follow the store through
            // `changed`.
            Event::Draft(draft) => self.on_composer(crate::composer::Msg::Changed(*draft)),
            Event::Outbox(outbox) => self.on_sending(crate::sending::Msg::Event(outbox)),
        }
    }

    /// The account asked for if it is one, else the one shown if it still
    /// is, else the first. Whether it changed.
    fn choose_current(&mut self) -> bool {
        let accounts = &self.accounts;
        if let Some(asked) = self
            .asked
            .take_if(|id| accounts.iter().any(|a| a.id == *id))
        {
            let changed = self.current.as_ref() != Some(&asked);
            self.current = Some(asked);
            return changed;
        }
        let still = self
            .current
            .as_ref()
            .is_some_and(|id| self.rights(id).is_some());
        if !still {
            self.current = self.accounts.first().map(|a| a.id.clone());
        }
        !still
    }

    fn open(&self, account: AccountId, dir: std::path::PathBuf) -> Task<Message> {
        let id = account.clone();
        Task::perform(Store::open(account, dir), move |store| {
            Message::Opened(id.clone(), store)
        })
    }
}
