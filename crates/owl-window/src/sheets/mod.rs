//! The window's sheets over accounts (window-reading.md, sections 8, 9
//! and 10): adding an account ([`add`]), signing one in again
//! ([`reconnect`]), its settings and its removal ([`settings`]). Each is
//! a state machine of its steps; what it asks the background process,
//! what it starts outside (GNOME's Settings, the browser) and what it
//! reads back come out as an [`Effect`], which [`Sheets`] turns into a
//! task. The window writes nothing: the daemon writes the configuration,
//! the keyring and the store, and a sheet shows what it answers.

pub mod add;
pub mod keys;
pub mod reconnect;
pub mod settings;

use std::collections::HashMap;
use std::sync::Arc;
use std::time::{Duration, Instant};

use iced::widget::{Id, row, text};
use iced::{Alignment, Element, Subscription, Task};
use owl_config::{Colour, Presence, SignInMethod};
use owl_link::{
    AccountRights, AddAccount, AddAccountAnswer, AgentsRightsAnswer, AppPassword, CallError,
    Client, CopyFacts, DesktopAccountsAnswer, DoneAnswer, FoundServer, Problem, Request,
    StartCopyAnswer, StatusAnswer, SurveyEvent, SyncStatus, TrySignInAnswer,
};
use owl_store::{AgentsApart, ApartCounts};
use owl_types::{AccountId, AgentsRead, Reason};
use owl_words::{Lang, account as account_words, add as words, sign_in};
use serde::de::DeserializeOwned;

use crate::a11y::{Acts, Node, Role, join};
use crate::app::Message;
use crate::clock::Clock;
use crate::desktop::Desktop;
use crate::fonts;
use crate::list::Place;
use crate::stores::{Store, StoreFailure};
use crate::theme::{Accent, Look, Scheme, parse};
use crate::ui;

pub use add::Add;
pub use reconnect::Reconnect;
pub use settings::Settings;

/// What the window holds of the accounts, for a sheet.
pub struct Ctx<'a> {
    pub lang: Lang,
    pub paths: &'a owl_config::Paths,
    /// The link's client, while the background process answers.
    pub client: Option<Arc<Client>>,
    pub accounts: &'a [AccountRights],
    pub states: &'a HashMap<AccountId, SyncStatus>,
    pub stores: &'a HashMap<AccountId, Result<Store, StoreFailure>>,
}

/// A sheet's messages: the user's gestures, the background process's
/// answers and events, the clock.
#[derive(Debug, Clone)]
pub enum Msg {
    /// "Ajouter un compte".
    OpenAdd,
    /// "Se reconnecter", "Coller le nouveau": the account's sign-in again.
    OpenReconnect(AccountId),
    /// "Voir avant de copier", on a copy waiting for the user's go.
    SeeBefore(AccountId),
    /// "Régler <compte>".
    OpenSettings(AccountId),
    /// `?`: the keyboard sheet.
    OpenKeys,
    /// "Annuler", "Plus tard", Escape, a click outside.
    Close,
    Add(add::Msg),
    Reconnect(reconnect::Msg),
    Settings(settings::Msg),
    /// The answer to what sheet `n` asked or started.
    Answer(u64, Box<Answer>),
    /// GNOME's accounts changed (the `desktop_accounts` event).
    Desktop(DesktopAccountsAnswer),
    /// An attempt's survey (the `survey` event).
    Survey(Box<SurveyEvent>),
    /// The window has the focus again: back from GNOME's Settings.
    Focused,
    /// The spinners turn.
    Tick(Instant),
}

/// What came back of an [`Effect`].
#[derive(Debug, Clone)]
pub enum Answer {
    Desktop(Result<DesktopAccountsAnswer, Problem>),
    Found(String, Result<FoundServer, Problem>),
    Tried(Result<TrySignInAnswer, Problem>),
    Added(Result<AddAccountAnswer, Problem>),
    Set(Result<AccountRights, Problem>),
    Started(Result<StartCopyAnswer, Problem>),
    Reconnected(Result<DoneAnswer, Problem>),
    Forgot(Result<DoneAnswer, Problem>),
    /// A program outside started, or why not.
    Opened(Outside, Result<(), String>),
    /// A waiting copy's survey, read back from its store.
    Facts(AccountId, Option<CopyFacts>),
    /// A setting of the settings sheet, as the daemon now has the account
    /// (none for agents' rights, whose answer is theirs).
    Setting(Setting, Result<Option<Box<AccountRights>>, Problem>),
    /// "Tout couper", "Rebrancher".
    Agents(bool, Result<DoneAnswer, Problem>),
    /// Removed, its copy kept or not.
    Removed(bool, Result<DoneAnswer, Problem>),
    /// A kept copy erased.
    Erased(Result<DoneAnswer, Problem>),
    /// The accounts' sizes, as the daemon counts them.
    Status(Result<StatusAnswer, Problem>),
    /// What is set apart in an account under these settings, counted from
    /// its store.
    Counted(AccountId, AgentsApart, Option<ApartCounts>),
}

