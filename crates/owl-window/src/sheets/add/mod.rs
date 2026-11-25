//! "Ajouter un compte" (window-reading.md, section 8), three steps in one
//! sheet: which account (one of the desktop's online accounts, or an IMAP
//! server found from its address), signed in by `try_sign_in` while the
//! daemon surveys it; its name, colour and presence, written by
//! `add_account` at "Suivant" and not before; "Avant de copier", then the
//! copy started or left waiting. Closed before "Suivant", nothing remains
//! but the attempt the daemon forgets with the connection.

mod described;
mod facts;
mod view;

use std::path::PathBuf;

use owl_config::{Colour, Presence, SignInMethod};
use owl_link::{
    AddAccountAnswer, AppPassword, CopyFacts, DesktopAccount, DesktopAccountsAnswer, FoundServer,
    GoogleKind, Problem, SurveyEvent, TrySignInAnswer,
};
use owl_types::AccountId;
use owl_words::{Lang, Text, add as words, refusal};

use super::{
    Answer, Ask, Ctx, Effect, Msg as SheetMsg, Outside, Signing, is_gmail_address, is_gmail_server,
    refused,
};
use crate::app::Message;
use facts::before_said;
pub(super) use facts::mails_size;

/// The user's gestures on the add sheet.
#[derive(Debug, Clone)]
pub enum Msg {
    /// One of the desktop's accounts, by GNOME's id.
    Pick(String),
    /// "L'ajouter aux comptes en ligne".
    AddOnline,
    /// "Un serveur IMAP".
    Imap,
    Address(String),
    Server(String),
    Password(AppPassword),
    /// The address rested: its server looked up, if it is still `n`.
    Find(u64),
    /// Enter in the address.
    FindNow,
    /// "Le créer": Google's page for app passwords.
    CreateAppPassword,
    /// "Se connecter".
    SignIn,
    /// "Retour".
    Back,
    Name(String),
    Colour(Colour),
    Presence(Presence),
    /// "Suivant".
    Next,
    /// "Pas maintenant": the copy waits.
    NotNow,
    /// "Commencer la copie".
    Start,
}

/// Which step the sheet is at.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum At {
    /// Step 1: the desktop's accounts, or an IMAP server.
    Which,
    /// Step 1: GNOME's Settings opened, the account waited for.
    Gnome,
    /// Step 1: an IMAP server's address, server and password.
    Imap,
    /// Step 2: its name, colour and presence, while it is surveyed.
    Naming,
    /// Step 3: "Avant de copier".
    Before,
}

/// What GNOME's online accounts say.
#[derive(Debug, Clone)]
enum Listing {
    Asking,
    /// None here: the sheet has no such block.
    Unavailable,
    Listed(Vec<DesktopAccount>),
}

#[derive(Debug)]
enum Step {
    Which(Which),
    Gnome(Gnome),
    Imap(Imap),
    Naming(Box<Naming>),
    Before(Box<Before>),
}

#[derive(Debug, Default)]
struct Which {
    picked: Option<String>,
    signing: bool,
    refusal: Option<String>,
}

#[derive(Debug)]
struct Gnome {
    /// GNOME's accounts before its Settings opened: a new one is the
    /// user's.
    known: Vec<String>,
    refusal: Option<String>,
}

#[derive(Debug)]
struct Imap {
    address: String,
    server: String,
    /// The user wrote the server: what is found no longer replaces it.
    edited: bool,
    finding: Finding,
    password: AppPassword,
    /// Each change of the address: a lookup is for the last one only.
    typed: u64,
    signing: bool,
    refusal: Option<String>,
    /// The refusal asks for a new app password: it carries "Le créer",
    /// and the line above it goes.
    create: bool,
}

impl Default for Imap {
    fn default() -> Self {
        Imap {
            address: String::new(),
            server: String::new(),
            edited: false,
            finding: Finding::Idle,
            password: AppPassword::new(""),
            typed: 0,
            signing: false,
            refusal: None,
            create: false,
        }
    }
}

#[derive(Debug)]
enum Finding {
    Idle,
    Asking,
    Found(FoundServer),
}

