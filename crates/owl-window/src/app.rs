//! The window's state, its messages and its frame (window-reading.md,
//! sections 2, 3, 4 and 10): the link to the background process and its
//! banners, the stores opened read-only, the scheme from the portal and
//! the account's accent, the header strip under the desktop's title bar,
//! the sidebar and the account's state, the narrow layout.

use std::collections::HashMap;
use std::path::Path;

use iced::widget::{Space, column, container, row, stack, text_input};
use iced::{Alignment, Background, Border, Color, Element, Length, Size, Subscription, Task};
use owl_config::Paths;
use owl_link::{AccountRights, Event, Problem, ReportAnswer, Request, SyncStatus};
use owl_types::{AccountId, AgentsRead};
use owl_words::{Lang, window};

use crate::a11y::{self, Acts, Node, Role, join};
use crate::clock::Clock;
use crate::desktop::{Desktop, google};
use crate::fonts;
use crate::link::{self, Connection, Daemon, LinkEvent, Setup};
use crate::list::{self, List, Place};
use crate::portal;
use crate::reader::{self, Reader};
use crate::search::{self, Search};
use crate::sheets::{self, Sheets};
use crate::sidebar::{self, Sidebar};
use crate::states::{AccountState, Action};
use crate::stores::{Store, StoreFailure};
use crate::theme::{Accent, Look, Scheme};
use crate::ui::{self, Icon, Tone};

/// Under this width the sidebar goes, and the list or the reader fills
/// the window (section 4).
pub const NARROW: f32 = 860.0;

/// What the window starts with.
#[derive(Debug, Clone)]
pub struct Boot {
    pub lang: Lang,
    pub paths: Paths,
    pub daemon: Daemon,
    /// `--account ID`: the tray's, on its account with an important mail.
    pub account: Option<AccountId>,
    /// The session's bus, where the Settings portal is.
    pub session_bus: Option<String>,
    /// What the window starts outside itself (GNOME's Settings, pages,
    /// folders), and the home folder: the session's, or the tests' own.
    pub desktop: Desktop,
    /// What time it is here: the system's, or the tests' fixed one.
    pub clock: Clock,
}

/// Where the link stands.
#[derive(Debug, Clone)]
pub enum Link {
    /// Connecting, or waiting for the background process started.
    Starting,
    Up(Connection),
    /// It went: a banner; the stores stay readable.
    Gone,
    /// The one started did not answer: "Réessayer".
    NotStarted,
    Refused(Problem),
}

#[derive(Debug, Clone)]
pub enum Message {
    Link(LinkEvent),
    Scheme(Scheme),
    Opened(AccountId, Result<Store, StoreFailure>),
    /// "Réessayer": the background process started again.
    Retry,
    /// The header's field and the search in the list's place.
    Search(search::Msg),
    /// The sheets that sign accounts in.
    Sheet(sheets::Msg),
    /// The list's own: its entries and rows, scrolling, keys, clicks.
    List(list::Message),
    /// The reader's: the conversation open, its mails, the reader process.
    Reader(reader::Msg),
    /// The window is open: its scale factor is asked for.
    WindowOpened(iced::window::Id),
    /// Another list of the account shown (the sidebar's places).
    Show(Place),
    /// A minute went by.
    Tick,
    /// A request's answer that changes nothing on screen.
    Done,
    Sidebar(sidebar::Message),
    /// Alt+1…9: the n-th account of the sidebar (from 0).
    Nth(usize),
    /// A banner's action for an account.
    Act(AccountId, Action),
    /// "Régler <compte>": the settings sheet.
    Settings(AccountId),
    /// The background process's report, to copy.
    Report(Result<String, String>),
    /// The window's new size.
    Resized(Size),
    /// Screen readers: their bridge, and what they ask.
    A11y(A11yMsg),
}

/// What comes of the accessibility bridge.
#[derive(Debug, Clone)]
pub enum A11yMsg {
    /// The channel AccessKit's thread tells the window through: the
    /// bridge can start.
    Ready(iced::futures::channel::mpsc::UnboundedSender<a11y::Event>),
    Event(a11y::Event),
    /// The window has the keyboard, or lost it.
    Focused(bool),
}

/// The window on AT-SPI, once its bridge started.
struct Accessible {
    bridge: a11y::Bridge,
    listening: bool,
    /// What a screen reader's click on each node gives.
    acts: HashMap<String, Message>,
}

pub struct Window {
    lang: Lang,
    paths: Paths,
    setup: Setup,
    session_bus: Option<String>,
    scheme: Scheme,
    link: Link,
    accounts: Vec<AccountRights>,
    /// "Les agents (MCP)", in every account, as the daemon last said.
    agents_on: bool,
    states: HashMap<AccountId, SyncStatus>,
    stores: HashMap<AccountId, Result<Store, StoreFailure>>,
    /// The account shown; the one asked for until the accounts are known.
    current: Option<AccountId>,
    search: Search,
    sheets: Sheets,
    list: List,
    sidebar: Sidebar,
    clock: Clock,
    desktop: Desktop,
    width: f32,
    reader: Reader,
    /// What the list or the search had opened when the reader last
    /// followed it.
    followed: Option<Option<(AccountId, list::Opened)>>,
    /// The system refused the reader namespaces of its own (`errno`):
    /// told to the background process, for `hocus-owl status`, at each
    /// connection.
    reader_refused: Option<i32>,
    /// Screen readers are offered the window ([`Window::accessible`]).
    describes: bool,
    accessible: Option<Accessible>,
}

impl Window {
    pub fn new(boot: Boot) -> (Window, Task<Message>) {
        let reader = Reader::new(
            boot.lang,
            reader::Setup {
                desktop: boot.desktop.clone(),
                open_dir: boot.paths.runtime_dir().join("open"),
            },
        );
        let window = Window {
            lang: boot.lang,
            setup: Setup {
                socket: boot.paths.socket(),
                daemon: boot.daemon,
                attempt: 0,
            },
            paths: boot.paths,
            session_bus: boot.session_bus,
            scheme: Scheme::Dark,
            link: Link::Starting,
            accounts: Vec::new(),
            agents_on: true,
            states: HashMap::new(),
            stores: HashMap::new(),
            current: boot.account,
            search: Search::new(boot.clock),
            sheets: Sheets::new(boot.desktop.clone()),
            list: List::new(boot.clock),
            sidebar: Sidebar::new(boot.clock),
            clock: boot.clock,
            desktop: boot.desktop,
            width: 1280.0,
            reader,
            followed: None,
            reader_refused: None,
            describes: false,
            accessible: None,
        };
        (window, Task::none())
    }

