//! The window's state, its messages and its frame (window-reading.md,
//! sections 2, 3, 4 and 10): the link to the background process and its
//! banners, the stores opened read-only, the scheme from the user's choice
//! and the portal, the account's accent, the header strip under the
//! desktop's title bar, the sidebar and the account's state, the narrow
//! layout. Drawn in [`view`], told to screen readers in [`described`], its
//! keys in [`keys`].

mod composing;
mod described;
mod keys;
mod linked;
mod moving;
mod printing;
mod signing;
mod triaging;
mod unsubscribing;
mod upgrading;
mod view;
mod writing;

use std::collections::{HashMap, HashSet};
use std::sync::Arc;

use iced::{Size, Subscription, Task};
use owl_config::{Appearance, Paths};
use owl_link::{
    AccountRequest, AccountRights, Client, Problem, ReportAnswer, Request, ShowSheet, SyncStatus,
    WindowRequest,
};
use owl_types::{AccountId, AgentsRead, ConversationId, DraftId, LocalId, OutboxId};
use owl_words::{Lang, window};

use crate::a11y;
use crate::clock::Clock;
use crate::composer::{self, Composing};
use crate::desktop::{Desktop, google};
use crate::link::{self, Connection, Daemon, LinkEvent, Setup};
use crate::list::{self, List, Place};
use crate::portal;
use crate::reader::{self, Reader};
use crate::search::{self, Search};
use crate::sending::{self, Sending};
use crate::sheets::{self, Sheets};
use crate::sidebar::{self, Sidebar};
use crate::states::{AccountState, Action};
use crate::stores::{Store, StoreFailure};
use crate::theme::{Accent, Look, Scheme};
use crate::ui::motion::{Pace, Tween};
use described::{Accessible, a11y_events};
pub use keys::{GO_WAIT, Go};
use keys::{Map, chooser_key, escape_from_field, escape_from_find};
pub use unsubscribing::Msg as UnsubscribeMsg;
pub use upgrading::Asked;
use upgrading::Upgrade;

/// Under this width the sidebar goes, and the list or the reader fills
/// the window (section 4).
pub const NARROW: f32 = 860.0;

/// The window closing waits this long at most for its draft to be saved:
/// a background process that does not answer never keeps it open.
const CLOSE_WAIT: std::time::Duration = std::time::Duration::from_secs(5);

/// What the window starts with.
#[derive(Debug, Clone)]
pub struct Boot {
    pub lang: Lang,
    pub paths: Paths,
    pub daemon: Daemon,
    /// `--account ID`: the tray's, on its account with an important mail.
    pub account: Option<AccountId>,
    /// `--conversation ID`: a notification's, opened in that account.
    pub conversation: Option<ConversationId>,
    /// The compositor's token for the focus (`XDG_ACTIVATION_TOKEN`).
    pub activation_token: Option<String>,
    /// The session's bus, where the Settings portal is.
    pub session_bus: Option<String>,
    /// What the window starts outside itself (GNOME's Settings, pages,
    /// folders), and the home folder: the session's, or the tests' own.
    pub desktop: Desktop,
    /// What time it is here: the system's, or the tests' fixed one.
    pub clock: Clock,
    /// What the window before it showed, after an upgrade.
    pub restart: Restart,
}