#[derive(Debug)]
struct Naming {
    /// Where "Retour" goes: none once the account is added.
    back: Option<Box<Step>>,
    attempt: u64,
    address: String,
    name: String,
    colour: Colour,
    presence: Presence,
    survey: Survey,
    asking: bool,
    refusal: Option<String>,
    added: Option<Added>,
}

#[derive(Debug, Clone)]
enum Survey {
    Running,
    Done(CopyFacts),
    Failed(String),
}

/// The account as `add_account` wrote it.
#[derive(Debug, Clone)]
struct Added {
    account: AccountId,
    store: PathBuf,
    facts: CopyFacts,
    name: String,
    colour: Colour,
    presence: Presence,
}

#[derive(Debug)]
struct Before {
    added: Added,
    /// Where "Retour" goes: none when opened from the waiting banner.
    naming: Option<Box<Naming>>,
    starting: bool,
    refusal: Option<String>,
}

pub struct Add {
    /// The first start: no "Annuler" until an account is added.
    first: bool,
    listing: Listing,
    step: Step,
    /// The new account's colour until the user picks one.
    colour: Colour,
    /// Surveys come as events, perhaps before the sign-in's answer.
    early: Vec<SurveyEvent>,
}

/// An add sheet's gesture, as the window's message.
fn on(msg: Msg) -> Message {
    Message::Sheet(SheetMsg::Add(msg))
}

/// Gmail or Workspace, in words.
fn kind_words(kind: GoogleKind) -> Text {
    match kind {
        GoogleKind::Gmail => words::KIND_GMAIL,
        GoogleKind::Workspace => words::KIND_WORKSPACE,
    }
}

impl Which {
    /// One picked, and not signing in yet.
    fn can_sign_in(&self) -> bool {
        self.picked.is_some() && !self.signing
    }
}

impl Step {
    fn at(&self) -> At {
        match self {
            Step::Which(_) => At::Which,
            Step::Gnome(_) => At::Gnome,
            Step::Imap(_) => At::Imap,
            Step::Naming(_) => At::Naming,
            Step::Before(_) => At::Before,
        }
    }
}

fn looks_whole(address: &str) -> bool {
    address.rsplit_once('@').is_some_and(|(local, domain)| {
        !local.is_empty()
            && domain.contains('.')
            && !domain.starts_with('.')
            && !domain.ends_with('.')
    })
}

impl Add {
    pub(super) fn new(first: bool, colour: Colour) -> Add {
        Add {
            first,
            listing: Listing::Asking,
            step: Step::Which(Which::default()),
            colour,
            early: Vec::new(),
        }
    }

    /// "Avant de copier" of an account added before, its copy waiting.
    pub(super) fn before_of(
        account: &AccountId,
        facts: Option<CopyFacts>,
        ctx: &Ctx<'_>,
    ) -> Option<Add> {
        let rights = ctx.accounts.iter().find(|a| &a.id == account)?;
        let settings = rights.settings.as_ref()?;
        let Some(facts) = facts else {
            tracing::warn!(%account, "no survey kept for a copy waiting");
            return None;
        };
        let added = Added {
            account: account.clone(),
            store: ctx.paths.store_dir(account),
            facts,
            name: rights.name.clone(),
            colour: settings.colour.clone(),
            presence: settings.presence,
        };
        Some(Add {
            first: false,
            listing: Listing::Unavailable,
            colour: settings.colour.clone(),
            step: Step::Before(Box::new(Before {
                added,
                naming: None,
                starting: false,
                refusal: None,
            })),
            early: Vec::new(),
        })
    }

    pub fn at(&self) -> At {
        self.step.at()
    }

    /// The refusal under the fields, if any.
    pub fn refusal(&self) -> Option<&str> {
        match &self.step {
            Step::Which(w) => w.refusal.as_deref(),
            Step::Gnome(g) => g.refusal.as_deref(),
            Step::Imap(i) => i.refusal.as_deref(),
            Step::Naming(n) => n.refusal.as_deref().or(match &n.survey {
                Survey::Failed(why) => Some(why.as_str()),
                _ => None,
            }),
            Step::Before(b) => b.refusal.as_deref(),
        }
    }