    /// The window offered to screen readers, on the session's
    /// accessibility bus: the program's, never the tests' (they read
    /// [`Window::accessible`], or run the bridge on a private bus).
    pub fn describing(mut self) -> Window {
        self.describes = true;
        self
    }

    pub fn lang(&self) -> Lang {
        self.lang
    }

    pub fn link(&self) -> &Link {
        &self.link
    }

    pub fn scheme(&self) -> Scheme {
        self.scheme
    }

    pub fn current(&self) -> Option<&AccountId> {
        self.current.as_ref()
    }

    /// The stores open, by account.
    pub fn store(&self, account: &AccountId) -> Option<&Store> {
        self.stores.get(account).and_then(|s| s.as_ref().ok())
    }

    /// The sheets: adding an account, signing one in again, its settings.
    pub fn sheets(&self) -> &Sheets {
        &self.sheets
    }

    /// The list shown.
    pub fn list(&self) -> &List {
        &self.list
    }

    /// The reader's pane.
    pub fn reader(&self) -> &Reader {
        &self.reader
    }

    /// "Les agents (MCP)", in every account, as the daemon last said.
    pub fn agents_on(&self) -> bool {
        self.agents_on
    }

    /// The accounts, as the background process last told them.
    pub fn accounts(&self) -> &[AccountRights] {
        &self.accounts
    }

    /// The search: the header's field, and the results in the list's
    /// place while one is shown.
    pub fn search(&self) -> &Search {
        &self.search
    }

    /// What the reader shows: a search's result, else the list's
    /// conversation, with its account.
    pub fn opened(&self) -> Option<(AccountId, list::Opened)> {
        if self.search.is_shown() {
            return self.search.opened().cloned();
        }
        Some((self.current.clone()?, self.list.opened()?))
    }

    /// An account's state, while the background process answers.
    pub fn state(&self, account: &AccountId) -> Option<&SyncStatus> {
        self.states.get(account)
    }

    /// The sidebar, and what it counted.
    pub fn sidebar(&self) -> &Sidebar {
        &self.sidebar
    }

    /// Whether the window is narrow: no sidebar, the list or the reader.
    pub fn narrow(&self) -> bool {
        self.width < NARROW
    }

    fn rights(&self, account: &AccountId) -> Option<&AccountRights> {
        self.accounts.iter().find(|a| &a.id == account)
    }

    /// The scheme's tokens and the current account's colour.
    pub fn look(&self) -> Look {
        let accent = self
            .current
            .as_ref()
            .and_then(|id| self.rights(id))
            .and_then(|a| a.settings.as_ref())
            .map(|s| Accent::of_colour(&s.colour, self.scheme))
            .unwrap_or_else(|| Accent::none(self.scheme));
        Look::new(self.scheme, accent)
    }

    pub fn theme(&self) -> iced::Theme {
        self.look().theme()
    }

    pub fn subscription(&self) -> Subscription<Message> {
        let mut all = vec![
            Subscription::run_with(self.setup.clone(), link_events).map(Message::Link),
            Subscription::run_with(self.session_bus.clone(), schemes).map(Message::Scheme),
            self.sheets.subscription(),
            self.reader.subscription().map(Message::Reader),
            iced::window::open_events().map(Message::WindowOpened),
            iced::time::every(std::time::Duration::from_secs(60)).map(|_| Message::Tick),
            iced::window::resize_events().map(|(_, size)| Message::Resized(size)),
        ];
        // A sheet open takes the keyboard, Alt+1…9 included; a search
        // shown takes the list's keys, and Escape from its field.
        if !self.sheets.is_open() {
            all.push(iced::keyboard::listen().filter_map(key));
            if self.search.is_shown() {
                all.push(iced::event::listen_with(escape_from_field));
            }
            all.push(iced::keyboard::listen().filter_map(slash_key));
            all.push(iced::keyboard::listen().filter_map(account_key));
        }
        if self.describes {
            all.push(Subscription::run(a11y_events).map(Message::A11y));
            all.push(iced::event::listen_with(|event, _, _| match event {
                iced::Event::Window(iced::window::Event::Focused) => {
                    Some(Message::A11y(A11yMsg::Focused(true)))
                }
                iced::Event::Window(iced::window::Event::Unfocused) => {
                    Some(Message::A11y(A11yMsg::Focused(false)))
                }
                _ => None,
            }));
        }
        // Frames only while a spinner turns.
        if !self.narrow() && self.sidebar.spinning(&self.side_context(self.look())) {
            all.push(
                iced::window::frames().map(|at| Message::Sidebar(sidebar::Message::Frame(at))),
            );
        }
        Subscription::batch(all)
    }

    /// `message` handled; the reader then follows what the list opened;
    /// a screen reader listening is told what changed.
    pub fn update(&mut self, message: Message) -> Task<Message> {
        let task = self.step(message);
        let task = Task::batch([task, self.follow_list()]);
        self.describe();
        task
    }

    /// The tree handed to the bridge, while a screen reader listens.
    fn describe(&mut self) {
        if !self.accessible.as_ref().is_some_and(|a| a.listening) {
            return;
        }
        let (tree, acts) = self.accessible();
        if let Some(accessible) = &mut self.accessible {
            accessible.acts = acts.on.into_iter().collect();
            accessible.bridge.show(tree);
        }
    }