/// A setting the settings sheet asks for an account.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum Setting {
    Name(String),
    Colour(Colour),
    Presence(Presence),
    Read(AgentsRead),
    Secrets(bool),
    Confidential(bool),
    /// The whole list.
    Senders(Vec<String>),
}

/// What a sheet asks of the background process.
#[derive(Debug, Clone)]
pub enum Ask {
    DesktopAccounts,
    FindServer(String),
    TrySignIn {
        address: String,
        sign_in: SignInMethod,
        goa_account: Option<String>,
        server: Option<String>,
        app_password: Option<AppPassword>,
    },
    AddAccount {
        attempt: u64,
        name: String,
        colour: Colour,
        presence: Presence,
    },
    /// Its name, colour or presence changed after it was added ("Retour"
    /// from "Avant de copier").
    SetAccount {
        account: AccountId,
        name: String,
        colour: Colour,
        presence: Presence,
    },
    StartCopy(AccountId),
    /// The attempt dropped: the sheet closed, or went back, before
    /// `add_account`.
    ForgetAttempt(u64),
    Reconnect {
        account: AccountId,
        app_password: Option<AppPassword>,
    },
    Setting(AccountId, Setting),
    /// "Les agents (MCP)", in every account.
    Agents(bool),
    Remove {
        account: AccountId,
        keep: bool,
    },
    /// A kept copy erased.
    Erase(AccountId),
    /// Each account's size on disk.
    Status,
}

/// What a sheet starts outside the window.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Outside {
    /// GNOME's Settings, on their online accounts.
    OnlineAccounts,
    /// Google's page for app passwords, in the browser.
    AppPasswords,
}

/// What a step of a sheet does next.
#[derive(Debug)]
pub enum Effect {
    None,
    Ask(Ask),
    Start(Outside),
    /// `add::Msg::Find(n)` after the address stopped changing.
    FindLater(u64),
    /// The sheet closes; the account is shown when one is named.
    Close(Option<AccountId>),
    /// The sheet closes on a list of an account: "Voir lesquelles".
    Show(AccountId, Place),
    /// The sheet that signs `account` in again in place of this one; why
    /// it needs it, when the daemon just said.
    Reconnect(AccountId, Option<Reason>),
    /// What is set apart in `account` under these settings, counted from
    /// its store.
    Count(AccountId, AgentsApart),
    Many(Vec<Effect>),
}

/// The sheet over the window, if any.
enum Open {
    Add(Box<Add>),
    Reconnect(Reconnect),
    Settings(Box<Settings>),
    Keys,
}

pub struct Sheets {
    open: Option<Open>,
    /// Each sheet opened gets its number: an answer to a sheet gone is
    /// dropped.
    n: u64,
    desktop: Desktop,
    /// When the spinners started, and where they are.
    clock: Instant,
    phase: f32,
}

/// Six colours, the mockup's.
pub const COLOURS: [&str; 6] = [
    "#8FB3FF", "#E07AB5", "#3FB8AF", "#9B84F0", "#F5B44A", "#7BC67E",
];

/// How long the address rests before its server is looked up.
const TYPING: Duration = Duration::from_millis(500);

impl Sheets {
    pub fn new(desktop: Desktop) -> Sheets {
        Sheets {
            open: None,
            n: 0,
            desktop,
            clock: Instant::now(),
            phase: 0.0,
        }
    }

    pub fn is_open(&self) -> bool {
        self.open.is_some()
    }

    /// `answer` to the sheet open, as the background process would give
    /// it: the screenshots' fake daemon.
    pub fn answering(&self, answer: Answer) -> Msg {
        Msg::Answer(self.n, Box::new(answer))
    }

    /// The add sheet's state, for the tests.
    pub fn add(&self) -> Option<&Add> {
        match &self.open {
            Some(Open::Add(add)) => Some(add),
            _ => None,
        }
    }

    /// The reconnect sheet's state, for the tests.
    pub fn reconnect(&self) -> Option<&Reconnect> {
        match &self.open {
            Some(Open::Reconnect(r)) => Some(r),
            _ => None,
        }
    }

    /// The settings sheet's state, for the tests.
    pub fn settings(&self) -> Option<&Settings> {
        match &self.open {
            Some(Open::Settings(s)) => Some(s),
            _ => None,
        }
    }

    /// The accounts changed: a settings sheet whose account went closes;
    /// one still there counts what is set apart again.
    pub fn accounts(&mut self, ctx: &Ctx<'_>) -> Task<Message> {
        let effect = match &mut self.open {
            Some(Open::Settings(s)) => s.accounts(ctx),
            _ => Effect::None,
        };
        self.run(effect, ctx)
    }