    /// Asking the daemon, or waiting for it to sign in.
    pub fn busy(&self) -> bool {
        match &self.step {
            Step::Which(w) => w.signing,
            Step::Gnome(_) => false,
            Step::Imap(i) => i.signing || matches!(i.finding, Finding::Asking),
            Step::Naming(n) => n.asking,
            Step::Before(b) => b.starting,
        }
    }

    /// The server shown, at the IMAP step.
    pub fn server(&self) -> Option<&str> {
        match &self.step {
            Step::Imap(i) => Some(&i.server),
            _ => None,
        }
    }

    /// Its survey is done, at the naming step.
    pub fn surveyed_now(&self) -> bool {
        matches!(&self.step, Step::Naming(n) if !matches!(n.survey, Survey::Running))
    }

    fn added(&self) -> Option<&Added> {
        match &self.step {
            Step::Naming(n) => n.added.as_ref(),
            Step::Before(b) => Some(&b.added),
            _ => None,
        }
    }

    /// The first start cannot be closed before an account is added.
    pub fn closable(&self) -> bool {
        !self.first || self.added().is_some()
    }

    /// Closed: an added account is shown, its copy waiting.
    pub(super) fn close(&mut self) -> Effect {
        if !self.closable() {
            return Effect::None;
        }
        let close = Effect::Close(self.added().map(|a| a.account.clone()));
        match self.attempt() {
            // Before "Suivant": the daemon drops the attempt and its
            // password now.
            Some(attempt) => Effect::Many(vec![Effect::Ask(Ask::ForgetAttempt(attempt)), close]),
            None => close,
        }
    }

    /// The attempt signed in and not added yet.
    fn attempt(&self) -> Option<u64> {
        match &self.step {
            Step::Naming(n) if n.added.is_none() => Some(n.attempt),
            _ => None,
        }
    }

    /// Signing in, at step 1.
    fn signing(&self) -> bool {
        match &self.step {
            Step::Which(w) => w.signing,
            Step::Imap(i) => i.signing,
            _ => false,
        }
    }

    /// The link is up again: an attempt went with the former connection.
    pub(super) fn linked(&mut self, lang: Lang) -> Effect {
        if let Step::Naming(naming) = &mut self.step
            && naming.added.is_none()
        {
            let back = naming.back.take();
            self.step = back.map_or_else(|| Step::Which(Which::default()), |b| *b);
            self.set_refusal(refusal::NO_SUCH_ATTEMPT.get(lang).to_owned());
        }
        Effect::Ask(Ask::DesktopAccounts)
    }

    fn set_refusal(&mut self, words: String) {
        match &mut self.step {
            Step::Which(w) => w.refusal = Some(words),
            Step::Gnome(g) => g.refusal = Some(words),
            Step::Imap(i) => i.refusal = Some(words),
            Step::Naming(n) => n.refusal = Some(words),
            Step::Before(b) => b.refusal = Some(words),
        }
    }

    pub(super) fn spinning(&self) -> bool {
        match &self.step {
            Step::Gnome(_) => true,
            Step::Naming(n) => matches!(n.survey, Survey::Running),
            _ => false,
        }
    }

    /// The first start's title, or another account's.
    fn title(&self) -> Text {
        if self.first {
            words::TITLE_FIRST
        } else {
            words::TITLE
        }
    }

    /// Whether the desktop's accounts are shown, above the IMAP server.
    fn listed_here(&self) -> bool {
        matches!(self.listing, Listing::Listed(_))
    }

    /// The IMAP server's label: "or", under the desktop's accounts.
    fn server_label(&self) -> Text {
        if self.listed_here() {
            words::SERVER_OR
        } else {
            words::SERVER_ONLY
        }
    }

    fn listed(&self) -> &[DesktopAccount] {
        match &self.listing {
            Listing::Listed(accounts) => accounts,
            Listing::Asking | Listing::Unavailable => &[],
        }
    }

    fn take(&mut self) -> Step {
        std::mem::replace(&mut self.step, Step::Which(Which::default()))
    }