/// What a window opens on besides its account and conversation: relaunched
/// after an upgrade (daily-use.md, section 3.6), or started by a
/// notification's click (sections 4.6 and 5.3).
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct Restart {
    /// `--place`: the list shown.
    pub place: Option<Place>,
    /// `--draft`: the composer reopened on it.
    pub draft: Option<DraftId>,
    /// `--message ID`: the mail of `--conversation` a notification told
    /// of, the page opened on it.
    pub message: Option<LocalId>,
    /// `--sheet reconnect`: the account's reconnecting sheet.
    pub sheet: Option<ShowSheet>,
    /// `--outbox ID`: the entry whose bar comes first.
    pub outbox: Option<OutboxId>,
    /// `--size W×H`, in logical pixels.
    pub size: Option<(u32, u32)>,
    /// `--maximized`.
    pub maximized: bool,
    /// `--mailto LINK`: a link the desktop handed `hocus-owl` (daily-use.md,
    /// section 6.3), a new message on it once linked.
    pub mailto: Option<String>,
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

impl Link {
    /// The link's client, while the background process answers.
    fn client(&self) -> Option<Arc<Client>> {
        match self {
            Link::Up(connection) => Some(connection.client.clone()),
            _ => None,
        }
    }
}

#[derive(Debug, Clone)]
pub enum Message {
    Link(LinkEvent),
    /// What the desktop says, light or dark (`portal`): the window's own
    /// with "Comme le bureau".
    Scheme(Scheme),
    /// The desktop's reduced motion, on or off (opening.md, section 6.2).
    Motion(bool),
    /// The desktop's double-click time, for the reader's clicks.
    DoubleClick(std::time::Duration),
    /// A frame is drawn while something moves.
    Frame(std::time::Instant),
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
    /// The window has the keyboard, or lost it.
    Focused(bool),
    /// A conversation opened from outside the window (a notification's
    /// click), its newest message read.
    Reveal(AccountId, Option<list::Opened>),
    /// The user closes the window: its frame's close (the desktop's, or
    /// ✕ at the header's right), or the tray's click while it is in front
    /// (the background process's `close`).
    Close,
    /// A press on the header's empty space: the window follows the
    /// pointer, as by a title bar (#209).
    Drag,
    /// Another list of the account shown (the sidebar's places).
    Show(Place),
    /// A minute went by.
    Tick,
    /// A request's answer that changes nothing on screen.
    Done,
    /// After an upgrade: the new program run in the window's place, with
    /// these arguments and the compositor's token.
    Relaunch(Vec<String>, Option<String>),
    /// What the window's program on disk answered to `--version`.
    OnDisk(Asked, Option<String>),
    Sidebar(sidebar::Message),
    /// Alt+1…9: the n-th account of the sidebar (from 0).
    Nth(usize),
    /// A banner's action for an account.
    Act(AccountId, Action),
    /// "Régler <compte>": the settings sheet.
    Settings(AccountId),
    /// Ctrl+`,`: the settings sheet of the account open.
    SettingsKey,
    /// The background process's report, to copy.
    Report(Result<String, String>),
    /// The window's new size.
    Resized(Size),
    /// Screen readers: their bridge, and what they ask.
    A11y(A11yMsg),
    /// Triage: its keys, its gestures' answers, the toast.
    Triage(crate::triage::Msg),
    /// "Se désabonner": the press, the hold, how it ended.
    Unsubscribe(unsubscribing::Msg),
    /// "Imprimer" (gmail-misses.md section 4.2).
    Print(printing::Msg),
    /// The composer's: opened with [`composer::Msg::Open`].
    Composer(composer::Msg),
    /// Brouillons, the outbox's bars, Boîte d'envoi.
    Sending(sending::Msg),
    /// `c`, `r`, `a`, `f`: a new message, or an answer to what the reader
    /// shows.
    Write(Write),
    /// The banner of a desktop's `mailto:` link that does not decode,
    /// closed.
    LinkSeen,
    /// A key a composer open takes first, and what it does without it.
    ComposerKey(composer::Key, Option<Box<Message>>),
    /// A key no field took: what it is to `g`'s wait (window-reading.md,
    /// section 12), and what it does without it.
    Key(Go, Option<Box<Message>>),
    /// An address's signature as kept, read for the composer's block:
    /// none for a text one.
    SignatureRead(
        AccountId,
        String,
        Option<std::sync::Arc<owl_store::KeptSignature>>,
    ),
}

/// What a writing key opens (writing.md, section 8).
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Write {
    /// `c`: from the account shown.
    New,
    Reply,
    ReplyAll,
    Forward,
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

/// What the window last told the background process of itself
/// (`window_state`): whether it has the focus, on which account.
type Told = (bool, Option<AccountId>);

pub struct Window {
    lang: Lang,
    paths: Paths,
    setup: Setup,
    session_bus: Option<String>,
    /// What the window is in: the user's choice over the desktop's.
    scheme: Scheme,
    /// What the desktop says, light until it does and when it says
    /// neither (`portal`).
    desktop_says: Scheme,
    /// "Apparence", as the daemon last said the configuration has it:
    /// as the desktop until it does.
    appearance: Appearance,
    link: Link,
    accounts: Vec<AccountRights>,
    /// "Les agents (MCP)", in every account, as the daemon last said.
    agents_on: bool,
    states: HashMap<AccountId, SyncStatus>,
    stores: HashMap<AccountId, Result<Store, StoreFailure>>,
    /// The account shown; the one asked for until the accounts are known.
    current: Option<AccountId>,
    /// An account asked for before the daemon told of it (the add sheet
    /// closes on its account before the accounts' event comes): shown
    /// once it is told.
    asked: Option<AccountId>,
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
    /// The system refused the reader its namespaces and Landlock
    /// (`errno`, the namespaces'): told to the background process, for
    /// `hocus-owl status`, at each connection.
    reader_refused: Option<i32>,
    /// Screen readers are offered the window ([`Window::accessible`]).
    describes: bool,
    accessible: Option<Accessible>,
    triage: triaging::Triaging,
    unsubscribing: unsubscribing::Unsubscribing,
    printing: printing::Printing,
    composing: Composing,
    sending: Sending,
    /// The window has the keyboard.
    focused: bool,
    /// What `window_state` last said, while the link is up.
    told: Option<Told>,
    /// A conversation to open once its account's store is (`--conversation`).
    reveal: Option<(AccountId, ConversationId, Option<LocalId>)>,
    /// The focus `--account`'s start was given, for the window once open.
    activation_token: Option<String>,
    /// The window's size, as last told.
    size: Size,
    /// An upgrade's relaunch, asked or under way.
    upgrade: Upgrade,
    /// `--place`, for the account shown once its store is open.
    start_place: Option<Place>,
    /// `--draft`, reopened once linked.
    start_draft: Option<DraftId>,
    /// `--sheet`, opened over the account once its settings are known.
    start_sheet: Option<ShowSheet>,
    /// `--mailto`, a new message once linked.
    start_mailto: Option<String>,
    /// A desktop's `mailto:` link did not decode: its banner, until closed.
    bad_link: bool,
    /// What a key the composer was given does if it does not take it.
    beside_composer: Option<Message>,
    /// The signatures kept, by account and address, read for the
    /// composer's block; `None` for a text one.
    signatures: HashMap<(AccountId, String), Option<std::sync::Arc<owl_store::KeptSignature>>>,
    /// Those being read.
    signatures_asked: HashSet<(AccountId, String)>,
    /// `g` pressed, and when: its place's key comes (section 12).
    going: Option<std::time::Instant>,
    /// The clock motion runs on.
    pace: Pace,
    /// The desktop's reduced motion, once it said (opening.md, section
    /// 6.2): nothing starts moving before.
    reduced: Option<bool>,
    /// A sheet shown, and how it comes.
    sheet_shown: bool,
    sheet_rise: Option<Tween>,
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
        let mut window = Window {
            lang: boot.lang,
            setup: Setup {
                socket: boot.paths.socket(),
                daemon: boot.daemon,
                attempt: 0,
            },
            paths: boot.paths,
            session_bus: boot.session_bus,
            scheme: portal::UNSAID,
            desktop_says: portal::UNSAID,
            appearance: Appearance::Desktop,
            link: Link::Starting,
            accounts: Vec::new(),
            agents_on: true,
            states: HashMap::new(),
            stores: HashMap::new(),
            reveal: boot
                .account
                .clone()
                .zip(boot.conversation)
                .map(|(a, c)| (a, c, boot.restart.message)),
            current: boot.account,
            asked: None,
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
            triage: triaging::Triaging::default(),
            unsubscribing: unsubscribing::Unsubscribing::default(),
            printing: printing::Printing::default(),
            composing: Composing::default(),
            sending: Sending::default(),
            focused: false,
            told: None,
            activation_token: boot.activation_token,
            size: boot
                .restart
                .size
                .map_or(Size::new(1280.0, 800.0), |(w, h)| {
                    Size::new(w as f32, h as f32)
                }),
            upgrade: Upgrade::None,
            start_place: boot.restart.place,
            start_draft: boot.restart.draft,
            start_sheet: boot.restart.sheet,
            start_mailto: boot.restart.mailto,
            bad_link: false,
            beside_composer: None,
            signatures: HashMap::new(),
            signatures_asked: HashSet::new(),
            going: None,
            pace: Pace::system(),
            reduced: None,
            sheet_shown: false,
            sheet_rise: None,
        };
        if let (Some(account), Some(entry)) = (&window.current, boot.restart.outbox) {
            window.sending.put_first(account.clone(), entry.0);
        }
        let probe = window.print_probe();
        (window, probe)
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

    /// "Apparence", as the daemon last said.
    pub fn appearance(&self) -> Appearance {
        self.appearance
    }

    /// "Apparence" as the daemon says it, in its `accounts`: the window
    /// follows at once, and the mail it shows.
    pub(super) fn told_appearance(&mut self, appearance: Option<Appearance>) {
        self.appearance = appearance.unwrap_or_default();
        self.apply_scheme();
    }

    /// The user's choice over what the desktop says, for the window and
    /// for the reader.
    fn apply_scheme(&mut self) {
        self.scheme = Scheme::chosen(self.appearance, self.desktop_says);
        self.reader.set_scheme(self.scheme);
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

    /// The title the desktop shows: the name, in every language.
    pub fn title(&self) -> String {
        owl_types::NAME.to_owned()
    }

    /// Which map reads a key no field took: none while a sheet has the
    /// keyboard; a composer open takes Tab, Enter and Space first.
    fn key_map(&self) -> Option<Map> {
        if self.sheets.is_open() {
            None
        } else if self.composing.is_open() {
            Some(Map::BesideComposer)
        } else if self.reader.finding() {
            Some(Map::Finding)
        } else {
            Some(Map::Alone)
        }
    }

    /// What a key no field took gives, as the window's subscription
    /// reads it: for the tests, which run no subscription.
    pub fn key_pressed(&self, event: iced::keyboard::Event) -> Option<Message> {
        self.key_map()?.read(event)
    }

    pub fn subscription(&self) -> Subscription<Message> {
        let mut all = vec![
            Subscription::run_with(self.setup.clone(), link_events).map(Message::Link),
            Subscription::run_with(self.session_bus.clone(), settings).map(
                |setting| match setting {
                    portal::Setting::Scheme(scheme) => Message::Scheme(scheme),
                    portal::Setting::Reduced(reduced) => Message::Motion(reduced),
                    portal::Setting::DoubleClick(time) => Message::DoubleClick(time),
                },
            ),
            self.sheets.subscription(self.still()),
            self.reader.subscription().map(Message::Reader),
            iced::window::open_events().map(Message::WindowOpened),
            iced::time::every(std::time::Duration::from_secs(60)).map(|_| Message::Tick),
            iced::window::resize_events().map(|(_, size)| Message::Resized(size)),
        ];
        all.push(iced::event::listen_with(|event, _, _| match event {
            iced::Event::Keyboard(iced::keyboard::Event::ModifiersChanged(modifiers)) => Some(
                Message::Triage(crate::triage::Msg::Shift(modifiers.shift())),
            ),
            // Moved to a screen of another scale: the mail is drawn again
            // at that one, not stretched from the first.
            iced::Event::Window(iced::window::Event::Rescaled(scale)) => {
                Some(Message::Reader(reader::Msg::Scale(scale)))
            }
            _ => None,
        }));
        if self.sending.ticking() {
            all.push(
                iced::time::every(sending::TICK).map(|at| Message::Sending(sending::Msg::Tick(at))),
            );
        }
        // The toast goes once its time is over; frames move its
        // countdown, but with reduced motion, where it is still. The time
        // he stays on a conversation the window opened by itself is
        // counted so too.
        if (self.triage.toast.is_some() && self.still()) || self.stays() {
            all.push(
                iced::time::every(crate::triage::TICK)
                    .map(|at| Message::Triage(crate::triage::Msg::Tick(at))),
            );
        }
        // A sheet open takes the keyboard, Alt+1…9 included; a search
        // shown takes the list's keys, and Escape from its field.
        if let Some(map) = self.key_map() {
            all.push(
                iced::keyboard::listen()
                    .with(map)
                    .filter_map(|(map, event)| map.read(event)),
            );
            // The Plus tard chooser's field keeps its keys, Escape too.
            if self.choosing() {
                all.push(iced::event::listen_with(chooser_key));
            } else if self.reader.finding() {
                all.push(iced::event::listen_with(escape_from_find));
            } else if self.search.is_shown() {
                all.push(iced::event::listen_with(escape_from_field));
            }
        }
        all.push(iced::event::listen_with(|event, _, _| match event {
            iced::Event::Window(iced::window::Event::Focused) => Some(Message::Focused(true)),
            iced::Event::Window(iced::window::Event::Unfocused) => Some(Message::Focused(false)),
            iced::Event::Window(iced::window::Event::CloseRequested) => Some(Message::Close),
            _ => None,
        }));
        if self.describes {
            all.push(Subscription::run(a11y_events).map(Message::A11y));
        }
        all.push(self.composer_keys());
        // Frames only while something moves (opening.md, section 6.3).
        if self.moving() {
            all.push(iced::window::frames().map(Message::Frame));
        }
        Subscription::batch(all)
    }

    /// `message` handled; the reader then follows what the list opened;
    /// a screen reader listening is told what changed.
    pub fn update(&mut self, message: Message) -> Task<Message> {
        let task = self.step(message);
        let task = Task::batch([
            task,
            self.follow_list(),
            self.send_opening(),
            self.tell_state(),
            self.upgrade_due(),
            self.draw_signatures(),
        ]);
        self.follow_foot();
        self.describe();
        task
    }

    fn step(&mut self, message: Message) -> Task<Message> {
        match message {
            Message::Link(event) => self.on_link(event),
            Message::Scheme(desktop) => {
                self.desktop_says = desktop;
                self.apply_scheme();
                Task::none()
            }
            Message::Motion(reduced) => {
                self.set_reduced(reduced);
                Task::none()
            }
            Message::DoubleClick(time) => {
                self.reader.set_double_click(time);
                Task::none()
            }
            Message::Frame(_) => self.frame(),
            Message::Opened(account, store) => self.store_opened(account, store),
            Message::Retry => {
                self.setup.attempt += 1;
                self.unlinked(Link::Starting);
                Task::none()
            }
            Message::Search(msg) => self.on_search(msg),
            Message::Sheet(msg) => self.sheet(msg),
            Message::List(_) | Message::Reader(_) | Message::Triage(_) => self.on_panes(message),
            Message::Composer(msg) => self.on_composer(msg),
            Message::ComposerKey(key, otherwise) => self.composer_key(key, otherwise.map(|m| *m)),
            Message::Key(go, otherwise) => self.go_key(go, otherwise.map(|m| *m)),
            Message::SignatureRead(account, address, kept) => {
                self.signature_read(account, address, kept)
            }
            Message::Sending(msg) => self.on_sending(msg),
            Message::Unsubscribe(msg) => self.on_unsubscribe(msg),
            Message::Print(msg) => self.on_print(msg),
            // A sheet open takes the keyboard.
            Message::Write(_) if self.sheets.is_open() || self.triage_modal() => Task::none(),
            Message::Write(write) => {
                // An answer to the conversation shown: he acts in it.
                if write != Write::New {
                    self.his();
                }
                self.write(write)
            }
            Message::LinkSeen => {
                self.bad_link = false;
                Task::none()
            }
            Message::WindowOpened(id) => {
                let scale = iced::window::scale_factor(id)
                    .map(|scale| Message::Reader(reader::Msg::Scale(scale)));
                let focus = match self.activation_token.take() {
                    Some(token) => activated(id, token),
                    None => Task::none(),
                };
                Task::batch([scale, focus, dropped(id)])
            }
            Message::Focused(on) => {
                self.focused = on;
                self.staying_focused(on);
                self.on_a11y(A11yMsg::Focused(on))
            }
            Message::Close => self.close("its frame's close"),
            Message::Drag => iced::window::latest().and_then(iced::window::drag),
            Message::Reveal(account, opened) => match opened {
                Some(opened) if self.current.as_ref() == Some(&account) => {
                    self.search.clear();
                    self.list.open_from_outside(opened).map(Message::List)
                }
                _ => Task::none(),
            },
            Message::Show(place) => {
                self.triage_escape();
                self.show_place(place)
            }
            Message::Tick => {
                self.list.tick();
                Task::none()
            }
            Message::Done => Task::none(),
            Message::Relaunch(args, token) => self.run_new(&args, token.as_deref()),
            Message::OnDisk(asked, disk) => self.on_disk(asked, disk),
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
            // The picker, the Trash's sheet or the reader's has the
            // keyboard (a sheet of the window's: no map reads the key).
            Message::SettingsKey if self.triage_modal() || self.reader.modal() => Task::none(),
            Message::SettingsKey => match self.current.clone() {
                Some(account) => self.sheet(sheets::Msg::OpenSettings(account)),
                None => Task::none(),
            },
            Message::Report(report) => match report {
                Ok(report) => iced::clipboard::write(report),
                Err(e) => {
                    tracing::warn!(error = %e, "the report did not come");
                    Task::none()
                }
            },
            Message::A11y(msg) => self.on_a11y(msg),
            Message::Resized(size) => self.resized(size),
        }
    }

    /// The search's messages: its acts on a hit, Plus tard, the Trash, a
    /// hit checked (Shift held or not), the rest its own.
    fn on_search(&mut self, msg: search::Msg) -> Task<Message> {
        match msg {
            search::Msg::Act(act, hit) => self.act_on_search(act, hit),
            search::Msg::Later(msg) => self.on_triage(crate::triage::Msg::Later(msg)),
            search::Msg::Trash => self.ask_trash(),
            search::Msg::Check { hit, .. } => {
                let range = self.shift();
                let ctx = self.search_ctx();
                self.search
                    .update(search::Msg::Check { hit, range }, &ctx)
                    .map(Message::Search)
            }
            msg => {
                let ctx = self.search_ctx();
                self.search.update(msg, &ctx).map(Message::Search)
            }
        }
    }

    /// The list's, the reader's and the triage's messages, in the order
    /// that gives the keyboard to what is in front: a sheet, the Plus tard
    /// picker or the Trash's, the composer, the reader's popover, a link
    /// focused, a search shown; then the pane's own.
    fn on_panes(&mut self, message: Message) -> Task<Message> {
        match message {
            // A sheet open takes the keyboard: the list's keys do not
            // reach the list behind it.
            Message::List(list::Message::Key(_))
            | Message::Reader(reader::Msg::Key(_))
            | Message::Triage(crate::triage::Msg::Key(_))
                if self.sheets.is_open() || self.reader.modal() =>
            {
                Task::none()
            }
            // The Plus tard picker and the Trash's sheet take the keyboard:
            // the picker its keys, Escape closes either.
            Message::List(list::Message::Key(list::Key::Back)) if self.triage_modal() => {
                self.triage_escape();
                Task::none()
            }
            Message::List(list::Message::Key(_))
            | Message::Reader(reader::Msg::Key(_))
            | Message::Triage(crate::triage::Msg::Key(_))
                if self.triage_modal() =>
            {
                Task::none()
            }
            // A mail's `mailto:` link writes from the mail's account, unless
            // it is a kept copy.
            Message::Reader(reader::Msg::Compose(msg)) => match *msg {
                composer::Msg::Open(open) if !self.writes(&open.account) => Task::none(),
                msg => self.on_composer(msg),
            },
            // Escape, out of the composer's fields: it closes.
            Message::List(list::Message::Key(list::Key::Back)) if self.composing.is_open() => {
                self.on_composer(composer::Msg::Close)
            }
            Message::List(list::Message::Later(msg)) | Message::Reader(reader::Msg::Later(msg)) => {
                self.on_triage(crate::triage::Msg::Later(msg))
            }
            Message::List(list::Message::Trash) => self.ask_trash(),
            Message::List(list::Message::OpenDraft {
                draft,
                conversation,
            }) => match self.list.account().cloned() {
                Some(account) => self.on_sending(sending::Msg::OpenDraft {
                    account,
                    draft,
                    conversation: Some(conversation),
                }),
                None => Task::none(),
            },
            Message::List(list::Message::ArchiveFold(source)) => self.archive_fold(&source),
            Message::List(list::Message::Unsubscribe(message, way)) => {
                match self.list.account().cloned() {
                    Some(account) => self.on_unsubscribe(unsubscribing::Msg::Ask {
                        account,
                        message,
                        way,
                    }),
                    None => Task::none(),
                }
            }
            Message::Reader(reader::Msg::OpenReplaced(conversation, message)) => {
                self.list.open_elsewhere(list::Opened {
                    conversation,
                    message,
                    named: true,
                });
                self.follow_list()
            }
            Message::Reader(reader::Msg::Unsubscribe(message, way)) => {
                match self.reader.shown().map(|s| s.account.clone()) {
                    Some(account) => self.on_unsubscribe(unsubscribing::Msg::Ask {
                        account,
                        message,
                        way,
                    }),
                    None => Task::none(),
                }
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
                    list::Key::Check => search::Key::Check,
                    list::Key::Expand | list::Key::Collapse => return Task::none(),
                };
                self.step(Message::Search(search::Msg::Key(key)))
            }
            Message::List(list::Message::Act(act, row)) => self.act_on_list(act, row),
            Message::List(list::Message::Check { conversation, .. }) => {
                let range = self.shift();
                self.list
                    .update(list::Message::Check {
                        conversation,
                        range,
                    })
                    .map(Message::List)
            }
            Message::List(message) => self.list.update(message).map(Message::List),
            Message::Reader(reader::Msg::Act(act)) => self.act_on_open(act),
            Message::Reader(reader::Msg::Print(which)) => self.print(which),
            Message::Reader(reader::Msg::Printed { job, pdf }) => self.printed(job, pdf),
            Message::Reader(reader::Msg::Refused { retry, record }) => {
                self.refused_choice(retry, record)
            }
            Message::Triage(msg) => self.on_triage(msg),
            Message::Reader(msg) => {
                // A press or a scroll in the conversation, a key of the
                // reader's: he acts in it.
                if matches!(msg, reader::Msg::Touched | reader::Msg::Key(_)) {
                    self.his();
                }
                let told = self.refused(&msg);
                Task::batch([told, self.reader_update(msg)])
            }
            // `step` sends only the three panes' messages here.
            _ => Task::none(),
        }
    }

    /// A store opened, or refused: counted, and the list shown if it is
    /// the account shown.
    fn store_opened(
        &mut self,
        account: AccountId,
        store: Result<Store, StoreFailure>,
    ) -> Task<Message> {
        if let Err(e) = &store {
            tracing::error!(%account, error = %e, "a store does not open");
        }
        let current = self.current.as_ref() == Some(&account);
        self.stores.insert(account.clone(), store);
        let counted = self.recount(&account);
        if current {
            let revealed = match self.reveal.take() {
                Some((a, conversation, message)) if a == account => {
                    self.reveal_conversation(account, conversation, message)
                }
                other => {
                    self.reveal = other;
                    Task::none()
                }
            };
            let place = self.start_place.take().unwrap_or(self.list.place());
            Task::batch([self.show_list(place), counted, revealed])
        } else {
            counted
        }
    }

    fn resized(&mut self, size: Size) -> Task<Message> {
        self.size = size;
        self.width = size.width;
        let pane = if self.narrow() {
            self.sidebar.hidden();
            size.width
        } else {
            size.width - sidebar::WIDTH - list::WIDTH - list::LINE
        };
        self.reader.pane(pane);
        Task::none()
    }

    /// A reader started with no confinement holding: the background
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
        self.ask(Request::Window(WindowRequest::ReaderRefused {
            errno: *errno,
        }))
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
        // Another conversation opened: the composer closes, its draft
        // kept, unless it answers that one.
        let closed = match (&now, self.composing.conversation()) {
            (Some((_, opened)), answers) if answers != Some(opened.conversation) => {
                self.on_composer(composer::Msg::Close)
            }
            _ => Task::none(),
        };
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
        // A search's hit: its quoted history unfolds when the words are
        // in it (smoothness.md, section 6.3).
        let hit = match (&opened, self.search.opened_query()) {
            (Some((_, _, opened)), Some(query)) => {
                search::excerpt::find(query).map(|find| (opened.message, find))
            }
            _ => None,
        };
        let account = opened.as_ref().map(|(account, _, _)| account.clone());
        let cx = reader_cx(self.lang, &self.link, &self.accounts, account.as_ref());
        let shown = self.reader.show(opened, &cx).map(Message::Reader);
        self.reader.hit(hit);
        let found = self.reader.find(found, &cx).map(Message::Reader);
        Task::batch([closed, shown, found])
    }

    fn on_sidebar(&mut self, message: sidebar::Message) -> Task<Message> {
        match message {
            sidebar::Message::Room(account) => self.select(account),
            sidebar::Message::NewMessage => self.write(Write::New),
            sidebar::Message::Place(place) => self.show_place(place),
            sidebar::Message::Settings(account) => Task::done(Message::Settings(account)),
            sidebar::Message::AddAccount => Task::done(Message::Sheet(sheets::Msg::OpenAdd)),
            sidebar::Message::OpenInGmail(account) => match self.address(&account) {
                Some(address) => self.page(google::gmail(&address)),
                None => Task::none(),
            },
            sidebar::Message::Copy(account, action) => {
                self.ask(Request::Account(AccountRequest::Copy { account, action }))
            }
            sidebar::Message::Counted(account, counts) => {
                let task = self
                    .sidebar
                    .update(sidebar::Message::Counted(account.clone(), counts))
                    .map(Message::Sidebar);
                self.counted(&account);
                task
            }
            message @ (sidebar::Message::Frame(_)
            | sidebar::Message::Over(_)
            | sidebar::Message::Left(_)) => self.sidebar.update(message).map(Message::Sidebar),
        }
    }

    /// `account` shown: its inbox; an on-demand one caught up.
    pub(super) fn select(&mut self, account: AccountId) -> Task<Message> {
        if self.rights(&account).is_none() {
            self.asked = Some(account);
            return Task::none();
        }
        self.asked = None;
        if self.current.as_ref() == Some(&account) {
            return Task::none();
        }
        self.current = Some(account);
        let ctx = self.search_ctx();
        let searched = self.search.follow(&ctx).map(Message::Search);
        Task::batch([self.show_list(Place::Inbox), self.caught_up(), searched])
    }

    /// The window closed as the user closes it (window-reading.md, section
    /// 2): the composer's draft saved and closed first, as Fermer does
    /// (for [`CLOSE_WAIT`] at most), then the program ends; the background
    /// process goes on. Asked again meanwhile, it ends at once. `why` is
    /// logged: a window gone reads in the journal (#172).
    pub(super) fn close(&mut self, why: &'static str) -> Task<Message> {
        tracing::info!(why, "the window closes");
        let cx = composer::Ctx {
            account: None,
            lang: self.lang,
            client: self.link.client(),
            store: None,
            desktop: &self.desktop,
        };
        let closing = self.composing.closing(&cx);
        Task::future(async move {
            let Some(closing) = closing else {
                return;
            };
            match tokio::time::timeout(CLOSE_WAIT, closing).await {
                Ok(Ok(())) => {}
                Ok(Err(e)) => tracing::warn!(error = %e, "a draft did not close"),
                Err(_) => {
                    tracing::warn!("a draft not saved in time: the window closes all the same")
                }
            }
        })
        .then(|()| iced::exit())
    }

    /// `conversation` of `account` opened in the reader, as a click on a
    /// notification asks: on `message`, the mail it told of, when the
    /// conversation still has it; else its newest, read from the store
    /// first, the page opening on the mail to read.
    pub(super) fn reveal_conversation(
        &self,
        account: AccountId,
        conversation: ConversationId,
        message: Option<LocalId>,
    ) -> Task<Message> {
        let Some(store) = self.store(&account).cloned() else {
            return Task::none();
        };
        Task::perform(
            async move {
                let messages = store
                    .try_read(move |r| r.conversation_for(conversation, &owl_store::Audience::User))
                    .await
                    .ok()
                    .flatten()
                    .map(|c| c.messages)
                    .unwrap_or_default();
                let named = message.filter(|n| messages.iter().any(|m| m.id == *n));
                named
                    .or_else(|| messages.last().map(|m| m.id))
                    .map(|chosen| list::Opened {
                        conversation,
                        message: chosen,
                        named: named.is_some(),
                    })
            },
            move |opened| Message::Reveal(account.clone(), opened),
        )
    }

    /// `window_state` (daily-use.md, section 1.8): the background process
    /// told when the focus or the account shown changes, and again on each
    /// connection.
    fn tell_state(&mut self) -> Task<Message> {
        if !matches!(self.link, Link::Up(_)) {
            self.told = None;
            return Task::none();
        }
        let now = (self.focused, self.current.clone());
        if self.told.as_ref() == Some(&now) {
            return Task::none();
        }
        self.told = Some(now.clone());
        let (focused, account) = now;
        self.ask(Request::Window(WindowRequest::WindowState {
            focused,
            account,
        }))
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
                    offers: self.offers(&account.id),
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
        self.ask(Request::Account(AccountRequest::CatchUp {
            account: account.id.clone(),
        }))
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
            // Signing in another way: the add sheet's "Un serveur de courrier";
            // the same address keeps its account.
            Action::MailServer => Task::done(Message::Sheet(sheets::Msg::OpenAdd)),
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
            Action::EditServers => Task::done(Message::Sheet(sheets::Msg::OpenServers(account))),
            Action::CopyReport => {
                let Some(client) = self.link.client() else {
                    return Task::none();
                };
                Task::perform(
                    async move {
                        client
                            .typed::<ReportAnswer>(Request::Window(WindowRequest::Report))
                            .await
                    },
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
        let Some(client) = self.link.client() else {
            return Task::none();
        };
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

    /// The counts of `account` read again, its drafts and its outbox.
    fn recount(&mut self, account: &AccountId) -> Task<Message> {
        let Some(store) = self.store(account).cloned() else {
            return Task::none();
        };
        let apart = self.rights(account).and_then(agents_apart);
        let kept = self
            .sending
            .read(account.clone(), store.clone())
            .map(Message::Sending);
        let counted = self
            .sidebar
            .count(account.clone(), store, apart)
            .map(Message::Sidebar);
        Task::batch([counted, kept])
    }

    /// A sheet's message; the account and the list it names shown once
    /// it closes. The last account removed: the first-start sheet.
    fn sheet(&mut self, msg: sheets::Msg) -> Task<Message> {
        if let sheets::Msg::Answer(_, answer) = &msg
            && matches!(**answer, sheets::Answer::SignatureKept(Ok(_)))
        {
            self.signatures_changed();
        }
        let settings = self.sheets.settings().is_some();
        let (sheets, ctx) = self.sheets_with_ctx();
        let (task, show) = sheets.update(msg, &ctx);
        // "Serveurs gardés", said once the sheet's answer came.
        if let Some((words, line)) = self.sheets.take_told() {
            self.triage.toast = Some(crate::triage::Toast::new(words, Some(line), Vec::new()));
        }
        let shown = match show {
            Some((account, Place::Inbox)) => self.select(account),
            // "Voir lesquelles": that list, as the sidebar's place would.
            Some((account, place)) => {
                let selected = self.select(account);
                Task::batch([selected, self.show_place(place)])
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
        let (sheets, ctx) = self.sheets_with_ctx();
        if ctx.accounts.is_empty() && !sheets.is_open() {
            sheets.first_start(&ctx)
        } else {
            sheets.linked(&ctx)
        }
    }

    /// The sheets, and what they read of the window beside them.
    fn sheets_with_ctx(&mut self) -> (&mut Sheets, sheets::Ctx<'_>) {
        let ctx = sheets::Ctx {
            lang: self.lang,
            paths: &self.paths,
            client: self.link.client(),
            accounts: &self.accounts,
            states: &self.states,
            stores: &self.stores,
        };
        (&mut self.sheets, ctx)
    }

    /// What a sheet's view reads of the window.
    fn around(&self) -> sheets::Around<'_> {
        sheets::Around {
            lang: self.lang,
            current: self.current.as_ref(),
            scheme: self.scheme,
            accounts: &self.accounts,
            states: &self.states,
            clock: self.clock,
            agents_on: self.agents_on,
            appearance: self.appearance,
            still: self.still(),
            pose: self.sheet_pose(),
            asides: self.reader.asides(),
        }
    }

    /// What the reader's view reads of the window, `account` shown: the
    /// account of what it shows (a search's result may be another's).
    fn reader_view_cx<'a>(&'a self, look: Look, account: &'a AccountRights) -> reader::Cx<'a> {
        let reading = self
            .reader
            .shown()
            .and_then(|shown| self.rights(&shown.account))
            .unwrap_or(account);
        reader::Cx {
            look,
            lang: self.lang,
            clock: self.clock,
            account: Some(reading),
            state: self.state(&reading.id),
            linked: matches!(self.link, Link::Up(_)),
            picker: self
                .triage
                .picker
                .as_ref()
                .filter(|p| p.from == crate::later::From::Reader),
            offers: self.offers(&reading.id),
            writes: self.writes(&reading.id),
            composing: self.composing.get().is_some(),
            going: self
                .reader
                .shown()
                .and_then(|shown| self.sending.going_in(&shown.account, shown.conversation)),
            still: self.still(),
            unasked: self.unasked().is_some(),
            unsubscribing: self.unsubscribing.held_of(&reading.id),
            print: self.can_print(),
        }
    }

    /// Whether `account` is on Gmail; one not told yet counts as Gmail,
    /// which offers everything until its rights say otherwise.
    pub(super) fn is_gmail(&self, account: &AccountId) -> bool {
        self.rights(account).is_none_or(sidebar::gmail)
    }

    /// What `account`'s server lets the window offer (triage.md, section
    /// 12, choice 7): Gmail everything; a plain server no Ranger, Plus
    /// tard nor Corbeille without UIDPLUS, no Corbeille without `\Trash`,
    /// as its store last saw it.
    pub fn offers(&self, account: &AccountId) -> crate::triage::Offers {
        use crate::triage::Offers;
        let gmail = self.is_gmail(account);
        let offers = match self.sidebar.counts(account) {
            Some(counts) => Offers::of(counts.moves, gmail || counts.trash, counts.junk),
            None => Offers::ALL,
        };
        Offers {
            unsubscribe: self.writes(account),
            ..offers
        }
    }

    /// `account`'s copy has not listed its mail yet: its inbox, empty, is
    /// not "nothing waits" (smoothness.md, section 3.2).
    pub(super) fn filling(&self, account: &AccountId) -> bool {
        use owl_link::Phase;
        self.states
            .get(account)
            .is_some_and(|sync| matches!(sync.copy.phase, Phase::NotStarted | Phase::Headers))
    }

    /// The list shows the empty inbox's drawing: the reader beside it is
    /// its paper, plain.
    pub(super) fn asleep(&self, account: &AccountId) -> bool {
        !self.search.is_shown()
            && self.writing_place().is_none()
            && self.list.asleep(self.filling(account))
    }

    /// The header's field's placeholder: the account searched in.
    fn placeholder(&self, account: Option<&AccountRights>) -> String {
        match account {
            Some(a) => window::search_in(self.lang, a.name.as_str()),
            None => window::SEARCH.get(self.lang).to_owned(),
        }
    }

    /// `g`, then a place's key (section 12): what pressing that place in
    /// the sidebar does, and nothing where the account shown has no such
    /// place. `g` is forgotten at the next key and after [`GO_WAIT`]:
    /// the key then does what it does without it.
    fn go_key(&mut self, go: Go, otherwise: Option<Message>) -> Task<Message> {
        let now = self.pace.now();
        let waited = self
            .going
            .take()
            .is_some_and(|since| now.saturating_duration_since(since) < GO_WAIT);
        // The picker or the Trash's sheet has the keyboard.
        let go = if self.triage_modal() { Go::Other } else { go };
        match go {
            Go::Wait => {
                self.going = Some(now);
                Task::none()
            }
            Go::To(place) if waited => {
                if self.sidebar.has(self.side_context(self.look()), place) {
                    self.on_sidebar(sidebar::Message::Place(place))
                } else {
                    Task::none()
                }
            }
            Go::To(_) | Go::Other => otherwise.map_or_else(Task::none, |m| self.update(m)),
        }
    }

    /// Another list of the account shown, in place of a search.
    fn show_place(&mut self, place: Place) -> Task<Message> {
        self.search.clear();
        self.show_list(place)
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

    fn side_context(&self, look: Look) -> sidebar::Context<'_> {
        let (drafts, waiting) = match &self.current {
            Some(account) => (
                self.sending.draft_count(account),
                self.sending.waiting(account).len() as u64,
            ),
            None => (0, 0),
        };
        sidebar::Context {
            look,
            lang: self.lang,
            accounts: &self.accounts,
            states: &self.states,
            current: self.current.as_ref(),
            place: self.list.place(),
            drafts,
            waiting,
            still: self.still(),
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
}

fn link_events(setup: &Setup) -> impl iced::futures::Stream<Item = LinkEvent> + use<> {
    let setup = setup.clone();
    iced::stream::channel(64, async move |out| link::run(setup, out).await)
}

fn settings(bus: &Option<String>) -> impl iced::futures::Stream<Item = portal::Setting> + use<> {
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
        client: link.client(),
        account: current.and_then(|id| accounts.iter().find(|a| &a.id == id)),
    }
}

/// The window given the focus with a compositor's token; iced's own
/// request where the token cannot serve (not Wayland).
pub(crate) fn activated(id: iced::window::Id, token: String) -> Task<Message> {
    iced::window::run(id, move |window| crate::activate::activate(window, &token)).then(
        move |done| match done {
            Ok(()) => Task::none(),
            Err(e) => {
                tracing::info!(error = %e, "the focus asked without the token");
                iced::window::gain_focus(id)
            }
        },
    )
}

/// The files dropped on the window, on Wayland, as they come: the composer
/// attaches them (off Wayland, winit's own event tells them).
fn dropped(id: iced::window::Id) -> Task<Message> {
    iced::window::run(id, crate::dropped::watch).then(|watched| match watched {
        Ok(files) => Task::run(files, |path| {
            Message::Composer(crate::composer::Msg::FileDropped(path))
        }),
        Err(e) => {
            tracing::info!(error = %e, "dropped files left to winit");
            Task::none()
        }
    })
}

/// Something started outside the window; a failure logged.
fn opened(started: Result<(), String>) -> Message {
    if let Err(e) = started {
        tracing::warn!(error = %e, "the desktop did not open it");
    }
    Message::Done
}