    /// No account yet: the first-start sheet, which cannot be closed
    /// before an account is added.
    pub fn first_start(&mut self, ctx: &Ctx<'_>) -> Task<Message> {
        if self.open.is_some() {
            return Task::none();
        }
        self.open_add(ctx, true)
    }

    /// The link is up again: an attempt was forgotten with the former
    /// connection, and the desktop's accounts are followed anew.
    pub fn linked(&mut self, ctx: &Ctx<'_>) -> Task<Message> {
        let effect = match &mut self.open {
            Some(Open::Add(add)) => add.linked(ctx.lang),
            Some(Open::Reconnect(r)) => r.linked(),
            Some(Open::Settings(_) | Open::Keys) | None => Effect::None,
        };
        self.run(effect, ctx)
    }

    fn open_add(&mut self, ctx: &Ctx<'_>, first: bool) -> Task<Message> {
        self.n += 1;
        let used: Vec<&str> = ctx
            .accounts
            .iter()
            .filter_map(|a| a.settings.as_ref())
            .map(|s| s.colour.as_str())
            .collect();
        let colour = COLOURS
            .iter()
            .find(|c| !used.iter().any(|u| u.eq_ignore_ascii_case(c)))
            .unwrap_or(&COLOURS[0]);
        let colour = Colour::try_from((*colour).to_owned()).unwrap_or_else(|_| default_colour());
        self.open = Some(Open::Add(Box::new(Add::new(first, colour))));
        self.run(Effect::Ask(Ask::DesktopAccounts), ctx)
    }

    /// `msg` handled; once the sheet closes, the account and the list it
    /// names, to show.
    pub fn update(
        &mut self,
        msg: Msg,
        ctx: &Ctx<'_>,
    ) -> (Task<Message>, Option<(AccountId, Place)>) {
        let effect = match msg {
            Msg::OpenAdd => {
                if self.open.is_some() {
                    return (Task::none(), None);
                }
                let first = ctx.accounts.is_empty();
                return (self.open_add(ctx, first), None);
            }
            Msg::OpenReconnect(account) => {
                let Some(reconnect) = Reconnect::of(&account, ctx) else {
                    return (Task::none(), None);
                };
                self.n += 1;
                self.open = Some(Open::Reconnect(reconnect));
                Effect::None
            }
            Msg::SeeBefore(account) => {
                if self.open.is_some() {
                    return (Task::none(), None);
                }
                let Some(Ok(store)) = ctx.stores.get(&account) else {
                    return (Task::none(), None);
                };
                self.n += 1;
                let n = self.n;
                let store = store.clone();
                return (
                    Task::perform(
                        async move {
                            let json = store.read(|r| r.survey()).await;
                            let facts = match json {
                                Ok(Ok(Some(json))) => serde_json::from_str(&json)
                                    .inspect_err(|e| {
                                        tracing::warn!(error = %e, "a survey's facts do not read");
                                    })
                                    .ok(),
                                Ok(Ok(None)) => None,
                                Ok(Err(e)) => {
                                    tracing::warn!(error = %e, "reading a survey's facts");
                                    None
                                }
                                Err(e) => {
                                    tracing::warn!(error = %e, "reading a survey's facts");
                                    None
                                }
                            };
                            (account, facts)
                        },
                        move |(account, facts)| {
                            Message::Sheet(Msg::Answer(n, Box::new(Answer::Facts(account, facts))))
                        },
                    ),
                    None,
                );
            }
            Msg::OpenKeys => {
                if self.open.is_some() {
                    return (Task::none(), None);
                }
                self.n += 1;
                self.open = Some(Open::Keys);
                Effect::None
            }
            Msg::OpenSettings(account) => {
                if self.open.is_some() {
                    return (Task::none(), None);
                }
                let Some((settings, effect)) = Settings::open(&account, ctx) else {
                    return (Task::none(), None);
                };
                self.n += 1;
                self.open = Some(Open::Settings(Box::new(settings)));
                effect
            }
            Msg::Close => match &mut self.open {
                Some(Open::Add(add)) => add.close(),
                Some(Open::Reconnect(r)) => r.close(),
                Some(Open::Settings(s)) => s.close(ctx),
                Some(Open::Keys) => Effect::Close(None),
                None => Effect::None,
            },
            Msg::Add(msg) => match &mut self.open {
                Some(Open::Add(add)) => add.update(msg),
                _ => Effect::None,
            },
            Msg::Reconnect(msg) => match &mut self.open {
                Some(Open::Reconnect(r)) => r.update(msg, ctx.lang),
                _ => Effect::None,
            },
            Msg::Settings(msg) => match &mut self.open {
                Some(Open::Settings(s)) => s.update(msg, ctx),
                _ => Effect::None,
            },
            Msg::Answer(n, answer) => {
                let gone = n != self.n || !matches!(self.open, Some(Open::Add(_)));
                if gone && let Answer::Tried(tried) = *answer {
                    // A sign-in for a sheet gone: its attempt dropped.
                    let effect = add::forget(tried);
                    return (self.run(effect, ctx), None);
                }
                if n != self.n {
                    return (Task::none(), None);
                }
                if let Answer::Forgot(Err(problem)) = &*answer {
                    tracing::warn!(code = %problem.code, "forgetting an attempt");
                }
                if let Answer::Facts(account, facts) = *answer {
                    if self.open.is_none()
                        && let Some(before) = add::Add::before_of(&account, facts, ctx)
                    {
                        self.open = Some(Open::Add(Box::new(before)));
                    }
                    return (Task::none(), None);
                }
                match &mut self.open {
                    Some(Open::Add(add)) => add.answered(*answer, ctx.lang),
                    Some(Open::Reconnect(r)) => r.answered(*answer, ctx.lang),
                    Some(Open::Settings(s)) => s.answered(*answer, ctx),
                    Some(Open::Keys) | None => Effect::None,
                }
            }
            Msg::Desktop(list) => match &mut self.open {
                Some(Open::Add(add)) => add.answered(Answer::Desktop(Ok(list)), ctx.lang),
                Some(Open::Reconnect(r)) => r.answered(Answer::Desktop(Ok(list)), ctx.lang),
                Some(Open::Settings(_) | Open::Keys) | None => Effect::None,
            },
            Msg::Survey(survey) => match &mut self.open {
                Some(Open::Add(add)) => add.surveyed(*survey, ctx.lang),
                _ => Effect::None,
            },
            Msg::Focused => match &mut self.open {
                Some(Open::Reconnect(r)) => r.focused(),
                _ => Effect::None,
            },
            Msg::Tick(now) => {
                let elapsed = now.saturating_duration_since(self.clock).as_millis();
                self.phase = ui::spinner::phase(elapsed);
                Effect::None
            }
        };
        let show = shown(&effect);
        let task = self.run(effect, ctx);
        (task, show.flatten())
    }

