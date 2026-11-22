//! The window's state, its messages and its frame (window-reading.md,
//! sections 2 and 3): the link to the background process and its banners,
//! the stores opened read-only, the scheme from the portal and the
//! account's accent, the header strip under the desktop's title bar.

use std::collections::HashMap;

use iced::widget::{Space, column, container, row, stack, text_input};
use iced::{Alignment, Background, Border, Color, Element, Length, Subscription, Task};
use owl_config::{Paths, Provider};
use owl_link::{AccountRights, Event, Problem, SyncStatus};
use owl_types::{AccountId, AgentsRead};
use owl_words::{Lang, window};

use crate::clock::Clock;
use crate::desktop::Desktop;
use crate::fonts;
use crate::link::{self, Connection, Daemon, LinkEvent, Setup};
use crate::list::{self, List, Place};
use crate::portal;
use crate::reader::{self, Reader};
use crate::sheets::{self, Sheets};
use crate::state;
use crate::stores::{Store, StoreFailure};
use crate::theme::{Accent, Look, Scheme};
use crate::ui::{self, Icon, Tone};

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
    /// What the sheets start outside the window, and the home folder.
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
    Search(String),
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
}

pub struct Window {
    lang: Lang,
    paths: Paths,
    setup: Setup,
    session_bus: Option<String>,
    scheme: Scheme,
    link: Link,
    accounts: Vec<AccountRights>,
    states: HashMap<AccountId, SyncStatus>,
    stores: HashMap<AccountId, Result<Store, StoreFailure>>,
    /// The account shown; the one asked for until the accounts are known.
    current: Option<AccountId>,
    search: String,
    sheets: Sheets,
    list: List,
    reader: Reader,
    /// What the list had opened when the reader last followed it.
    followed: Option<(Option<AccountId>, Option<list::Opened>)>,
    clock: Clock,
}

