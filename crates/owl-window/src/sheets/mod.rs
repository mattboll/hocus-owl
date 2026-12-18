//! The window's sheets over accounts (window-reading.md, sections 8, 9
//! and 10): adding an account ([`add`]), signing one in again
//! ([`reconnect`]), its settings and its removal ([`settings`]). Each is
//! a state machine of its steps; what it asks the background process,
//! what it starts outside (GNOME's Settings, the browser) and what it
//! reads back come out as an [`Effect`], which [`Sheets`] turns into a
//! task. The window writes nothing: the daemon writes the configuration,
//! the keyring and the store, and a sheet shows what it answers.

pub mod add;
mod asked;
pub mod keys;
mod parts;
pub mod reconnect;
mod refused;
pub mod settings;

use std::collections::HashMap;
use std::sync::Arc;
use std::time::{Duration, Instant};

use iced::widget::Id;
use iced::{Element, Subscription, Task};
use owl_config::{Appearance, Colour, Presence, SignInMethod, SmtpTls};
use owl_link::{
    AccountRights, AddAccountAnswer, AppPassword, Client, CopyFacts, DesktopAccountsAnswer,
    DoneAnswer, FoundServer, Problem, StartCopyAnswer, StatusAnswer, SurveyEvent, SyncStatus,
    TrySignInAnswer,
};
use owl_store::{AgentsApart, ApartCounts};
use owl_types::{AccountId, AgentsDo, AgentsRead, Reason};
use owl_words::Lang;

use crate::a11y::{Acts, Node};
use crate::app::Message;
use crate::clock::Clock;
use crate::desktop::Desktop;
use crate::list::Place;
use crate::stores::{Store, StoreFailure};
use crate::theme::{Accent, Look, Scheme};
use crate::ui;
use crate::ui::motion::Pose;

pub use add::Add;
use asked::asked;
pub(crate) use asked::set_addresses;
use parts::{
    button_described, colours, colours_described, field_described, note_described, presences,
    presences_described,
};
pub use reconnect::Reconnect;
pub use refused::{AppPasswords, Signing, is_gmail_address, is_gmail_server, refused};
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
    /// "Modifier les serveurs", from the account's banner: its settings,
    /// at its servers.
    OpenServers(AccountId),
    /// `?`: the keyboard sheet.
    OpenKeys,
    /// "Annuler", "Pas maintenant", Escape, a click outside.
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
    Set(Result<Box<AccountRights>, Problem>),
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
    Agents(Result<DoneAnswer, Problem>),
    /// "Apparence".
    Appearance(Result<DoneAnswer, Problem>),
    /// "Reprendre ta signature de Gmail"'s find.
    GmailSignature(Result<owl_link::GmailSignatureAnswer, Problem>),
    /// An address's kept signature, read; none for a text one.
    KeptSignature(
        AccountId,
        String,
        Option<std::sync::Arc<owl_store::KeptSignature>>,
    ),
    /// A signature kept, or set back to text.
    SignatureKept(Result<settings::KeptNow, Problem>),
    /// The file chosen for a signature, none when none was.
    SignatureChosen(SignatureFile, Option<std::path::PathBuf>),
    /// A chosen HTML file's text, or why it was not read.
    SignatureHtml(Result<String, String>),
    /// Removed, its copy kept or not.
    Removed(bool, Result<DoneAnswer, Problem>),
    /// A kept copy erased.
    Erased(Result<DoneAnswer, Problem>),
    /// The accounts' sizes, as the daemon counts them.
    Status(Result<StatusAnswer, Problem>),
    /// What is set apart in an account under these settings, counted from
    /// its store.
    Counted(AccountId, AgentsApart, Option<ApartCounts>),
    /// A plain server's folders as its store lists them.
    Folders(AccountId, Folders),
    /// What Gmail sent the account's mail from, at Google's domains, read
    /// from its store (richer-writing.md section 3.1).
    FoundAliases(AccountId, Vec<owl_store::SentFrom>),
}

/// A plain server's folders hocus-owl puts mail in, as its store last
/// listed them.
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct Folders {
    /// Where Ranger puts mail; none: the first Ranger creates "Archives".
    pub archive: Option<String>,
    /// Where sent mail's copy goes; none: no copy (none is created).
    pub sent: Option<String>,
    /// Where drafts live: `Some(None)` here; `None` not known yet.
    pub drafts: Option<Option<String>>,
}