    /// The effect, as a task whose answer comes back to this sheet.
    fn run(&mut self, effect: Effect, ctx: &Ctx<'_>) -> Task<Message> {
        let n = self.n;
        match effect {
            Effect::None => Task::none(),
            Effect::Ask(ask) => asked(ctx.client.clone(), n, ask),
            Effect::Many(effects) => Task::batch(
                effects
                    .into_iter()
                    .map(|e| self.run(e, ctx))
                    .collect::<Vec<_>>(),
            ),
            Effect::Start(outside) => {
                let desktop = self.desktop.clone();
                Task::perform(
                    async move {
                        let started = match outside {
                            Outside::OnlineAccounts => desktop
                                .online_accounts
                                .start(&[])
                                .map_err(|e| e.to_string()),
                            // Through the portal, else the browser.
                            Outside::AppPasswords => {
                                desktop
                                    .open_page(crate::desktop::APP_PASSWORDS.to_owned())
                                    .await
                            }
                        };
                        started.inspect_err(|e| {
                            tracing::warn!(error = %e, "starting a program outside");
                        })
                    },
                    move |started| {
                        Message::Sheet(Msg::Answer(n, Box::new(Answer::Opened(outside, started))))
                    },
                )
            }
            // The timer made once polled, on the runtime: never in
            // `update`, which runs outside it.
            Effect::FindLater(typed) => {
                Task::perform(async move { tokio::time::sleep(TYPING).await }, move |()| {
                    Message::Sheet(Msg::Add(add::Msg::Find(typed)))
                })
            }
            Effect::Close(_) | Effect::Show(..) => {
                // The attempt and its password, if any, go with the sheet.
                self.open = None;
                Task::none()
            }
            Effect::Reconnect(account, reason) => {
                match Reconnect::of(&account, ctx) {
                    Some(reconnect) => {
                        self.n += 1;
                        self.open = Some(Open::Reconnect(reconnect.because(reason)));
                    }
                    None => self.open = None,
                }
                Task::none()
            }
            Effect::Count(account, apart) => {
                let Some(Ok(store)) = ctx.stores.get(&account) else {
                    return Task::none();
                };
                let store = store.clone();
                let asked = apart.clone();
                Task::perform(
                    async move {
                        let counted = store
                            .read(move |r| r.set_apart_list(apart.mask, &apart.senders, 0, None))
                            .await;
                        let counts = match counted {
                            Ok(Ok(list)) => Some(list.counts),
                            Ok(Err(e)) => {
                                tracing::warn!(error = %e, "counting what is set apart");
                                None
                            }
                            Err(e) => {
                                tracing::warn!(error = %e, "counting what is set apart");
                                None
                            }
                        };
                        (account, counts)
                    },
                    move |(account, counts)| {
                        let counted = Answer::Counted(account, asked, counts);
                        Message::Sheet(Msg::Answer(n, Box::new(counted)))
                    },
                )
            }
        }
    }