    fn on_a11y(&mut self, msg: A11yMsg) -> Task<Message> {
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

    fn step(&mut self, message: Message) -> Task<Message> {
        match message {
            Message::Link(event) => self.on_link(event),
            Message::Scheme(scheme) => {
                self.scheme = scheme;
                self.reader.set_scheme(scheme).map(Message::Reader)
            }
            Message::Opened(account, store) => {
                if let Err(e) = &store {
                    tracing::error!(%account, error = %e, "a store does not open");
                }
                let current = self.current.as_ref() == Some(&account);
                self.stores.insert(account.clone(), store);
                let counted = self.recount(&account);
                if current {
                    Task::batch([self.show_list(self.list.place()), counted])
                } else {
                    counted
                }
            }
            Message::Retry => {
                self.setup.attempt += 1;
                self.unlinked(Link::Starting);
                Task::none()
            }
            Message::Search(msg) => {
                let ctx = self.search_ctx();
                self.search.update(msg, &ctx).map(Message::Search)
            }
            Message::Sheet(msg) => self.sheet(msg),
            // A sheet open takes the keyboard: the list's keys do not
            // reach the list behind it.
            Message::List(list::Message::Key(_)) | Message::Reader(reader::Msg::Key(_))
                if self.sheets.is_open() =>
            {
                Task::none()
            }
            // The reader's sheet or popover first: Escape closes it.
            Message::List(list::Message::Key(list::Key::Back)) if self.reader.modal() => {
                self.reader_update(reader::Msg::Key(reader::Key::Close))
            }
            Message::List(list::Message::Key(_)) | Message::Reader(reader::Msg::Key(_))
                if self.reader.modal() =>
            {
                Task::none()
            }
            // Enter on a link of the mail's opens it.
            Message::List(list::Message::Key(list::Key::Open)) if self.reader.link_focused() => {
                self.reader_update(reader::Msg::Key(reader::Key::Open))
            }
            // A search shown takes the list's keys; `u` and Escape close
            // the conversation shown, then the search.
            Message::List(list::Message::Key(key)) if self.search.is_shown() => {
                let key = match key {
                    list::Key::Next => search::Key::Next,
                    list::Key::Previous => search::Key::Previous,
                    list::Key::Open => search::Key::Open,
                    list::Key::Back => search::Key::Escape,
                    list::Key::Expand | list::Key::Collapse => return Task::none(),
                };
                self.step(Message::Search(search::Msg::Key(key)))
            }
            Message::List(message) => self.list.update(message).map(Message::List),
            Message::Reader(msg) => {
                let told = self.refused(&msg);
                Task::batch([told, self.reader_update(msg)])
            }
            Message::WindowOpened(id) => iced::window::scale_factor(id)
                .map(|scale| Message::Reader(reader::Msg::Scale(scale))),
            Message::Show(place) => {
                self.search.clear();
                self.show_list(place)
            }
            Message::Tick => {
                self.list.tick();
                Task::none()
            }
            Message::Done => Task::none(),
            Message::Sidebar(message) => self.on_sidebar(message),
            // A sheet open takes the keyboard.
            Message::Nth(_) if self.sheets.is_open() => Task::none(),
            Message::Nth(n) => {
                let account = sidebar::in_order(&self.accounts)
                    .get(n)
                    .map(|a| a.id.clone());
                match account {
                    Some(account) => self.select(account),
                    None => Task::none(),
                }
            }
            Message::Act(account, action) => self.act(account, action),
            Message::Settings(account) => self.sheet(sheets::Msg::OpenSettings(account)),
            Message::Report(report) => match report {
                Ok(report) => iced::clipboard::write(report),
                Err(e) => {
                    tracing::warn!(error = %e, "the report did not come");
                    Task::none()
                }
            },
            Message::A11y(msg) => self.on_a11y(msg),
            Message::Resized(size) => {
                self.width = size.width;
                let pane = if self.narrow() {
                    size.width
                } else {
                    size.width - sidebar::WIDTH - list::WIDTH
                };
                self.reader.pane(pane);
                Task::none()
            }
        }
    }

    /// A reader started without namespaces of its own: the background
    /// process told, once.
    fn refused(&mut self, msg: &reader::Msg) -> Task<Message> {
        let reader::Msg::Hosted(reader::process::Hosted::Ready {
            isolation: owl_reader::Isolation::Refused { errno },
            ..
        }) = msg
        else {
            return Task::none();
        };
        if self.reader_refused.replace(*errno).is_some() {
            return Task::none();
        }
        self.ask(Request::ReaderRefused { errno: *errno })
    }

    fn reader_update(&mut self, msg: reader::Msg) -> Task<Message> {
        let account = self.reader_account();
        let cx = reader_cx(self.lang, &self.link, &self.accounts, account.as_ref());
        self.reader.update(msg, &cx).map(Message::Reader)
    }

    /// The account of what the reader shows (a search's result may be
    /// another's), else the one shown: its rights are the reader's.
    fn reader_account(&self) -> Option<AccountId> {
        self.reader
            .shown()
            .map(|shown| shown.account.clone())
            .or_else(|| self.current.clone())
    }

    /// The reader shows what the list or the search opened, when that
    /// changed; a search's result found in an attachment, its excerpt.
    fn follow_list(&mut self) -> Task<Message> {
        let now = self.opened();
        if self.followed.as_ref() == Some(&now) {
            return Task::none();
        }
        self.followed = Some(now.clone());
        let opened = now.and_then(|(account, opened)| {
            let store = self.store(&account)?.clone();
            Some((account, store, opened))
        });
        let found = match (&opened, self.search.opened_found()) {
            (Some((account, _, _)), Some((query, found))) => Some(reader::Found {
                account: account.clone(),
                message: found.message,
                attachment: found.attachment,
                name: found
                    .name
                    .clone()
                    .unwrap_or_else(|| found.mime_type.clone()),
                query: query.clone(),
            }),
            _ => None,
        };
        let account = opened.as_ref().map(|(account, _, _)| account.clone());
        let cx = reader_cx(self.lang, &self.link, &self.accounts, account.as_ref());
        let shown = self.reader.show(opened, &cx).map(Message::Reader);
        let found = self.reader.find(found, &cx).map(Message::Reader);
        Task::batch([shown, found])
    }

    fn on_sidebar(&mut self, message: sidebar::Message) -> Task<Message> {
        match message {
            sidebar::Message::Room(account) => self.select(account),
            sidebar::Message::Place(place) => {
                self.search.clear();
                self.show_list(place)
            }
            sidebar::Message::Settings(account) => Task::done(Message::Settings(account)),
            sidebar::Message::AddAccount => Task::done(Message::Sheet(sheets::Msg::OpenAdd)),
            sidebar::Message::OpenInGmail(account) => match self.address(&account) {
                Some(address) => self.page(google::gmail(&address)),
                None => Task::none(),
            },
            sidebar::Message::Copy(account, action) => self.ask(Request::Copy { account, action }),
            message @ (sidebar::Message::Counted(..) | sidebar::Message::Frame(_)) => {
                self.sidebar.update(message).map(Message::Sidebar)
            }
        }
    }

    /// `account` shown: its inbox; an on-demand one caught up.
    fn select(&mut self, account: AccountId) -> Task<Message> {
        if self.current.as_ref() == Some(&account) || self.rights(&account).is_none() {
            return Task::none();
        }
        self.current = Some(account);
        let ctx = self.search_ctx();
        let searched = self.search.follow(&ctx).map(Message::Search);
        Task::batch([self.show_list(Place::Inbox), self.caught_up(), searched])
    }

    /// The accounts a search may look in, in the sidebar's order, with
    /// their stores.
    fn search_ctx(&self) -> search::Ctx {
        let targets = sidebar::in_order(&self.accounts)
            .into_iter()
            .filter_map(|account| {
                let settings = account.settings.as_ref()?;
                Some(search::Target {
                    id: account.id.clone(),
                    name: account.name.clone(),
                    colour: settings.colour.clone(),
                    gmail: sidebar::gmail(account),
                    kept: settings.kept,
                    store: self.store(&account.id).cloned(),
                    apart: agents_apart(account),
                })
            })
            .collect();
        search::Ctx {
            targets,
            current: self.current.clone(),
        }
    }

    /// The account shown, when it is on demand: caught up now, as when it
    /// is opened (section 8).
    fn caught_up(&self) -> Task<Message> {
        let Some(account) = self.current.as_ref().and_then(|id| self.rights(id)) else {
            return Task::none();
        };
        if !sidebar::on_demand(account) {
            return Task::none();
        }
        self.ask(Request::CatchUp {
            account: account.id.clone(),
        })
    }

    fn address(&self, account: &AccountId) -> Option<String> {
        self.rights(account)
            .and_then(|a| a.settings.as_ref())
            .map(|s| s.address.clone())
    }

    /// A banner's action.
    fn act(&mut self, account: AccountId, action: Action) -> Task<Message> {
        let address = self.address(&account).unwrap_or_default();
        match action {
            Action::SeeBeforeCopying => Task::done(Message::Sheet(sheets::Msg::SeeBefore(account))),
            Action::SignInAgain | Action::PasteNew => {
                Task::done(Message::Sheet(sheets::Msg::OpenReconnect(account)))
            }
            // Signing in another way: the add sheet's "Un serveur IMAP";
            // the same address keeps its account.
            Action::ImapServer => Task::done(Message::Sheet(sheets::Msg::OpenAdd)),
            Action::OpenOnlineAccounts => {
                let program = self.desktop.online_accounts.clone();
                Task::perform(
                    async move { program.start(&[]).map_err(|e| e.to_string()) },
                    opened,
                )
            }
            Action::CreateAppPassword => self.page(google::app_passwords(&address)),
            Action::OpenGmailSettings(page) => self.page(google::settings(&address, page)),
            Action::SeeStorage => self.page(google::storage(&address)),
            Action::ShowCopy => {
                let dir = self.paths.store_dir(&account);
                Task::perform(self.desktop.clone().open_folder(dir), opened)
            }
            Action::CopyReport => {
                let Link::Up(connection) = &self.link else {
                    return Task::none();
                };
                let client = connection.client.clone();
                Task::perform(
                    async move { client.typed::<ReportAnswer>(Request::Report).await },
                    |answer| Message::Report(answer.map(|a| a.report).map_err(|e| e.to_string())),
                )
            }
        }
    }

    /// A page in the browser.
    fn page(&self, uri: String) -> Task<Message> {
        Task::perform(self.desktop.clone().open_page(uri), opened)
    }

    /// A request to the background process, when the link is up, whose
    /// answer changes nothing on screen (its events do); a refusal logged.
    fn ask(&self, request: Request) -> Task<Message> {
        let Link::Up(connection) = &self.link else {
            return Task::none();
        };
        let client = connection.client.clone();
        Task::perform(
            async move { client.call(request).await.map(drop) },
            |done| {
                if let Err(e) = done {
                    tracing::warn!(error = %e, "a request was refused");
                }
                Message::Done
            },
        )
    }

    /// The counts of `account` read again.
    fn recount(&mut self, account: &AccountId) -> Task<Message> {
        let Some(store) = self.store(account).cloned() else {
            return Task::none();
        };
        let apart = self.rights(account).and_then(agents_apart);
        self.sidebar
            .count(account.clone(), store, apart)
            .map(Message::Sidebar)
    }

    /// A sheet's message; the account and the list it names shown once
    /// it closes. The last account removed: the first-start sheet.
    fn sheet(&mut self, msg: sheets::Msg) -> Task<Message> {
        let ctx = sheets::Ctx {
            lang: self.lang,
            paths: &self.paths,
            client: self.client(),
            accounts: &self.accounts,
            states: &self.states,
            stores: &self.stores,
        };
        let settings = self.sheets.settings().is_some();
        let (task, show) = self.sheets.update(msg, &ctx);
        let shown = match show {
            Some((account, Place::Inbox)) => self.select(account),
            // "Voir lesquelles": that list, as the sidebar's place would.
            Some((account, place)) => {
                let selected = self.select(account);
                self.search.clear();
                Task::batch([selected, self.show_list(place)])
            }
            None => Task::none(),
        };
        // The settings sheet closed on the last account's removal: the
        // accounts' event came while it waited for its answer. (The add
        // sheet closes before its account is told: never then.)
        let linked = matches!(self.link, Link::Up(_));
        let first = if settings && linked && self.accounts.is_empty() && !self.sheets.is_open() {
            self.sheets_linked()
        } else {
            Task::none()
        };
        Task::batch([task, shown, first])
    }

    /// No account: the first-start sheet; a sheet open follows the link
    /// that came up.
    fn sheets_linked(&mut self) -> Task<Message> {
        let ctx = sheets::Ctx {
            lang: self.lang,
            paths: &self.paths,
            client: self.client(),
            accounts: &self.accounts,
            states: &self.states,
            stores: &self.stores,
        };
        if self.accounts.is_empty() && !self.sheets.is_open() {
            self.sheets.first_start(&ctx)
        } else {
            self.sheets.linked(&ctx)
        }
    }

    fn client(&self) -> Option<std::sync::Arc<owl_link::Client>> {
        match &self.link {
            Link::Up(connection) => Some(connection.client.clone()),
            _ => None,
        }
    }

    /// The current account's `place`, once its store is open.
    fn show_list(&mut self, place: Place) -> Task<Message> {
        let Some(account) = self.current.clone() else {
            self.list.clear();
            return Task::none();
        };
        let Some(store) = self.store(&account).cloned() else {
            return Task::none();
        };
        let apart = self.rights(&account).and_then(agents_apart);
        self.list
            .show(account, store, apart, place)
            .map(Message::List)
    }

    fn on_link(&mut self, event: LinkEvent) -> Task<Message> {
        match event {
            LinkEvent::Started { .. } => {
                self.unlinked(Link::Starting);
                Task::none()
            }
            LinkEvent::Connected(connection) => {
                self.accounts = connection.accounts.accounts.clone();
                self.agents_on = connection.accounts.agents_on;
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
                    tasks.push(self.ask(Request::ReaderRefused { errno }));
                }
                Task::batch(tasks).chain(self.sheets_linked())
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
                self.unlinked(Link::Refused(problem));
                Task::none()
            }
        }
    }