    pub(super) fn update(&mut self, msg: Msg) -> Effect {
        match (msg, &mut self.step) {
            (Msg::Pick(id), Step::Which(which)) => {
                which.picked = Some(id);
                which.refusal = None;
                Effect::None
            }
            (Msg::AddOnline, Step::Which(_)) => {
                let known = self
                    .listed()
                    .iter()
                    .map(|a| a.goa_account.clone())
                    .collect();
                self.step = Step::Gnome(Gnome {
                    known,
                    refusal: None,
                });
                Effect::Start(Outside::OnlineAccounts)
            }
            (Msg::Imap, Step::Which(_)) => {
                self.step = Step::Imap(Imap::default());
                Effect::None
            }
            (Msg::Address(address), Step::Imap(imap)) => {
                imap.address = address;
                imap.typed += 1;
                imap.refusal = None;
                imap.create = false;
                if !imap.edited {
                    imap.server.clear();
                    imap.finding = Finding::Idle;
                }
                if looks_whole(&imap.address) && !imap.edited {
                    Effect::FindLater(imap.typed)
                } else {
                    Effect::None
                }
            }
            (Msg::Find(typed), Step::Imap(imap)) if typed == imap.typed => imap.find(),
            (Msg::FindNow, Step::Imap(imap)) => imap.find(),
            (Msg::Server(server), Step::Imap(imap)) => {
                imap.server = server;
                imap.edited = true;
                imap.refusal = None;
                imap.create = false;
                Effect::None
            }
            (Msg::Password(password), Step::Imap(imap)) => {
                imap.password = password;
                imap.refusal = None;
                imap.create = false;
                Effect::None
            }
            (Msg::CreateAppPassword, Step::Imap(_)) => Effect::Start(Outside::AppPasswords),
            (Msg::SignIn, Step::Which(which)) => {
                let Some(picked) = which.picked.clone() else {
                    return Effect::None;
                };
                let Some(account) = self
                    .listed()
                    .iter()
                    .find(|a| a.goa_account == picked && a.added.is_none())
                    .cloned()
                else {
                    return Effect::None;
                };
                let Step::Which(which) = &mut self.step else {
                    return Effect::None;
                };
                if which.signing {
                    return Effect::None;
                }
                which.signing = true;
                which.refusal = None;
                Effect::Ask(Ask::TrySignIn {
                    address: account.address,
                    sign_in: SignInMethod::Goa,
                    goa_account: Some(account.goa_account),
                    server: None,
                    app_password: None,
                })
            }
            (Msg::SignIn, Step::Imap(imap)) => {
                if imap.signing || !imap.complete() {
                    return Effect::None;
                }
                imap.signing = true;
                imap.refusal = None;
                imap.create = false;
                Effect::Ask(Ask::TrySignIn {
                    address: imap.address.trim().to_owned(),
                    sign_in: SignInMethod::AppPassword,
                    goa_account: None,
                    server: Some(imap.server.trim().to_owned()),
                    app_password: Some(imap.password.clone()),
                })
            }
            (Msg::Back, Step::Gnome(_) | Step::Imap(_)) => {
                self.step = Step::Which(Which::default());
                self.preselect();
                Effect::None
            }
            (Msg::Back, Step::Naming(naming)) => {
                let Some(back) = naming.back.take() else {
                    return Effect::None;
                };
                let attempt = naming.attempt;
                self.step = *back;
                match &mut self.step {
                    Step::Which(w) => w.signing = false,
                    Step::Imap(i) => i.signing = false,
                    _ => {}
                }
                // The attempt dropped, its password wiped.
                Effect::Ask(Ask::ForgetAttempt(attempt))
            }
            (Msg::Back, Step::Before(before)) => match before.naming.take() {
                Some(naming) => {
                    self.step = Step::Naming(naming);
                    Effect::None
                }
                None => Effect::None,
            },
            (Msg::Name(name), Step::Naming(naming)) => {
                naming.name = name;
                Effect::None
            }
            (Msg::Colour(colour), Step::Naming(naming)) => {
                naming.colour = colour;
                Effect::None
            }
            (Msg::Presence(presence), Step::Naming(naming)) => {
                naming.presence = presence;
                Effect::None
            }
            (Msg::Next, Step::Naming(naming)) => {
                if naming.unchanged() {
                    // Back from "Avant de copier", nothing changed: on
                    // again, asking nothing.
                    self.go_before();
                    Effect::None
                } else {
                    naming.next()
                }
            }
            (Msg::NotNow, Step::Before(before)) => {
                Effect::Close(Some(before.added.account.clone()))
            }
            (Msg::Start, Step::Before(before)) => {
                if before.starting {
                    return Effect::None;
                }
                before.starting = true;
                before.refusal = None;
                Effect::Ask(Ask::StartCopy(before.added.account.clone()))
            }
            _ => Effect::None,
        }
    }