    /// Ticks while a spinner turns; the window's focus and Escape while a
    /// sheet is open.
    pub fn subscription(&self) -> Subscription<Message> {
        let Some(open) = &self.open else {
            return Subscription::none();
        };
        let spinning = match open {
            Open::Add(add) => add.spinning(),
            Open::Reconnect(r) => r.spinning(),
            Open::Settings(_) | Open::Keys => false,
        };
        let events = iced::event::listen_with(|event, _, _| match event {
            iced::Event::Window(iced::window::Event::Focused) => Some(Message::Sheet(Msg::Focused)),
            iced::Event::Keyboard(iced::keyboard::Event::KeyPressed {
                key: iced::keyboard::Key::Named(iced::keyboard::key::Named::Escape),
                ..
            }) => Some(Message::Sheet(Msg::Close)),
            _ => None,
        });
        if spinning {
            Subscription::batch([
                events,
                iced::time::every(Duration::from_millis(40))
                    .map(|at| Message::Sheet(Msg::Tick(at))),
            ])
        } else {
            events
        }
    }

    /// The open sheet over `under`.
    pub fn view<'a>(
        &'a self,
        around: Around<'a>,
        under: Element<'a, Message>,
    ) -> Element<'a, Message> {
        let see = Seen {
            lang: around.lang,
            scheme: around.scheme,
            phase: self.phase,
            desktop: &self.desktop,
            around,
        };
        let close = Some(Message::Sheet(Msg::Close));
        match &self.open {
            None => under,
            Some(Open::Add(add)) => add
                .view(&see)
                .over(under, add.closable().then_some(Message::Sheet(Msg::Close))),
            Some(Open::Reconnect(r)) => r.view(&see).over(under, close),
            Some(Open::Settings(s)) => match s.view(&see) {
                Some(sheet) => sheet.over(under, close),
                // Its account gone: nothing to set.
                None => under,
            },
            Some(Open::Keys) => keys::view(&see).over(under, close),
        }
    }

    /// The sheet open, for screen readers: a modal dialog.
    pub fn accessible(&self, around: Around<'_>, acts: &mut Acts<Message>) -> Option<Node> {
        let lang = around.lang;
        match self.open.as_ref()? {
            Open::Add(add) => Some(add.accessible(lang, &self.desktop, acts)),
            Open::Reconnect(r) => Some(r.accessible(lang, acts)),
            Open::Settings(s) => s.accessible(around, acts),
            Open::Keys => Some(keys::accessible(lang, acts)),
        }
    }
}

/// The account and the list a closing effect shows, if it closes the
/// sheet: an account named, its inbox.
fn shown(effect: &Effect) -> Option<Option<(AccountId, Place)>> {
    match effect {
        Effect::Close(show) => Some(show.clone().map(|a| (a, Place::Inbox))),
        Effect::Show(account, place) => Some(Some((account.clone(), *place))),
        Effect::Many(effects) => effects.iter().find_map(shown),
        _ => None,
    }
}

/// What the window shows that a sheet's view reads: the daemon's accounts,
/// their states, and the agents' switch, as last told.
#[derive(Clone, Copy)]
pub struct Around<'a> {
    pub lang: Lang,
    /// The account shown: the colour of sheets that are no account's.
    pub current: Option<&'a AccountId>,
    pub scheme: Scheme,
    pub accounts: &'a [AccountRights],
    pub states: &'a HashMap<AccountId, SyncStatus>,
    pub clock: Clock,
    /// "Les agents (MCP)", in every account.
    pub agents_on: bool,
}

/// What a sheet's view is drawn with.
pub struct Seen<'a> {
    pub lang: Lang,
    pub scheme: Scheme,
    pub phase: f32,
    pub desktop: &'a Desktop,
    pub around: Around<'a>,
}

impl Seen<'_> {
    /// The look of an account in `colour`.
    pub fn look(&self, colour: &Colour) -> Look {
        Look::new(self.scheme, Accent::of_colour(colour, self.scheme))
    }

    /// The look of the account shown, as the window has it.
    pub fn current_look(&self) -> Look {
        let colour = self.around.current.and_then(|id| {
            self.around
                .accounts
                .iter()
                .find(|a| &a.id == id)
                .and_then(|a| a.settings.as_ref())
        });
        match colour {
            Some(settings) => self.look(&settings.colour),
            None => Look::new(self.scheme, Accent::none(self.scheme)),
        }
    }
}

/// "Couleur": the six colours as swatches, `chosen` ringed.
pub(super) fn colours<'a>(
    look: Look,
    lang: Lang,
    chosen: &Colour,
    on: impl Fn(Colour) -> Message,
) -> Element<'a, Message> {
    let swatches = COLOURS.iter().filter_map(|hex| {
        let colour = Colour::try_from((*hex).to_owned()).ok()?;
        Some((parse(hex)?, on(colour)))
    });
    row![
        text(account_words::COLOUR.get(lang))
            .size(12.5)
            .font(fonts::MANROPE_SEMIBOLD)
            .color(look.t.dim)
            .width(110),
        ui::swatches(look, swatches, parse(chosen.as_str())),
    ]
    .spacing(10)
    .align_y(Alignment::Center)
    .into()
}