impl Window {
    pub fn new(boot: Boot) -> (Window, Task<Message>) {
        let reader = Reader::new(
            boot.lang,
            reader::Setup {
                program: boot.desktop.reader.clone(),
                web: boot.desktop.web.clone(),
                portals: boot.desktop.portals.clone(),
                open_dir: boot.paths.runtime_dir().join("open"),
                downloads: boot.desktop.downloads.clone(),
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
            states: HashMap::new(),
            stores: HashMap::new(),
            current: boot.account,
            search: String::new(),
            sheets: Sheets::new(boot.desktop),
            list: List::new(boot.clock),
            reader,
            followed: None,
            clock: boot.clock,
        };
        (window, Task::none())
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

    /// The sheets: adding an account, signing one in again.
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

    /// An account's state, while the background process answers.
    pub fn state(&self, account: &AccountId) -> Option<&SyncStatus> {
        self.states.get(account)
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
        Subscription::batch([
            Subscription::run_with(self.setup.clone(), link_events).map(Message::Link),
            Subscription::run_with(self.session_bus.clone(), schemes).map(Message::Scheme),
            self.sheets.subscription(),
            self.reader.subscription().map(Message::Reader),
            iced::window::open_events().map(Message::WindowOpened),
            // A sheet open takes the keyboard.
            if self.sheets.is_open() {
                Subscription::none()
            } else {
                iced::keyboard::listen().filter_map(key)
            },
            iced::time::every(std::time::Duration::from_secs(60)).map(|_| Message::Tick),
        ])
    }

    pub fn update(&mut self, message: Message) -> Task<Message> {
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
                self.stores.insert(account, store);
                if current {
                    self.show_list(self.list.place())
                } else {
                    Task::none()
                }
            }
            Message::Retry => {
                self.setup.attempt += 1;
                self.unlinked(Link::Starting);
                Task::none()
            }
            Message::Search(words) => {
                self.search = words;
                Task::none()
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
            Message::List(message) => {
                let task = self.list.update(message).map(Message::List);
                Task::batch([task, self.follow_list()])
            }
            Message::Reader(msg) => self.reader_update(msg),
            Message::WindowOpened(id) => iced::window::scale_factor(id)
                .map(|scale| Message::Reader(reader::Msg::Scale(scale))),
            Message::Show(place) => {
                let task = self.show_list(place);
                Task::batch([task, self.follow_list()])
            }
            Message::Tick => {
                self.list.tick();
                Task::none()
            }
            Message::Done => Task::none(),
        }
    }

    fn reader_update(&mut self, msg: reader::Msg) -> Task<Message> {
        let cx = reader_cx(self.lang, &self.link, &self.accounts, &self.current);
        self.reader.update(msg, &cx).map(Message::Reader)
    }

    /// The reader shows what the list opened, when that changed.
    fn follow_list(&mut self) -> Task<Message> {
        let now = (self.current.clone(), self.list.opened());
        if self.followed.as_ref() == Some(&now) {
            return Task::none();
        }
        self.followed = Some(now);
        let opened = self.list.opened().and_then(|opened| {
            let account = self.current.clone()?;
            let store = self.store(&account)?.clone();
            Some((account, store, opened))
        });
        let cx = reader_cx(self.lang, &self.link, &self.accounts, &self.current);
        self.reader.show(opened, &cx).map(Message::Reader)
    }

    /// A sheet's message; the account it names shown once it closes.
    fn sheet(&mut self, msg: sheets::Msg) -> Task<Message> {
        let ctx = sheets::Ctx {
            lang: self.lang,
            paths: &self.paths,
            client: self.client(),
            accounts: &self.accounts,
            states: &self.states,
            stores: &self.stores,
        };
        let (task, show) = self.sheets.update(msg, &ctx);
        match show {
            Some(account) if self.current.as_ref() != Some(&account) => {
                self.current = Some(account);
                let shown = self.show_list(Place::Inbox);
                Task::batch([task, shown, self.follow_list()])
            }
            _ => task,
        }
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
                    .map(|at| (at.id.clone(), at.store.clone()))
                    .collect();
                self.link = Link::Up(connection);
                let shown = if self.choose_current() {
                    self.show_list(Place::Inbox)
                } else {
                    Task::none()
                };
                let mut tasks: Vec<Task<Message>> = stores
                    .into_iter()
                    .map(|(id, dir)| self.open(id, dir))
                    .collect();
                tasks.push(shown);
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
                let mut shown = Task::none();
                if let Some(account) = account
                    && self.rights(&account).is_some()
                    && self.current.as_ref() != Some(&account)
                {
                    self.current = Some(account);
                    let list = self.show_list(Place::Inbox);
                    shown = Task::batch([list, self.follow_list()]);
                }
                Task::batch([
                    shown,
                    iced::window::latest().and_then(iced::window::gain_focus),
                ])
            }
            Event::Accounts(answer) => {
                self.accounts = answer.accounts;
                let known: Vec<AccountId> = self.accounts.iter().map(|a| a.id.clone()).collect();
                self.stores.retain(|id, _| known.contains(id));
                // Another account, its inbox; the same, read again: its
                // rights may have changed what is set apart, and which
                // senders' images show.
                let shown = if self.choose_current() {
                    let shown = self.show_list(Place::Inbox);
                    Task::batch([shown, self.follow_list()])
                } else {
                    let shown = self.show_list(self.list.place());
                    let cx = reader_cx(self.lang, &self.link, &self.accounts, &self.current);
                    let images = self.reader.accounts(cx.account).map(Message::Reader);
                    let again = self.reader.changed(&cx).map(Message::Reader);
                    Task::batch([shown, images, again])
                };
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
                Task::batch(opened.chain([shown, first]))
            }
            Event::DesktopAccounts(list) => self.sheet(sheets::Msg::Desktop(list)),
            Event::Survey(survey) => self.sheet(sheets::Msg::Survey(survey)),
            Event::Changed { account, .. } if self.current.as_ref() == Some(&account) => {
                let list = self.list.changed().map(Message::List);
                let cx = reader_cx(self.lang, &self.link, &self.accounts, &self.current);
                let reader = self.reader.changed(&cx).map(Message::Reader);
                Task::batch([list, reader])
            }
            Event::Changed { .. } => Task::none(),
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
        page = page.push(self.panes(look));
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
        self.sheets.view(self.lang, self.scheme, page)
    }