    /// The first of the desktop's accounts not added, when none is picked.
    fn preselect(&mut self) {
        let first = self
            .listed()
            .iter()
            .find(|a| a.added.is_none())
            .map(|a| a.goa_account.clone());
        if let Step::Which(which) = &mut self.step
            && which.picked.is_none()
        {
            which.picked = first;
        }
    }

    pub(super) fn answered(&mut self, answer: Answer, lang: Lang) -> Effect {
        match answer {
            Answer::Desktop(listing) => self.listed_again(listing),
            Answer::Found(address, found) => {
                if let Step::Imap(imap) = &mut self.step
                    && imap.address.trim() == address
                {
                    match found {
                        Ok(found) => {
                            if !imap.edited {
                                imap.server = found.server.clone();
                            }
                            imap.finding = Finding::Found(found);
                        }
                        Err(problem) => {
                            tracing::info!(code = %problem.code, "no server found");
                            imap.finding = Finding::Idle;
                        }
                    }
                }
                Effect::None
            }
            Answer::Tried(tried) => self.tried(tried, lang),
            Answer::Added(added) => {
                let Step::Naming(naming) = &mut self.step else {
                    return Effect::None;
                };
                naming.asking = false;
                match added {
                    Ok(answer) if answer.started => Effect::Close(Some(answer.account)),
                    Ok(answer) => {
                        let AddAccountAnswer {
                            account,
                            store,
                            facts,
                            ..
                        } = answer;
                        naming.added = Some(Added {
                            account,
                            store,
                            facts,
                            name: naming.name.trim().to_owned(),
                            colour: naming.colour.clone(),
                            presence: naming.presence,
                        });
                        naming.back = None;
                        self.go_before();
                        Effect::None
                    }
                    Err(problem) => {
                        naming.refusal = Some(crate::words::refusal(lang, &problem).to_owned());
                        Effect::None
                    }
                }
            }
            Answer::Set(set) => {
                let Step::Naming(naming) = &mut self.step else {
                    return Effect::None;
                };
                naming.asking = false;
                match set {
                    Ok(rights) => {
                        if let Some(added) = &mut naming.added {
                            added.name = rights.name;
                            if let Some(settings) = rights.settings {
                                added.colour = settings.colour;
                                added.presence = settings.presence;
                            }
                        }
                        self.go_before();
                    }
                    Err(problem) => {
                        naming.refusal = Some(crate::words::refusal(lang, &problem).to_owned());
                    }
                }
                Effect::None
            }
            Answer::Started(started) => {
                let Step::Before(before) = &mut self.step else {
                    return Effect::None;
                };
                before.starting = false;
                match started {
                    Ok(_) => Effect::Close(Some(before.added.account.clone())),
                    Err(problem) => {
                        before.refusal = Some(crate::words::refusal(lang, &problem).to_owned());
                        Effect::None
                    }
                }
            }
            Answer::Opened(outside, Err(_)) => {
                let words = match outside {
                    Outside::OnlineAccounts => words::GOA_NOT_OPENED,
                    Outside::AppPasswords => words::BROWSER_NOT_OPENED,
                };
                self.set_refusal(words.get(lang).to_owned());
                Effect::None
            }
            Answer::Opened(_, Ok(()))
            | Answer::Reconnected(_)
            | Answer::Forgot(_)
            | Answer::Facts(..)
            | Answer::Setting(..)
            | Answer::Agents(..)
            | Answer::Removed(..)
            | Answer::Erased(_)
            | Answer::Status(_)
            | Answer::Counted(..)
            | Answer::ArchiveFolder(..) => Effect::None,
        }
    }