/// "Ce compte": the three presences, `chosen` checked.
pub(super) fn presences<'a>(
    look: Look,
    lang: Lang,
    chosen: Presence,
    on: impl Fn(Presence) -> Message,
) -> Element<'a, Message> {
    let cards = [
        (
            Presence::Notify,
            account_words::NOTIFY,
            account_words::NOTIFY_LINE,
        ),
        (
            Presence::Window,
            account_words::WINDOW,
            account_words::WINDOW_LINE,
        ),
        (
            Presence::OnDemand,
            account_words::ON_DEMAND,
            account_words::ON_DEMAND_LINE,
        ),
    ]
    .into_iter()
    .map(|(presence, title, line)| {
        ui::choice(look, title.get(lang), chosen == presence)
            .line(line.get(lang))
            .on_press(on(presence))
            .into()
    });
    ui::choices(look, account_words::PRESENCE.get(lang), cards)
}

/// "Couleur" for screen readers: the six swatches, `chosen` checked.
fn colours_described(
    lang: Lang,
    key: &str,
    chosen: &Colour,
    on: impl Fn(Colour) -> Message,
    acts: &mut Acts<Message>,
) -> Node {
    let name = account_words::COLOUR.get(lang);
    let mut group = Node::new(format!("{key}:colour"), Role::RadioGroup, name);
    for (n, hex) in COLOURS.iter().enumerate() {
        let Ok(colour) = Colour::try_from((*hex).to_owned()) else {
            continue;
        };
        let swatch = Node::new(
            format!("{key}:colour:{n}"),
            Role::RadioButton,
            join(&[name, &(n + 1).to_string()]),
        )
        .checked(chosen.as_str().eq_ignore_ascii_case(hex))
        .set(n + 1, COLOURS.len());
        group = group.child(acts.click(swatch, on(colour)));
    }
    group
}

/// "Ce compte" for screen readers: the three presences, `chosen` checked.
fn presences_described(
    lang: Lang,
    key: &str,
    chosen: Presence,
    on: impl Fn(Presence) -> Message,
    acts: &mut Acts<Message>,
) -> Node {
    let mut group = Node::new(
        format!("{key}:presence"),
        Role::RadioGroup,
        account_words::PRESENCE.get(lang),
    );
    let cards = [
        (
            Presence::Notify,
            account_words::NOTIFY,
            account_words::NOTIFY_LINE,
        ),
        (
            Presence::Window,
            account_words::WINDOW,
            account_words::WINDOW_LINE,
        ),
        (
            Presence::OnDemand,
            account_words::ON_DEMAND,
            account_words::ON_DEMAND_LINE,
        ),
    ];
    for (n, (presence, title, line)) in cards.into_iter().enumerate() {
        let card = Node::new(
            format!("{key}:presence:{n}"),
            Role::RadioButton,
            title.get(lang),
        )
        .describe(line.get(lang))
        .checked(chosen == presence)
        .set(n + 1, 3);
        group = group.child(acts.click(card, on(presence)));
    }
    group
}

/// A sheet's button for screen readers: pressed as by the pointer, or
/// shown disabled when it cannot be yet.
fn button_described(
    acts: &mut Acts<Message>,
    key: impl Into<String>,
    label: impl Into<String>,
    on_press: Option<Message>,
) -> Node {
    let node = Node::new(key, Role::Button, label);
    match on_press {
        Some(message) => acts.click(node, message),
        None => node.disabled(true),
    }
}

/// A field for screen readers: its label and what it holds; a password's
/// never.
fn field_described(key: impl Into<String>, label: &str, value: &str, password: bool) -> Node {
    if password {
        Node::new(key, Role::PasswordField, label)
    } else {
        Node::new(key, Role::TextField, label).value(value)
    }
}

/// What a sheet says as it changes (a refusal, a wait, what was found):
/// read out politely.
fn note_described(key: impl Into<String>, words: impl Into<String>) -> Node {
    Node::new(key, Role::Status, words).polite()
}

fn default_colour() -> Colour {
    Colour::try_from(COLOURS[0].to_owned()).unwrap_or_else(|_| unreachable!("a colour"))
}

/// The link's failure as a refusal.
fn problem_of(error: CallError) -> Problem {
    match error {
        CallError::Answer(problem) => problem,
        CallError::Link(e) => Problem::new("link", e.to_string()),
    }
}