    /// The list and the reader, once an account is shown.
    fn panes(&self, look: Look) -> Element<'_, Message> {
        let paper = look.t.paper;
        let Some(account) = self.current.as_ref().and_then(|id| self.rights(id)) else {
            return Space::new().width(Length::Fill).height(Length::Fill).into();
        };
        if self.store(&account.id).is_none() {
            return Space::new().width(Length::Fill).height(Length::Fill).into();
        }
        let gmail = account
            .settings
            .as_ref()
            .is_none_or(|s| s.provider == Provider::Gmail);
        let cx = list::Context {
            look,
            lang: self.lang,
            account: account.name.as_str(),
            gmail,
        };
        let read = reader::Cx {
            look,
            lang: self.lang,
            clock: self.clock,
            account: Some(account),
            state: self.state(&account.id),
            linked: matches!(self.link, Link::Up(_)),
        };
        let reader = container(self.reader.view(read).map(Message::Reader))
            .width(Length::Fill)
            .height(Length::Fill)
            .style(move |_| container::Style {
                background: Some(paper.into()),
                ..container::Style::default()
            });
        row![self.list.view(cx).map(Message::List), reader]
            .height(Length::Fill)
            .into()
    }

    /// The link's banners: the background process gone, not started, of
    /// another version.
    fn banners(&self, look: Look) -> Vec<Element<'_, Message>> {
        let lang = self.lang;
        match &self.link {
            Link::Gone => vec![
                ui::banner(look, Tone::Warning, window::DAEMON_GONE.get(lang))
                    .line(window::RECONNECTING.get(lang))
                    .into(),
            ],
            Link::NotStarted => vec![
                ui::banner(look, Tone::Warning, window::DAEMON_NOT_STARTED.get(lang))
                    .action(
                        ui::button(look, window::RETRY.get(lang))
                            .primary()
                            .small()
                            .on_press(Message::Retry),
                    )
                    .into(),
            ],
            Link::Refused(problem) => {
                vec![ui::banner(look, Tone::Warning, crate::words::refusal(lang, problem)).into()]
            }
            // States are known only while the link is (or was just) up.
            Link::Starting | Link::Up(_) => self
                .current
                .as_ref()
                .and_then(|id| self.rights(id))
                .and_then(|account| {
                    sheets::waiting_banner(look, lang, account, self.state(&account.id))
                })
                .into_iter()
                .collect(),
        }
    }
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
    if let Some(account) = account {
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
    if let Some(account) = account
        && let Some(sync) = w.state(&account.id)
    {
        let gmail = account
            .settings
            .as_ref()
            .is_none_or(|s| s.provider == Provider::Gmail);
        let (dot, words) = state::pill(w.lang, sync, gmail);
        right = right.push(ui::pill(look, dot, words));
    }
    // The account at its width (cut past 340 px), the field growing to
    // 620 px, the pill at the right end. iced gives a filling child at
    // least its share: the field's 620 px are kept inside a filling
    // container.
    let strip = row![
        container(id).max_width(340),
        container(search(look, placeholder, &w.search, account.is_some())).width(Length::Fill),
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

/// The header's field (`.srch-in`): what Sprint 4's search runs, with its
/// own lot; here, its place and its words.
fn search<'a>(
    look: Look,
    placeholder: String,
    value: &'a str,
    enabled: bool,
) -> Element<'a, Message> {
    let t = look.t;
    let mut input = text_input(&placeholder, value)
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
        input = input.on_input(Message::Search);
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
    let settings = account.settings.as_ref()?;
    let mut mask = 0;
    if settings.set_apart_secrets {
        mask |= owl_types::apart::SECRET;
    }
    if settings.set_apart_confidential {
        mask |= owl_types::apart::CONFIDENTIAL;
    }
    Some(owl_store::AgentsApart {
        mask,
        senders: settings.set_apart_senders.clone(),
    })
}

/// What the reader needs of the window, from its fields: they are
/// borrowed beside the reader's.
fn reader_cx<'a>(
    lang: Lang,
    link: &Link,
    accounts: &'a [AccountRights],
    current: &Option<AccountId>,
) -> reader::Ctx<'a> {
    reader::Ctx {
        lang,
        client: match link {
            Link::Up(connection) => Some(connection.client.clone()),
            _ => None,
        },
        account: current
            .as_ref()
            .and_then(|id| accounts.iter().find(|a| &a.id == id)),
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