    /// GNOME's accounts, as the daemon now lists them: one just added in
    /// its Settings picked; one picked and gone, unpicked.
    fn listed_again(&mut self, listing: Result<DesktopAccountsAnswer, Problem>) -> Effect {
        self.listing = match listing {
            Ok(list) if list.available => Listing::Listed(list.accounts),
            Ok(_) => Listing::Unavailable,
            Err(problem) => {
                tracing::warn!(code = %problem.code, "the desktop's accounts");
                Listing::Unavailable
            }
        };
        let listed = self.listed().to_vec();
        match &mut self.step {
            Step::Gnome(gnome) => {
                // The account the user just added in GNOME's Settings:
                // back to step 1, picked.
                if let Some(new) = listed
                    .iter()
                    .find(|a| a.added.is_none() && !gnome.known.contains(&a.goa_account))
                {
                    self.step = Step::Which(Which {
                        picked: Some(new.goa_account.clone()),
                        ..Which::default()
                    });
                }
            }
            Step::Which(which) => {
                if which.picked.as_ref().is_some_and(|p| {
                    !listed
                        .iter()
                        .any(|a| &a.goa_account == p && a.added.is_none())
                }) {
                    which.picked = None;
                }
                self.preselect();
            }
            _ => {}
        }
        Effect::None
    }

    /// The sign-in's answer: on to naming, or its refusal at step 1.
    fn tried(&mut self, tried: Result<TrySignInAnswer, Problem>, lang: Lang) -> Effect {
        if !self.signing() {
            // Asked before the user went back: not wanted.
            return forget(tried);
        }
        let step = self.take();
        let (address, server, gmail_guess) = match &step {
            Step::Which(which) => {
                let address = which
                    .picked
                    .as_ref()
                    .and_then(|p| self.listed().iter().find(|a| &a.goa_account == p))
                    .map(|a| a.address.clone())
                    .unwrap_or_default();
                (address, None, true)
            }
            Step::Imap(imap) => (
                imap.address.trim().to_owned(),
                Some(imap.server.trim().to_owned()),
                imap.gmail(),
            ),
            _ => {
                self.step = step;
                return Effect::None;
            }
        };
        match tried {
            Ok(tried) => {
                let survey = self
                    .early
                    .iter()
                    .position(|s| s.attempt == tried.attempt)
                    .map(|at| self.early.remove(at))
                    .map_or(Survey::Running, |s| survey_of(lang, s));
                let mut back = step;
                match &mut back {
                    Step::Which(w) => w.signing = false,
                    Step::Imap(i) => i.signing = false,
                    _ => {}
                }
                self.step = Step::Naming(Box::new(Naming {
                    back: Some(Box::new(back)),
                    attempt: tried.attempt,
                    address,
                    name: String::new(),
                    colour: self.colour.clone(),
                    presence: Presence::Notify,
                    survey,
                    asking: false,
                    refusal: None,
                    added: None,
                }));
            }
            Err(problem) => {
                let words = refused(
                    lang,
                    &problem,
                    Signing {
                        address: &address,
                        server: server.as_deref(),
                        gmail: gmail_guess,
                    },
                );
                self.step = step;
                match &mut self.step {
                    Step::Which(w) => {
                        w.signing = false;
                        w.refusal = Some(words);
                    }
                    Step::Imap(i) => {
                        i.signing = false;
                        i.refusal = Some(words);
                        i.create = gmail_guess
                            && matches!(
                                owl_types::Reason::from_code(&problem.code),
                                Some(
                                    owl_types::Reason::AppPasswordRequired
                                        | owl_types::Reason::PasswordRefused
                                )
                            );
                    }
                    _ => {}
                }
            }
        }
        Effect::None
    }