    /// No background process answers: the window knows no account's
    /// state (no pill, never a stale one); the banner says why.
    fn unlinked(&mut self, link: Link) {
        self.link = link;
        self.states.clear();
    }

    fn on_event(&mut self, event: Event) -> Task<Message> {
        match event {
            Event::Sync { account, sync } => {
                self.states.insert(account, *sync);
                Task::none()
            }
            Event::Show { account } => {
                let shown = match account {
                    Some(account) => self.select(account),
                    None => Task::none(),
                };
                Task::batch([
                    shown,
                    iced::window::latest().and_then(iced::window::gain_focus),
                ])
            }
            Event::Accounts(answer) => {
                self.accounts = answer.accounts;
                self.agents_on = answer.agents_on;
                let known: Vec<AccountId> = self.accounts.iter().map(|a| a.id.clone()).collect();
                self.stores.retain(|id, _| known.contains(id));
                self.sidebar.keep_only(&known);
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
                let client = self.client();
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
                    let ctx = sheets::Ctx {
                        lang: self.lang,
                        paths: &self.paths,
                        client: self.client(),
                        accounts: &self.accounts,
                        states: &self.states,
                        stores: &self.stores,
                    };
                    self.sheets.accounts(&ctx)
                };
                Task::batch(
                    opened
                        .into_iter()
                        .chain(counted)
                        .chain([shown, first, sheet]),
                )
            }
            Event::Changed { account, .. } => {
                let counted = self.recount(&account);
                let searched = self.search.changed(&account).map(Message::Search);
                let listed = if self.current.as_ref() == Some(&account) {
                    self.list.changed().map(Message::List)
                } else {
                    Task::none()
                };
                // What the reader shows may be another account's.
                let read = if self.reader_account().as_ref() == Some(&account) {
                    let cx = reader_cx(self.lang, &self.link, &self.accounts, Some(&account));
                    self.reader.changed(&cx).map(Message::Reader)
                } else {
                    Task::none()
                };
                Task::batch([listed, counted, read, searched])
            }
            Event::DesktopAccounts(list) => self.sheet(sheets::Msg::Desktop(list)),
            Event::Survey(survey) => self.sheet(sheets::Msg::Survey(survey)),
        }
    }

    /// The account asked for if it is one, else the one shown if it still
    /// is, else the first. Whether it changed.
    fn choose_current(&mut self) -> bool {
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

    pub fn view(&self) -> Element<'_, Message> {
        let look = self.look();
        let mut page = column![header(self, look)];
        for banner in self.banners(look) {
            page = page.push(banner);
        }
        let mut panes = row![].height(Length::Fill);
        if !self.narrow() {
            panes = panes.push(
                self.sidebar
                    .view(self.side_context(look))
                    .map(Message::Sidebar),
            );
        }
        page = page.push(panes.push(self.panes(look)));
        let win = look.t.win;
        let page: Element<'_, Message> = container(page)
            .width(Length::Fill)
            .height(Length::Fill)
            .style(move |_| container::Style {
                background: Some(win.into()),
                ..container::Style::default()
            })
            .into();
        let page = match self.reader.link_sheet(look, self.lang, Message::Reader) {
            Some(sheet) => sheet.over(page, Some(Message::Reader(reader::Msg::CloseSheet))),
            None => page,
        };
        let around = sheets::Around {
            lang: self.lang,
            current: self.current.as_ref(),
            scheme: self.scheme,
            accounts: &self.accounts,
            states: &self.states,
            clock: self.clock,
            agents_on: self.agents_on,
        };
        self.sheets.view(around, page)
    }

    fn side_context(&self, look: Look) -> sidebar::Context<'_> {
        sidebar::Context {
            look,
            lang: self.lang,
            accounts: &self.accounts,
            states: &self.states,
            current: self.current.as_ref(),
            place: self.list.place(),
        }
    }

    /// The current account's state, while the background process says it.
    fn current_state(&self) -> Option<(&AccountRights, AccountState)> {
        let account = self.current.as_ref().and_then(|id| self.rights(id))?;
        if sidebar::group_of(account) == sidebar::Group::Kept {
            return None;
        }
        let sync = self.state(&account.id)?;
        Some((account, AccountState::of(sync, &self.clock)))
    }

    /// The list and the reader, once an account is shown; narrow, the
    /// list, or the reader with its way back.
    fn panes(&self, look: Look) -> Element<'_, Message> {
        let paper = look.t.paper;
        let narrow = self.narrow();
        let Some(account) = self.current.as_ref().and_then(|id| self.rights(id)) else {
            return Space::new().width(Length::Fill).height(Length::Fill).into();
        };
        if self.store(&account.id).is_none() {
            return Space::new().width(Length::Fill).height(Length::Fill).into();
        }
        let reader = |top: Option<Element<'static, Message>>| {
            let mut inside = column![];
            if let Some(top) = top {
                inside = inside.push(top);
            }
            // A search's result may be another account's.
            let reading = self
                .reader
                .shown()
                .and_then(|shown| self.rights(&shown.account))
                .unwrap_or(account);
            let read = reader::Cx {
                look,
                lang: self.lang,
                clock: self.clock,
                account: Some(reading),
                state: self.state(&reading.id),
                linked: matches!(self.link, Link::Up(_)),
            };
            container(inside.push(self.reader.view(read).map(Message::Reader)))
                .width(Length::Fill)
                .height(Length::Fill)
                .style(move |_| container::Style {
                    background: Some(paper.into()),
                    ..container::Style::default()
                })
        };
        let searching = self.search.is_shown();
        if narrow && self.opened().is_some() {
            let back = if searching {
                Message::Search(search::Msg::Key(search::Key::Back))
            } else {
                Message::List(list::Message::Key(list::Key::Back))
            };
            let back = container(row![ui::tool(look, Icon::ChevronLeft, 30.0, back)])
                .padding([8, 12])
                .width(Length::Fill);
            let top = column![back, ui::banner::rule(look.t.div)];
            return reader(Some(top.into())).into();
        }
        let list = if searching {
            let cx = search::Context {
                look,
                lang: self.lang,
                fill: narrow,
            };
            self.search.view(cx).map(Message::Search)
        } else {
            let cx = list::Context {
                look,
                lang: self.lang,
                account: account.name.as_str(),
                gmail: sidebar::gmail(account),
                fill: narrow,
            };
            self.list.view(cx).map(Message::List)
        };
        if narrow {
            return list;
        }
        row![list, reader(None)].height(Length::Fill).into()
    }

    /// The link's banners (the background process gone, not started, of
    /// another version), else the current account's state's.
    fn banners(&self, look: Look) -> Vec<Element<'_, Message>> {
        self.banners_said()
            .into_iter()
            .map(|said| {
                let mut banner = ui::banner(look, said.tone, said.title);
                if let Some(line) = said.line {
                    banner = banner.line(line);
                }
                for (words, message, primary) in said.actions {
                    let mut button = ui::button(look, words).small().on_press(message);
                    if primary {
                        button = button.primary();
                    }
                    banner = banner.action(button);
                }
                banner.into()
            })
            .collect()
    }

    /// What the banners say and offer, for the view and screen readers.
    fn banners_said(&self) -> Vec<BannerSaid> {
        let lang = self.lang;
        let said = |tone, title: &str| BannerSaid {
            tone,
            title: title.to_owned(),
            line: None,
            actions: Vec::new(),
        };
        match &self.link {
            Link::Gone => vec![BannerSaid {
                line: Some(window::RECONNECTING.get(lang).to_owned()),
                ..said(Tone::Warning, window::DAEMON_GONE.get(lang))
            }],
            Link::NotStarted => vec![BannerSaid {
                actions: vec![(window::RETRY.get(lang).to_owned(), Message::Retry, true)],
                ..said(Tone::Warning, window::DAEMON_NOT_STARTED.get(lang))
            }],
            Link::Refused(problem) => {
                vec![said(Tone::Warning, crate::words::refusal(lang, problem))]
            }
            // The states are the background process's: none until it
            // answered, none once it went.
            Link::Starting | Link::Up(_) => {
                let Some((account, state)) = self.current_state() else {
                    return Vec::new();
                };
                let Some(banner) = state.banner(&sidebar::said(lang, account)) else {
                    return Vec::new();
                };
                vec![BannerSaid {
                    tone: banner.tone,
                    title: banner.title,
                    line: None,
                    actions: banner
                        .actions
                        .into_iter()
                        .map(|(action, primary)| {
                            (
                                action.words(lang).to_owned(),
                                Message::Act(account.id.clone(), action),
                                primary,
                            )
                        })
                        .collect(),
                }]
            }
        }
    }

    /// The window for screen readers (section 13), built from what it
    /// shows: its name, the banners (polite), the search field, the
    /// sidebar, the list or the search, the reader, and a sheet open as a
    /// modal dialog; with what each node's click gives.
    pub fn accessible(&self) -> (a11y::Tree, Acts<Message>) {
        let lang = self.lang;
        let look = self.look();
        let mut acts: Acts<Message> = Acts::default();
        let account = self.current.as_ref().and_then(|id| self.rights(id));
        let mut tree = a11y::Tree::new(join(&[
            crate::APP_ID,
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
        let placeholder = match account {
            Some(a) => window::search_in(lang, a.name.as_str()),
            None => window::SEARCH.get(lang).to_owned(),
        };
        tree.nodes.push(
            Node::new("search-field", Role::TextField, placeholder).value(self.search.draft()),
        );
        if let Some((account, state)) = self.current_state() {
            let (_, words) = state.pill(&sidebar::said(lang, account));
            tree.nodes
                .push(Node::new("state", Role::Status, words).polite());
        }
        if !self.narrow() {
            let mut side = Acts::default();
            tree.nodes
                .push(self.sidebar.accessible(self.side_context(look), &mut side));
            acts.extend(side.map(Message::Sidebar));
        }
        let mut focus = None;
        if let Some(account) = account.filter(|a| self.store(&a.id).is_some()) {
            if self.search.is_shown() {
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
                    &mut listed,
                ));
                acts.extend(listed.map(Message::List));
                focus = self.list.cursor_key();
            }
            let reading = self
                .reader
                .shown()
                .and_then(|shown| self.rights(&shown.account))
                .unwrap_or(account);
            let cx = reader::Cx {
                look,
                lang,
                clock: self.clock,
                account: Some(reading),
                state: self.state(&reading.id),
                linked: matches!(self.link, Link::Up(_)),
            };
            let mut read = Acts::default();
            if let Some(described) = self.reader.accessible(cx, &mut read) {
                tree.nodes.push(described.node);
                tree.subtrees = described.subtrees;
                focus = described.focus.or(focus);
            }
            if let Some(sheet) = self.reader.link_sheet_accessible(lang, &mut read) {
                focus = Some(sheet.key.clone());
                tree.nodes.push(sheet);
            }
            acts.extend(read.map(Message::Reader));
        }
        let around = sheets::Around {
            lang,
            current: self.current.as_ref(),
            scheme: self.scheme,
            accounts: &self.accounts,
            states: &self.states,
            clock: self.clock,
            agents_on: self.agents_on,
        };
        if let Some(sheet) = self.sheets.accessible(around, &mut acts) {
            focus = Some(sheet.key.clone());
            tree.nodes.push(sheet);
        }
        tree.focus = focus;
        (tree, acts)
    }
}

