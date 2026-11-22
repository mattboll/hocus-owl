//! The window's state, its messages and its frame (window-reading.md,
//! sections 2 and 3): the link to the background process and its banners,
//! the stores opened read-only, the scheme from the portal and the
//! account's accent, the header strip under the desktop's title bar.

use std::collections::HashMap;

use iced::widget::{Space, column, container, row, stack, text_input};
use iced::{Alignment, Background, Border, Color, Element, Length, Subscription, Task};
use owl_config::{Paths, Provider};
use owl_link::{AccountRights, Event, Problem, SyncStatus};
use owl_types::AccountId;
use owl_words::{Lang, window};

use crate::desktop::Desktop;
use crate::fonts;
use crate::link::{self, Connection, Daemon, LinkEvent, Setup};
use crate::portal;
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
}

impl Window {
    pub fn new(boot: Boot) -> (Window, Task<Message>) {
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
        ])
    }

    pub fn update(&mut self, message: Message) -> Task<Message> {
        match message {
            Message::Link(event) => self.on_link(event),
            Message::Scheme(scheme) => {
                self.scheme = scheme;
                Task::none()
            }
            Message::Opened(account, store) => {
                if let Err(e) = &store {
                    tracing::error!(%account, error = %e, "a store does not open");
                }
                self.stores.insert(account, store);
                Task::none()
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
            Message::Done => Task::none(),
        }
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
        if let Some(account) = show {
            self.current = Some(account);
        }
        task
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
                self.choose_current();
                let opened: Vec<_> = stores
                    .into_iter()
                    .map(|(id, dir)| self.open(id, dir))
                    .collect();
                Task::batch(opened).chain(self.sheets_linked())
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
                if let Some(account) = account
                    && self.rights(&account).is_some()
                {
                    self.current = Some(account);
                }
                iced::window::latest().and_then(iced::window::gain_focus)
            }
            Event::Accounts(answer) => {
                self.accounts = answer.accounts;
                let known: Vec<AccountId> = self.accounts.iter().map(|a| a.id.clone()).collect();
                self.stores.retain(|id, _| known.contains(id));
                self.choose_current();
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
                let followed = Task::batch(new.into_iter().map(|id| {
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
                }));
                Task::batch([followed, first])
            }
            Event::DesktopAccounts(list) => self.sheet(sheets::Msg::Desktop(list)),
            Event::Survey(survey) => self.sheet(sheets::Msg::Survey(survey)),
            // What is on screen reloads with the lots that show the
            // stores' contents.
            Event::Changed { .. } => Task::none(),
        }
    }

    /// The account asked for if it is one, else the one shown if it still
    /// is, else the first.
    fn choose_current(&mut self) {
        let still = self
            .current
            .as_ref()
            .is_some_and(|id| self.rights(id).is_some());
        if !still {
            self.current = self.accounts.first().map(|a| a.id.clone());
        }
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
        page = page.push(Space::new().width(Length::Fill).height(Length::Fill));
        let win = look.t.win;
        let page = container(page)
            .width(Length::Fill)
            .height(Length::Fill)
            .style(move |_| container::Style {
                background: Some(win.into()),
                ..container::Style::default()
            });
        self.sheets.view(self.lang, self.scheme, page.into())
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