    /// From naming, once written, to "Avant de copier".
    fn go_before(&mut self) {
        let Step::Naming(naming) = self.take() else {
            return;
        };
        let Some(added) = naming.added.clone() else {
            self.step = Step::Naming(naming);
            return;
        };
        self.step = Step::Before(Box::new(Before {
            added,
            naming: Some(naming),
            starting: false,
            refusal: None,
        }));
    }

    /// An attempt's survey, done or failed.
    pub(super) fn surveyed(&mut self, event: SurveyEvent, lang: Lang) -> Effect {
        match &mut self.step {
            Step::Naming(naming) if naming.attempt == event.attempt && naming.added.is_none() => {
                naming.survey = survey_of(lang, event);
            }
            _ => {
                // Before its sign-in's answer: kept for it, a few at most.
                if self.early.len() >= 4 {
                    self.early.remove(0);
                }
                self.early.push(event);
            }
        }
        Effect::None
    }

    /// The colour the sheet is drawn in: the one chosen, once there is one.
    fn colour(&self) -> &Colour {
        match &self.step {
            Step::Naming(n) => &n.colour,
            Step::Before(b) => &b.added.colour,
            _ => &self.colour,
        }
    }
}

impl Imap {
    /// Its server looked up now, unless the user wrote one.
    fn find(&mut self) -> Effect {
        let address = self.address.trim().to_owned();
        // Asked or found already for this address (a change of it sets
        // finding back to idle): Enter, then the typing timer, ask once.
        if self.edited || !looks_whole(&address) || !matches!(self.finding, Finding::Idle) {
            return Effect::None;
        }
        self.finding = Finding::Asking;
        Effect::Ask(Ask::FindServer(address))
    }

    /// Complete, and not signing in yet.
    fn can_sign_in(&self) -> bool {
        self.complete() && !self.signing
    }

    fn complete(&self) -> bool {
        looks_whole(self.address.trim())
            && !self.server.trim().is_empty()
            && !self.password.expose().is_empty()
    }

    /// Gmail's: its app password is said.
    fn gmail(&self) -> bool {
        is_gmail_server(self.server.trim()) || is_gmail_address(self.address.trim())
    }
}

impl Naming {
    fn can_go_on(&self) -> bool {
        !self.name.trim().is_empty()
            && !self.asking
            && (self.added.is_some() || !matches!(self.survey, Survey::Failed(_)))
    }

    /// Added, and as it was written.
    fn unchanged(&self) -> bool {
        self.added.as_ref().is_some_and(|added| {
            added.name == self.name.trim()
                && added.colour == self.colour
                && added.presence == self.presence
        })
    }

    /// "Suivant": written now (`add_account`), or its settings changed
    /// since (`set_account`).
    fn next(&mut self) -> Effect {
        if !self.can_go_on() {
            return Effect::None;
        }
        let name = self.name.trim().to_owned();
        match &self.added {
            None => {
                self.asking = true;
                self.refusal = None;
                Effect::Ask(Ask::AddAccount {
                    attempt: self.attempt,
                    name,
                    colour: self.colour.clone(),
                    presence: self.presence,
                })
            }
            Some(added) => {
                self.asking = true;
                self.refusal = None;
                Effect::Ask(Ask::SetAccount {
                    account: added.account.clone(),
                    name,
                    colour: self.colour.clone(),
                    presence: self.presence,
                })
            }
        }
    }
}

/// A sign-in that came when no one wanted it: dropped at once.
pub(super) fn forget(tried: Result<TrySignInAnswer, Problem>) -> Effect {
    match tried {
        Ok(tried) => Effect::Ask(Ask::ForgetAttempt(tried.attempt)),
        Err(_) => Effect::None,
    }
}

fn survey_of(lang: Lang, event: SurveyEvent) -> Survey {
    match (event.facts, event.problem) {
        (Some(facts), _) => Survey::Done(facts),
        (None, Some(problem)) => Survey::Failed(crate::words::refusal(lang, &problem).to_owned()),
        (None, None) => Survey::Failed(refusal::SURVEY_FAILED.get(lang).to_owned()),
    }
}