/// A setting the settings sheet asks for an account.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum Setting {
    Name(String),
    /// "Nom affiché": the name beside the address in mail sent.
    DisplayName(String),
    /// "Signature": plain text, `-- ` above it left to the composer.
    Signature(String),
    Colour(Colour),
    Presence(Presence),
    Read(AgentsRead),
    Secrets(bool),
    Confidential(bool),
    /// The whole list.
    Senders(Vec<String>),
    /// What agents may do ("Ce qu'ils peuvent faire").
    Do(AgentsDo),
    /// "Modifier les serveurs": tried before they are kept.
    Servers {
        imap: String,
        /// Empty: found from the address.
        smtp: String,
        smtp_tls: Option<SmtpTls>,
        user: String,
    },
    /// The account's other addresses, the whole list (richer-writing.md
    /// section 3.5).
    Addresses(Vec<owl_config::SendAddress>),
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
        smtp: Option<String>,
        smtp_tls: Option<SmtpTls>,
        user: Option<String>,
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
    /// "Reprendre ta signature de Gmail".
    FindGmailSignature {
        account: AccountId,
        address: String,
        skip: usize,
    },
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
    /// "Apparence", in every window.
    Appearance(Appearance),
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
    /// A provider's page for app passwords, in the browser.
    AppPasswords(AppPasswords),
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
    /// A plain server's folders, as its store last listed them.
    Folders(AccountId),
    /// Said in a toast: its words and its line.
    Told(String, String),
    /// An address's signature as the account's folder keeps it.
    ReadSignature(AccountId, String),
    /// An address's signature kept: `html` cleaned (none: back to text),
    /// its `remote` images fetched first, "Image…"'s `file` by the source
    /// the HTML names it with (richer-writing.md section 2).
    KeepSignature {
        account: AccountId,
        address: String,
        html: Option<String>,
        remote: Vec<String>,
        file: Option<(String, std::path::PathBuf)>,
    },
    /// The file chooser, for a signature's image or HTML.
    ChooseSignatureFile(SignatureFile),
    /// What Gmail sent the account's mail from, other than its own
    /// address (the second), read from its store.
    FoundAliases(AccountId, String),
    /// The sheet closes on a new message: "Vérifier en t'envoyant un
    /// mail" (richer-writing.md section 3.1).
    Write(Box<crate::composer::Open>),
    Many(Vec<Effect>),
}