/// A banner's words and actions.
struct BannerSaid {
    tone: Tone,
    title: String,
    line: Option<String>,
    /// Each button's words, what it gives, whether it is the main one.
    actions: Vec<(String, Message, bool)>,
}

/// The header strip (the mockup's `.wh`): the owl on the account's
/// colour, the account's name and address, the search field, the state's
/// pill; no window controls (the desktop's title bar is above).
fn header<'a>(w: &'a Window, look: Look) -> Element<'a, Message> {
    let t = look.t;
    let accent = look.accent;
    let owl = container(ui::icon(Icon::Owl, 18.0, t.on_acc))
        .center(28)
        .style(move |_| container::Style {
            background: Some(accent.acc.into()),
            border: Border::default().rounded(8.0),
            ..container::Style::default()
        });
    let account = w.current.as_ref().and_then(|id| w.rights(id));
    let mut id = row![owl].spacing(9).align_y(Alignment::Center);
    if let Some(account) = account.filter(|_| !w.narrow()) {
        id = id.push(
            ui::text(account.name.clone())
                .size(12.5)
                .font(fonts::MANROPE_BOLD)
                .color(accent.text),
        );
        if let Some(settings) = &account.settings {
            id = id.push(ui::text(settings.address.clone()).size(12.5).color(t.dim));
        }
    }
    let placeholder = match account {
        Some(a) => window::search_in(w.lang, a.name.as_str()),
        None => window::SEARCH.get(w.lang).to_owned(),
    };
    let mut right = row![].spacing(6).align_y(Alignment::Center);
    // Narrow, the mockup keeps the field alone with the owl.
    let narrow = w.narrow();
    if !narrow && let Some((account, state)) = w.current_state() {
        let (dot, words) = state.pill(&sidebar::said(w.lang, account));
        right = right.push(ui::pill(look, dot, words));
    }
    // The account at its width (cut past 340 px), the field growing to
    // 620 px, the pill at the right end. iced gives a filling child at
    // least its share: the field's 620 px are kept inside a filling
    // container.
    let strip = row![
        container(id).max_width(340),
        container(search_field(
            look,
            placeholder,
            w.search.draft(),
            account.is_some()
        ))
        .width(Length::Fill),
        right,
    ]
    .spacing(12)
    .align_y(Alignment::Center);
    column![
        container(strip)
            .height(46)
            .width(Length::Fill)
            .align_y(Alignment::Center)
            .padding(iced::Padding {
                top: 0.0,
                right: 10.0,
                bottom: 0.0,
                left: 14.0,
            }),
        underline(look),
    ]
    .into()
}