/// `ask` of the background process; its answer back to sheet `n`.
fn asked(client: Option<Arc<Client>>, n: u64, ask: Ask) -> Task<Message> {
    fn call<T: DeserializeOwned + Send + 'static>(
        client: Option<Arc<Client>>,
        request: Request,
        n: u64,
        answer: impl Fn(Result<T, Problem>) -> Answer + Send + 'static,
    ) -> Task<Message> {
        Task::perform(
            async move {
                match client {
                    Some(client) => client.typed::<T>(request).await.map_err(problem_of),
                    None => Err(Problem::new(
                        "link",
                        "The background process does not answer.",
                    )),
                }
            },
            move |result| Message::Sheet(Msg::Answer(n, Box::new(answer(result)))),
        )
    }
    match ask {
        Ask::DesktopAccounts => call(client, Request::DesktopAccounts, n, Answer::Desktop),
        Ask::FindServer(address) => {
            let asked = address.clone();
            call(client, Request::FindServer { address }, n, move |r| {
                Answer::Found(asked.clone(), r)
            })
        }
        Ask::TrySignIn {
            address,
            sign_in,
            goa_account,
            server,
            app_password,
        } => call(
            client,
            Request::TrySignIn {
                address,
                sign_in,
                goa_account,
                server,
                app_password,
            },
            n,
            Answer::Tried,
        ),
        Ask::AddAccount {
            attempt,
            name,
            colour,
            presence,
        } => call(
            client,
            Request::AddAccount(AddAccount::Attempt {
                attempt,
                name,
                colour: Some(colour),
                presence,
            }),
            n,
            Answer::Added,
        ),
        Ask::SetAccount {
            account,
            name,
            colour,
            presence,
        } => call(
            client,
            Request::SetAccount {
                account,
                name: Some(name),
                colour: Some(colour),
                presence: Some(presence),
                set_apart_secrets: None,
                set_apart_confidential: None,
            },
            n,
            Answer::Set,
        ),
        Ask::StartCopy(account) => call(client, Request::StartCopy { account }, n, Answer::Started),
        Ask::ForgetAttempt(attempt) => call(
            client,
            Request::ForgetAttempt { attempt },
            n,
            Answer::Forgot,
        ),
        Ask::Reconnect {
            account,
            app_password,
        } => call(
            client,
            Request::Reconnect {
                account,
                app_password,
            },
            n,
            Answer::Reconnected,
        ),
        Ask::Setting(account, setting) => {
            let asked = setting.clone();
            let rights = move |r: Result<AccountRights, Problem>| {
                Answer::Setting(asked.clone(), r.map(|r| Some(Box::new(r))))
            };
            let set = |name, colour, presence, secrets, confidential| Request::SetAccount {
                account: account.clone(),
                name,
                colour,
                presence,
                set_apart_secrets: secrets,
                set_apart_confidential: confidential,
            };
            match setting {
                Setting::Name(name) => {
                    call(client, set(Some(name), None, None, None, None), n, rights)
                }
                Setting::Colour(c) => call(client, set(None, Some(c), None, None, None), n, rights),
                Setting::Presence(p) => {
                    call(client, set(None, None, Some(p), None, None), n, rights)
                }
                Setting::Secrets(on) => {
                    call(client, set(None, None, None, Some(on), None), n, rights)
                }
                Setting::Confidential(on) => {
                    call(client, set(None, None, None, None, Some(on)), n, rights)
                }
                Setting::Senders(senders) => call(
                    client,
                    Request::SetApartSenders {
                        account: account.clone(),
                        senders,
                    },
                    n,
                    rights,
                ),
                Setting::Read(read) => call(
                    client,
                    Request::SetAgentsRights {
                        account: account.to_string(),
                        read,
                    },
                    n,
                    move |r: Result<AgentsRightsAnswer, Problem>| {
                        Answer::Setting(Setting::Read(read), r.map(|_| None))
                    },
                ),
            }
        }
        Ask::Agents(on) => call(client, Request::SetAgents { on }, n, move |r| {
            Answer::Agents(on, r)
        }),
        Ask::Remove { account, keep } => call(
            client,
            Request::RemoveAccount { account, keep },
            n,
            move |r| Answer::Removed(keep, r),
        ),
        Ask::Erase(account) => call(client, Request::EraseCopy { account }, n, Answer::Erased),
        Ask::Status => call(client, Request::Status, n, Answer::Status),
    }
}

/// Who a refused sign-in was: its address, and its server.
#[derive(Debug, Clone, Copy)]
pub struct Signing<'a> {
    pub address: &'a str,
    /// `host:port`, or none for GNOME's accounts (Gmail's).
    pub server: Option<&'a str>,
    /// The server is Gmail's: "Gmail" is said, else "le serveur".
    pub gmail: bool,
}