/// What a file chosen for a signature is.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum SignatureFile {
    Image,
    Html,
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
    /// What a sheet said in a toast, for the window to show: its words
    /// and its line.
    told: Option<(String, String)>,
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
            told: None,
        }
    }

    /// What a sheet said in a toast since last asked: "Serveurs gardés".
    pub fn take_told(&mut self) -> Option<(String, String)> {
        self.told.take()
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
                            let json = store.try_read(|r| r.survey()).await;
                            let facts = match json {
                                Ok(Some(json)) => serde_json::from_str(&json)
                                    .inspect_err(|e| {
                                        tracing::warn!(error = %e, "a survey's facts do not read");
                                    })
                                    .ok(),
                                Ok(None) => None,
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
            Msg::OpenSettings(_) | Msg::OpenServers(_) if self.open.is_some() => {
                return (Task::none(), None);
            }
            Msg::OpenSettings(account) => {
                let Some((settings, effect)) = Settings::open(&account, ctx) else {
                    return (Task::none(), None);
                };
                self.n += 1;
                self.open = Some(Open::Settings(Box::new(settings)));
                effect
            }
            Msg::OpenServers(account) => {
                let Some((mut settings, effect)) = Settings::open(&account, ctx) else {
                    return (Task::none(), None);
                };
                let at_servers = settings.update(settings::Msg::EditServers, ctx);
                self.n += 1;
                self.open = Some(Open::Settings(Box::new(settings)));
                Effect::Many(vec![effect, at_servers])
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
                Some(Open::Reconnect(r)) => r.update(msg),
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
                            Outside::AppPasswords(provider) => {
                                desktop.open_page(provider.page().to_owned()).await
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
                        let counts = store
                            .try_read(move |r| {
                                r.set_apart_list(apart.mask, &apart.senders, 0, None)
                            })
                            .await
                            .map(|list| list.counts)
                            .inspect_err(|e| {
                                tracing::warn!(error = %e, "counting what is set apart");
                            })
                            .ok();
                        (account, counts)
                    },
                    move |(account, counts)| {
                        let counted = Answer::Counted(account, asked, counts);
                        Message::Sheet(Msg::Answer(n, Box::new(counted)))
                    },
                )
            }
            Effect::Folders(account) => {
                let Some(Ok(store)) = ctx.stores.get(&account) else {
                    return Task::none();
                };
                let store = store.clone();
                Task::perform(
                    async move {
                        let found = store
                            .try_read(|r| {
                                Ok::<_, owl_store::StoreError>(Folders {
                                    archive: r.archive_folder()?,
                                    sent: r.sent_folder()?,
                                    drafts: r.drafts_folder()?,
                                })
                            })
                            .await
                            .inspect_err(|e| {
                                tracing::warn!(error = %e, "reading the folders");
                            })
                            .unwrap_or_default();
                        (account, found)
                    },
                    move |(account, found)| {
                        let found = Answer::Folders(account, found);
                        Message::Sheet(Msg::Answer(n, Box::new(found)))
                    },
                )
            }
            Effect::Told(words, line) => {
                self.told = Some((words, line));
                Task::none()
            }
            Effect::FoundAliases(account, own) => {
                let Some(Ok(store)) = ctx.stores.get(&account) else {
                    return Task::none();
                };
                let store = store.clone();
                Task::perform(
                    async move {
                        let found = store
                            .try_read(move |r| r.found_aliases(&own))
                            .await
                            .inspect_err(|e| {
                                tracing::warn!(error = %e, "reading the addresses Gmail sent from");
                            })
                            .unwrap_or_default();
                        (account, found)
                    },
                    move |(account, found)| {
                        let found = Answer::FoundAliases(account, found);
                        Message::Sheet(Msg::Answer(n, Box::new(found)))
                    },
                )
            }
            Effect::Write(open) => {
                self.open = None;
                Task::done(Message::Composer(crate::composer::Msg::Open(*open)))
            }
            Effect::ReadSignature(account, address) => {
                let dir = ctx.paths.store_dir(&account);
                Task::perform(crate::signed::kept(dir, address.clone()), move |kept| {
                    let kept = Answer::KeptSignature(account.clone(), address.clone(), kept);
                    Message::Sheet(Msg::Answer(n, Box::new(kept)))
                })
            }
            Effect::KeepSignature {
                account,
                address,
                html,
                remote,
                file,
            } => {
                let client = ctx.client.clone();
                let web = self.desktop.web.clone();
                Task::perform(
                    keep_signature(client, web, account, address, html, remote, file),
                    move |kept| {
                        Message::Sheet(Msg::Answer(n, Box::new(Answer::SignatureKept(kept))))
                    },
                )
            }
            Effect::ChooseSignatureFile(kind) => {
                let lang = ctx.lang;
                let title = match kind {
                    SignatureFile::Image => owl_words::settings::SIG_IMAGE_TITLE,
                    SignatureFile::Html => owl_words::settings::SIG_HTML_FIELD,
                }
                .get(lang)
                .to_owned();
                let desktop = self.desktop.clone();
                Task::perform(
                    async move {
                        let chosen = desktop.choose_files(title).await.ok();
                        let path = chosen.and_then(|c| c.into_iter().next());
                        match (kind, path) {
                            (SignatureFile::Html, Some(path)) => {
                                Answer::SignatureHtml(read_html(path).await)
                            }
                            (kind, path) => Answer::SignatureChosen(kind, path),
                        }
                    },
                    move |answer| Message::Sheet(Msg::Answer(n, Box::new(answer))),
                )
            }
        }
    }

    /// Ticks while a spinner turns (none with reduced motion, `still`);
    /// the window's focus and Escape while a sheet is open.
    pub fn subscription(&self, still: bool) -> Subscription<Message> {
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
        if spinning && !still {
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
            phase: (!around.still).then_some(self.phase),
            desktop: &self.desktop,
            around,
        };
        let close = Some(Message::Sheet(Msg::Close));
        let offset = around.pose.offset();
        match &self.open {
            None => under,
            Some(Open::Add(add)) => add
                .view(&see)
                .offset(offset)
                .still(around.still)
                .over(under, add.closable().then_some(Message::Sheet(Msg::Close))),
            Some(Open::Reconnect(r)) => r
                .view(&see)
                .offset(offset)
                .still(around.still)
                .over(under, close),
            Some(Open::Settings(s)) => match s.view(&see) {
                Some(sheet) => sheet.offset(offset).still(around.still).over(under, close),
                // Its account gone: nothing to set.
                None => under,
            },
            Some(Open::Keys) => keys::view(&see)
                .offset(offset)
                .still(around.still)
                .over(under, close),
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
    /// "Apparence", as the daemon last said.
    pub appearance: Appearance,
    /// The desktop's reduced motion: spinners are still.
    pub still: bool,
    /// Where the sheet is as it comes (opening.md, section 6.1).
    pub pose: Pose,
    /// The signature's preview, as the reader drew it.
    pub asides: &'a crate::reader::aside::Asides,
}

/// What a sheet's view is drawn with.
pub struct Seen<'a> {
    pub lang: Lang,
    pub scheme: Scheme,
    pub phase: Option<f32>,
    pub desktop: &'a Desktop,
    pub around: Around<'a>,
}