/// The header's field (`.srch-in`): `/` focuses it, Enter runs it.
fn search_field<'a>(
    look: Look,
    placeholder: String,
    value: &'a str,
    enabled: bool,
) -> Element<'a, Message> {
    let t = look.t;
    let mut input = text_input(&placeholder, value)
        .id(search::field_id())
        .size(13.5)
        .font(fonts::MANROPE)
        .padding(0)
        .width(Length::Fill)
        .style(move |_, _| text_input::Style {
            background: Background::Color(Color::TRANSPARENT),
            border: Border::default(),
            icon: t.dim,
            placeholder: t.faint,
            value: t.text,
            selection: look.accent.bg,
        });
    if enabled {
        input = input
            .on_input(|words| Message::Search(search::Msg::Input(words)))
            .on_submit(Message::Search(search::Msg::Run));
    }
    let (background, rim) = (t.seg, t.rim);
    container(
        row![
            ui::icon(Icon::Search, 15.0, t.dim),
            input,
            ui::key(look, "/", false),
        ]
        .spacing(8)
        .align_y(Alignment::Center),
    )
    .height(34)
    .max_width(620)
    .width(Length::Fill)
    .padding([0, 10])
    .align_y(Alignment::Center)
    .style(move |_| container::Style {
        background: Some(background.into()),
        border: Border::default().rounded(10.0).color(rim).width(1.0),
        ..container::Style::default()
    })
    .into()
}