/// A refused sign-in in the catalogue's words (copy.md section 5),
/// naming the address: its reason's, said for a sheet (no "trying
/// again": nothing is tried again until the user asks); another refusal
/// by its code.
pub fn refused(lang: Lang, problem: &Problem, who: Signing<'_>) -> String {
    let service = if who.gmail {
        sign_in::service::GMAIL.get(lang)
    } else {
        sign_in::service::SERVER.get(lang)
    };
    let address = who.address;
    let reason = Reason::ALL.into_iter().find(|r| r.as_str() == problem.code);
    match reason {
        Some(Reason::GoaAttention) => sign_in::goa_attention(lang, address),
        Some(Reason::GoaMissing) => sign_in::goa_missing(lang, address),
        Some(Reason::GoaMailOff) => sign_in::goa_mail_off(lang, address),
        Some(Reason::PasswordRefused) if who.gmail => {
            sign_in::password_refused(lang, sign_in::PasswordRefused { address, service })
        }
        Some(Reason::PasswordRefused) => words::PASSWORD_REFUSED.get(lang).to_owned(),
        Some(Reason::AppPasswordRequired) => {
            sign_in::app_password_required(lang, sign_in::AppPasswordRequired { address, service })
        }
        Some(Reason::ImapOff) => sign_in::imap_off(lang, address),
        Some(Reason::Connections) => {
            words::connections(lang, words::Connections { address, service })
        }
        Some(Reason::ServerLimit) => {
            words::server_limit(lang, words::ServerLimit { address, service })
        }
        Some(Reason::Certificate) => {
            let host = who
                .server
                .and_then(|s| s.rsplit_once(':').map(|(h, _)| h))
                .unwrap_or("imap.gmail.com");
            words::certificate(lang, host)
        }
        Some(Reason::Budget | Reason::Bug) | None => {
            crate::words::refusal(lang, problem).to_owned()
        }
    }
}

/// The server's host is Gmail's.
pub fn is_gmail_server(server: &str) -> bool {
    let host = server.rsplit_once(':').map_or(server, |(h, _)| h);
    host.eq_ignore_ascii_case("imap.gmail.com")
}

/// An address at Gmail itself.
pub fn is_gmail_address(address: &str) -> bool {
    address.rsplit_once('@').is_some_and(|(_, d)| {
        d.eq_ignore_ascii_case("gmail.com") || d.eq_ignore_ascii_case("googlemail.com")
    })
}

/// The ids a test types into.
pub mod ids {
    use super::Id;

    pub fn address() -> Id {
        Id::new("add-address")
    }

    pub fn server() -> Id {
        Id::new("add-server")
    }

    pub fn password() -> Id {
        Id::new("add-password")
    }

    pub fn name() -> Id {
        Id::new("add-name")
    }

    pub fn new_password() -> Id {
        Id::new("reconnect-password")
    }

    pub fn account_name() -> Id {
        Id::new("settings-name")
    }

    pub fn sender() -> Id {
        Id::new("settings-sender")
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn each_sign_in_refusal_has_its_words_naming_the_address() {
        let gmail = Signing {
            address: "ada@gmail.com",
            server: Some("imap.gmail.com:993"),
            gmail: true,
        };
        let elsewhere = Signing {
            address: "leo@lycee.example",
            server: Some("imap.lycee.example:993"),
            gmail: false,
        };
        for lang in Lang::ALL {
            let other = crate::words::refusal(lang, &Problem::new("other", "x"));
            let mut said = Vec::new();
            for reason in Reason::ALL {
                let problem = Problem::new(reason.as_str(), "English words");
                let words = refused(lang, &problem, gmail);
                match reason {
                    Reason::Budget | Reason::Bug => assert_eq!(words, other, "{reason:?}"),
                    Reason::Certificate => assert!(words.contains("imap.gmail.com"), "{words}"),
                    _ => assert!(words.contains("ada@gmail.com"), "{reason:?}: {words}"),
                }
                assert!(!words.contains("English"), "{words}");
                said.push(words);
            }
            let distinct: std::collections::BTreeSet<_> = said.iter().collect();
            assert_eq!(distinct.len(), Reason::ALL.len() - 1, "{said:?}");
            // Off Gmail, the server refuses its own password.
            let problem = Problem::new("password_refused", "x");
            assert_eq!(
                refused(lang, &problem, elsewhere),
                words::PASSWORD_REFUSED.get(lang)
            );
            assert!(!refused(lang, &Problem::new("connections", "x"), elsewhere).contains("Gmail"));
        }
        assert_eq!(
            refused(
                Lang::French,
                &Problem::new("app_password_required", "x"),
                gmail
            ),
            "Gmail veut un mot de passe d’application pour ada@gmail.com, pas le mot de passe du \
             compte."
        );
    }

    #[test]
    fn gmail_is_told_by_its_server_or_its_address() {
        assert!(is_gmail_server("imap.gmail.com:993"));
        assert!(is_gmail_server("IMAP.gmail.com"));
        assert!(!is_gmail_server("imap.lycee.example:993"));
        assert!(is_gmail_address("Ada@GoogleMail.com"));
        assert!(!is_gmail_address("ada@workspace.example"));
    }
}