impl Seen<'_> {
    /// The look of an account in `colour`.
    pub fn look(&self, colour: &Colour) -> Look {
        Look::new(self.scheme, Accent::of_colour(colour, self.scheme))
            .faded(self.around.pose.opacity)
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
            None => {
                Look::new(self.scheme, Accent::none(self.scheme)).faded(self.around.pose.opacity)
            }
        }
    }
}

fn default_colour() -> Colour {
    Colour::try_from(COLOURS[0].to_owned()).unwrap_or_else(|_| unreachable!("a colour"))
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

    pub fn smtp() -> Id {
        Id::new("add-smtp")
    }

    pub fn user() -> Id {
        Id::new("add-user")
    }

    pub fn settings_imap() -> Id {
        Id::new("settings-imap")
    }

    pub fn settings_smtp() -> Id {
        Id::new("settings-smtp")
    }

    pub fn settings_user() -> Id {
        Id::new("settings-user")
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

    pub fn display_name() -> Id {
        Id::new("settings-display-name")
    }

    pub fn new_address() -> Id {
        Id::new("settings-new-address")
    }

    pub fn signature() -> Id {
        Id::new("settings-signature")
    }

    pub fn signature_html() -> Id {
        Id::new("settings-signature-html")
    }

    pub fn sender() -> Id {
        Id::new("settings-sender")
    }
}

/// "La garder": the remote images fetched once, by the reader's rules
/// (richer-writing.md section 2.2, step 5), then the signature handed to
/// the background process; the images that did not come named, left out.
async fn keep_signature(
    client: Option<Arc<Client>>,
    web: crate::reader::web::Web,
    account: AccountId,
    address: String,
    html: Option<String>,
    remote: Vec<String>,
    file: Option<(String, std::path::PathBuf)>,
) -> Result<settings::KeptNow, Problem> {
    let client = client.ok_or_else(|| {
        Problem::new(
            crate::words::LINK,
            "The background process does not answer.",
        )
    })?;
    let fetched = if remote.is_empty() {
        Vec::new()
    } else {
        web.fetch_all(remote).await
    };
    let failed: Vec<String> = fetched
        .iter()
        .filter(|(_, bytes)| bytes.is_none())
        .map(|(url, _)| {
            url.rsplit('/')
                .next()
                .filter(|n| !n.is_empty())
                .unwrap_or(url)
                .to_owned()
        })
        .collect();
    let fetched: Vec<(String, Vec<u8>)> = fetched
        .into_iter()
        .filter_map(|(url, bytes)| Some((url, bytes?)))
        .collect();
    let keep = html.map(|html| {
        let mut keep = crate::signed::to_keep(&html, &fetched);
        if let Some((src, path)) = file {
            keep.images.push((src, crate::signed::Image::Path(path)));
        }
        keep
    });
    let answer = crate::signed::keep(client, account, address, keep).await?;
    Ok(settings::KeptNow { answer, failed })
}

/// A chosen HTML file's text, a little more than a signature's 10,000
/// characters at most, to say it is too long; read off the event loop.
async fn read_html(path: std::path::PathBuf) -> Result<String, String> {
    tokio::task::spawn_blocking(move || {
        use std::io::Read;
        let mut text = String::new();
        std::fs::File::open(&path)
            .and_then(|f| f.take(256 * 1024).read_to_string(&mut text))
            .map(|_| text)
            .map_err(|e| e.to_string())
    })
    .await
    .map_err(|e| e.to_string())?
}