/// The header's bottom: its line, and over it the account's colour fading
/// out by 70 % of the width.
fn underline<'a>(look: Look) -> Element<'a, Message> {
    let line = look.accent.line;
    let fade = iced::gradient::Linear::new(iced::Degrees(90.0))
        .add_stop(0.0, line)
        .add_stop(0.7, Color { a: 0.0, ..line });
    stack![
        column![
            Space::new().width(Length::Fill).height(1),
            ui::banner::rule(look.t.div),
        ],
        container(Space::new().width(Length::Fill).height(2)).style(move |_| container::Style {
            background: Some(Background::Gradient(fade.into())),
            ..container::Style::default()
        }),
    ]
    .into()
}

/// The accessibility bridge's channel: its sender given to the window,
/// then what AccessKit's thread tells.
fn a11y_events() -> impl iced::futures::Stream<Item = A11yMsg> {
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

fn link_events(setup: &Setup) -> impl iced::futures::Stream<Item = LinkEvent> + use<> {
    let setup = setup.clone();
    iced::stream::channel(64, async move |out| link::run(setup, out).await)
}

fn schemes(bus: &Option<String>) -> impl iced::futures::Stream<Item = Scheme> + use<> {
    let bus = bus.clone();
    iced::stream::channel(4, async move |out| portal::run(bus, out).await)
}

/// What agents do not read of `account`, when they read all but what is
/// set apart: its toggles and senders (search-mcp.md, section 7).
pub(crate) fn agents_apart(account: &AccountRights) -> Option<owl_store::AgentsApart> {
    if account.agents_read != AgentsRead::AllButSetApart {
        return None;
    }
    account.settings.as_ref().map(apart_of)
}

/// What an account's toggles and senders set apart, whatever agents read.
pub fn apart_of(settings: &owl_link::AccountSettings) -> owl_store::AgentsApart {
    let mut mask = 0;
    if settings.set_apart_secrets {
        mask |= owl_types::apart::SECRET;
    }
    if settings.set_apart_confidential {
        mask |= owl_types::apart::CONFIDENTIAL;
    }
    owl_store::AgentsApart {
        mask,
        senders: settings.set_apart_senders.clone(),
    }
}

/// What the reader needs of the window, from its fields: they are
/// borrowed beside the reader's.
fn reader_cx<'a>(
    lang: Lang,
    link: &Link,
    accounts: &'a [AccountRights],
    current: Option<&AccountId>,
) -> reader::Ctx<'a> {
    reader::Ctx {
        lang,
        client: match link {
            Link::Up(connection) => Some(connection.client.clone()),
            _ => None,
        },
        account: current.and_then(|id| accounts.iter().find(|a| &a.id == id)),
    }
}

/// The list's and the reader's keys (section 12), without a modifier but
/// Ctrl+C and Shift+Tab, when no field has them.
fn key(event: iced::keyboard::Event) -> Option<Message> {
    use iced::keyboard::{Event, Key, key::Named};
    let Event::KeyPressed { key, modifiers, .. } = event else {
        return None;
    };
    let reader = |key| Some(Message::Reader(reader::Msg::Key(key)));
    if modifiers.control() && !modifiers.alt() && !modifiers.logo() {
        return match key.as_ref() {
            Key::Character("c") => reader(reader::Key::Copy),
            _ => None,
        };
    }
    if modifiers.control() || modifiers.alt() || modifiers.logo() {
        return None;
    }
    match key.as_ref() {
        Key::Named(Named::Tab) if modifiers.shift() => return reader(reader::Key::Previous),
        Key::Named(Named::Tab) => return reader(reader::Key::Next),
        Key::Character("t") => return reader(reader::Key::Plain),
        Key::Named(Named::Space | Named::PageDown) => return reader(reader::Key::Scroll(PAGE)),
        Key::Named(Named::PageUp) => return reader(reader::Key::Scroll(-PAGE)),
        Key::Named(Named::ArrowDown) => return reader(reader::Key::Scroll(LINE)),
        Key::Named(Named::ArrowUp) => return reader(reader::Key::Scroll(-LINE)),
        _ => {}
    }
    if let Key::Character("?") = key.as_ref() {
        return Some(Message::Sheet(sheets::Msg::OpenKeys));
    }
    let key = match key.as_ref() {
        Key::Character("j") => list::Key::Next,
        Key::Character("k") => list::Key::Previous,
        Key::Character("o") | Key::Named(Named::Enter) => list::Key::Open,
        Key::Named(Named::ArrowRight) => list::Key::Expand,
        Key::Named(Named::ArrowLeft) => list::Key::Collapse,
        Key::Character("u") | Key::Named(Named::Escape) => list::Key::Back,
        _ => return None,
    };
    Some(Message::List(list::Message::Key(key)))
}

/// Space and Page Down scroll the reader this far; an arrow, a line.
const PAGE: f32 = 560.0;
const LINE: f32 = 48.0;

/// Escape in the search's field, which takes it: back to the inbox.
fn escape_from_field(
    event: iced::Event,
    status: iced::event::Status,
    _: iced::window::Id,
) -> Option<Message> {
    use iced::keyboard::{Event, Key, key::Named};
    match (event, status) {
        (
            iced::Event::Keyboard(Event::KeyPressed {
                key: Key::Named(Named::Escape),
                ..
            }),
            iced::event::Status::Captured,
        ) => Some(Message::Search(search::Msg::Clear)),
        _ => None,
    }
}

/// `/`, when no field has it: the search's field.
fn slash_key(event: iced::keyboard::Event) -> Option<Message> {
    use iced::keyboard::{Event, Key};
    let Event::KeyPressed { key, modifiers, .. } = event else {
        return None;
    };
    if modifiers.control() || modifiers.alt() || modifiers.logo() {
        return None;
    }
    matches!(key.as_ref(), Key::Character("/")).then_some(Message::Search(search::Msg::Focus))
}

/// Something started outside the window; a failure logged.
fn opened(started: Result<(), String>) -> Message {
    if let Err(e) = started {
        tracing::warn!(error = %e, "the desktop did not open it");
    }
    Message::Done
}

/// Alt+1…9: the accounts, in the sidebar's order (section 12).
fn account_key(event: iced::keyboard::Event) -> Option<Message> {
    use iced::keyboard::{Event, Key};
    let Event::KeyPressed { key, modifiers, .. } = event else {
        return None;
    };
    if !modifiers.alt() || modifiers.control() || modifiers.logo() {
        return None;
    }
    let Key::Character(c) = key.as_ref() else {
        return None;
    };
    let n = c.parse::<usize>().ok().filter(|n| (1..=9).contains(n))?;
    Some(Message::Nth(n - 1))
}

#[cfg(test)]
mod tests {
    use iced::keyboard::{Event, Key, Location, Modifiers, key};

    use super::*;

    fn pressed(c: &str, modifiers: Modifiers) -> Event {
        Event::KeyPressed {
            key: Key::Character(c.into()),
            modified_key: Key::Character(c.into()),
            physical_key: key::Physical::Unidentified(key::NativeCode::Unidentified),
            location: Location::Standard,
            modifiers,
            text: None,
            repeat: false,
        }
    }

    #[test]
    fn slash_finds_the_field_and_escape_leaves_the_search() {
        assert!(matches!(
            slash_key(pressed("/", Modifiers::SHIFT)),
            Some(Message::Search(search::Msg::Focus))
        ));
        assert!(slash_key(pressed("/", Modifiers::CTRL)).is_none());
        let escape = |status| {
            escape_from_field(
                iced::Event::Keyboard(Event::KeyPressed {
                    key: Key::Named(key::Named::Escape),
                    modified_key: Key::Named(key::Named::Escape),
                    physical_key: key::Physical::Unidentified(key::NativeCode::Unidentified),
                    location: Location::Standard,
                    modifiers: Modifiers::empty(),
                    text: None,
                    repeat: false,
                }),
                status,
                iced::window::Id::unique(),
            )
        };
        // From the field, which takes it; else the results' key does.
        assert!(matches!(
            escape(iced::event::Status::Captured),
            Some(Message::Search(search::Msg::Clear))
        ));
        assert!(escape(iced::event::Status::Ignored).is_none());
    }

    #[test]
    fn a_question_mark_opens_the_keyboard_sheet() {
        assert!(matches!(
            key(pressed("?", Modifiers::SHIFT)),
            Some(Message::Sheet(sheets::Msg::OpenKeys))
        ));
        assert!(key(pressed("?", Modifiers::CTRL)).is_none());
    }

    #[test]
    fn alt_and_a_digit_choose_an_account() {
        assert!(matches!(
            account_key(pressed("3", Modifiers::ALT)),
            Some(Message::Nth(2))
        ));
        assert!(account_key(pressed("0", Modifiers::ALT)).is_none());
        assert!(account_key(pressed("3", Modifiers::empty())).is_none());
        assert!(account_key(pressed("3", Modifiers::ALT | Modifiers::CTRL)).is_none());
    }
}
