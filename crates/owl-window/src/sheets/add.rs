//! "Ajouter un compte" (window-reading.md, section 8), three steps in one
//! sheet: which account (one of the desktop's online accounts, or an IMAP
//! server found from its address), signed in by `try_sign_in` while the
//! daemon surveys it; its name, colour and presence, written by
//! `add_account` at "Suivant" and not before; "Avant de copier", then the
//! copy started or left waiting. Closed before "Suivant", nothing remains
//! but the attempt the daemon forgets with the connection.

use std::path::PathBuf;

use iced::widget::{column, rich_text, row, span, text};
use iced::{Alignment, Element, Length};
use owl_config::{Colour, Presence, SignInMethod};
use owl_link::{
    AddAccountAnswer, AppPassword, CopyFacts, DesktopAccount, FoundServer, GoogleKind, SurveyEvent,
};
use owl_types::AccountId;
use owl_words::{Lang, account, add as words, number, refusal, sheet, state, window};

use super::{
    Answer, Ask, Ctx, Effect, Msg as SheetMsg, Outside, Seen, Signing, button_described,
    field_described, ids, is_gmail_address, is_gmail_server, note_described, refused,
};
use crate::a11y::{Acts, Node, Role, join};
use crate::app::Message;
use crate::fonts;
use crate::ui::{self, facts::Tone, note::Kind, sheet::Sheet};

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
            Answer::Desktop(listing) => {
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
                        // The account the user just added in GNOME's
                        // Settings: back to step 1, picked.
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
            Answer::Tried(tried) => {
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
                                        problem.code.as_str(),
                                        "app_password_required" | "password_refused"
                                    );
                            }
                            _ => {}
                        }
                    }
                }
                Effect::None
            }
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
            | Answer::Counted(..) => Effect::None,
        }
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

    pub(super) fn view<'a>(&'a self, see: &Seen<'_>) -> Sheet<'a, Message> {
        let lang = see.lang;
        let look = see.look(self.colour());
        let steps = |at: usize| window::step(lang, window::Step { at, of: 3 });
        let back = || {
            ui::button(look, sheet::BACK.get(lang))
                .on_press(Message::Sheet(SheetMsg::Add(Msg::Back)))
        };
        let refusal = |words: &Option<String>| {
            words
                .as_ref()
                .map(|w| ui::note::<Message>(look, Kind::Refused, w.clone()))
        };
        match &self.step {
            Step::Which(which) => {
                let title = if self.first {
                    words::TITLE_FIRST
                } else {
                    words::TITLE
                };
                let mut s = ui::sheet(look, title.get(lang)).steps(1, 3, steps(1));
                if let Listing::Listed(accounts) = &self.listing {
                    let rows: Vec<Element<'a, Message>> = if accounts.is_empty() {
                        vec![ui::note(look, Kind::Found, words::DESKTOP_NONE.get(lang)).into()]
                    } else {
                        accounts
                            .iter()
                            .map(|a| desktop_row(look, lang, a, which.picked.as_deref()))
                            .collect()
                    };
                    s = s
                        .push(ui::choices(look, words::DESKTOP.get(lang), rows))
                        .push(
                            row![
                                text(words::NOT_THERE.get(lang))
                                    .size(13.0)
                                    .font(fonts::MANROPE)
                                    .color(look.t.text2),
                                ui::link(look, words::ADD_ONLINE.get(lang))
                                    .on_press(Message::Sheet(SheetMsg::Add(Msg::AddOnline))),
                            ]
                            .spacing(8)
                            .align_y(Alignment::Center),
                        );
                }
                if let Some(note) = refusal(&which.refusal) {
                    s = s.push(note);
                }
                let listed = matches!(self.listing, Listing::Listed(_));
                let label = if listed {
                    words::SERVER_OR
                } else {
                    words::SERVER_ONLY
                };
                s = s.push(ui::choices(
                    look,
                    label.get(lang),
                    [
                        ui::choice(look, state::action::IMAP_SERVER.get(lang), false)
                            .line(words::IMAP_LINE.get(lang))
                            .on_press(Message::Sheet(SheetMsg::Add(Msg::Imap)))
                            .into(),
                    ],
                ));
                if !self.first {
                    s = s.action(
                        ui::button(look, sheet::CANCEL.get(lang))
                            .on_press(Message::Sheet(SheetMsg::Close)),
                    );
                }
                if listed {
                    let mut sign_in = ui::button(look, sheet::SIGN_IN.get(lang)).primary();
                    if which.picked.is_some() && !which.signing {
                        sign_in = sign_in.on_press(Message::Sheet(SheetMsg::Add(Msg::SignIn)));
                    }
                    s = s.action(sign_in);
                }
                s
            }
            Step::Gnome(gnome) => {
                let mut s = ui::sheet(look, words::GOA_TITLE.get(lang))
                    .steps(1, 3, steps(1))
                    .push(ui::note(
                        look,
                        Kind::Waiting(see.phase),
                        words::GOA_WAIT.get(lang),
                    ));
                if let Some(note) = refusal(&gnome.refusal) {
                    s = s.push(note);
                }
                s.back(back())
            }
            Step::Imap(imap) => {
                let on = |m: Msg| Message::Sheet(SheetMsg::Add(m));
                let hint = match &imap.finding {
                    Finding::Idle => None,
                    Finding::Asking => Some(words::FINDING),
                    Finding::Found(found) if imap.edited && imap.server != found.server => None,
                    Finding::Found(found) if found.answered => Some(words::FOUND),
                    Finding::Found(_) => Some(words::FOUND_SILENT),
                };
                let mut server = ui::field(look, words::SERVER.get(lang), &imap.server)
                    .id(ids::server())
                    .on_input(move |s| on(Msg::Server(s)));
                if let Some(hint) = hint {
                    server = server.hint(hint.get(lang));
                }
                let mut s = ui::sheet(look, state::action::IMAP_SERVER.get(lang))
                    .steps(1, 3, steps(1))
                    .push(
                        ui::field(look, words::ADDRESS.get(lang), &imap.address)
                            .id(ids::address())
                            .on_input(move |a| on(Msg::Address(a)))
                            .on_submit(on(Msg::FindNow)),
                    )
                    .push(server)
                    .push(
                        ui::field(look, words::PASSWORD.get(lang), imap.password.expose())
                            .password()
                            .id(ids::password())
                            .on_input(move |p| on(Msg::Password(AppPassword::new(p))))
                            .on_submit(on(Msg::SignIn)),
                    );
                // One statement, one action: a refusal asking for an app
                // password carries "Le créer" in place of the line.
                match &imap.refusal {
                    Some(case) if imap.create => s = s.push(create_refusal(look, lang, case)),
                    said => {
                        if imap.gmail() {
                            s = s.push(gmail_note(look, lang));
                        }
                        if let Some(note) = refusal(said) {
                            s = s.push(note);
                        }
                    }
                }
                let mut sign_in = ui::button(look, sheet::SIGN_IN.get(lang)).primary();
                if imap.complete() && !imap.signing {
                    sign_in = sign_in.on_press(on(Msg::SignIn));
                }
                s.back(back()).action(sign_in)
            }
            Step::Naming(naming) => {
                let on = |m: Msg| Message::Sheet(SheetMsg::Add(m));
                let survey: Element<'a, Message> = match &naming.survey {
                    Survey::Running => {
                        ui::note(look, Kind::Busy(see.phase), words::SURVEYING.get(lang)).into()
                    }
                    Survey::Done(facts) => ui::note(
                        look,
                        Kind::Found,
                        mails_size(lang, facts.messages, facts.bytes),
                    )
                    .into(),
                    Survey::Failed(why) => ui::note(look, Kind::Refused, why.clone()).into(),
                };
                let mut s = ui::sheet(look, words::NAME_TITLE.get(lang))
                    .steps(2, 3, steps(2))
                    .push(ui::note(
                        look,
                        Kind::Done,
                        words::connected(lang, &naming.address),
                    ))
                    .push(
                        ui::field(look, account::NAME.get(lang), &naming.name)
                            .id(ids::name())
                            .placeholder(words::NAME_PLACEHOLDER.get(lang))
                            .on_input(move |n| on(Msg::Name(n)))
                            .on_submit(on(Msg::Next)),
                    )
                    .push(super::colours(look, lang, &naming.colour, move |c| {
                        on(Msg::Colour(c))
                    }))
                    .push(super::presences(look, lang, naming.presence, move |p| {
                        on(Msg::Presence(p))
                    }))
                    .push(survey);
                if let Some(note) = refusal(&naming.refusal) {
                    s = s.push(note);
                }
                if naming.back.is_some() {
                    s = s.back(back());
                }
                let mut next = ui::button(look, sheet::NEXT.get(lang)).primary();
                if naming.can_go_on() {
                    next = next.on_press(on(Msg::Next));
                }
                s.action(next)
            }
            Step::Before(before) => {
                let on = |m: Msg| Message::Sheet(SheetMsg::Add(m));
                let added = &before.added;
                let mut s = ui::sheet(look, words::before_title(lang, &added.name))
                    .steps(3, 3, steps(3))
                    .push(before_facts(look, see, added));
                if let Some(note) = refusal(&before.refusal) {
                    s = s.push(note);
                }
                if before.naming.is_some() {
                    s = s.back(back());
                }
                let mut start = ui::button(look, words::START.get(lang)).primary();
                if !before.starting {
                    start = start.on_press(on(Msg::Start));
                }
                s.action(ui::button(look, words::NOT_NOW.get(lang)).on_press(on(Msg::NotNow)))
                    .action(start)
            }
        }
    }
}

impl Add {
    /// The sheet for screen readers, step by step as [`Add::view`] draws
    /// it: a modal dialog named by its title, its step said, its choices,
    /// fields, notes and buttons.
    pub(super) fn accessible(
        &self,
        lang: Lang,
        desktop: &crate::desktop::Desktop,
        acts: &mut Acts<Message>,
    ) -> Node {
        let on = |m: Msg| Message::Sheet(SheetMsg::Add(m));
        let steps = |at: usize| window::step(lang, window::Step { at, of: 3 });
        let dialog =
            |title: String, at: usize| Node::new("add", Role::Dialog, title).describe(steps(at));
        let back = |acts: &mut Acts<Message>| {
            button_described(acts, "add:back", sheet::BACK.get(lang), Some(on(Msg::Back)))
        };
        let refusal = |said: &Option<String>| {
            said.as_ref()
                .map(|w| note_described("add:refusal", w.clone()))
        };
        match &self.step {
            Step::Which(which) => {
                let title = if self.first {
                    words::TITLE_FIRST
                } else {
                    words::TITLE
                };
                let mut d = dialog(title.get(lang).to_owned(), 1);
                if let Listing::Listed(accounts) = &self.listing {
                    let mut group =
                        Node::new("add:desktop", Role::RadioGroup, words::DESKTOP.get(lang));
                    if accounts.is_empty() {
                        group = group.child(Node::new(
                            "add:desktop:none",
                            Role::Label,
                            words::DESKTOP_NONE.get(lang),
                        ));
                    }
                    let count = accounts.len();
                    for (n, account) in accounts.iter().enumerate() {
                        let kind = match account.kind {
                            GoogleKind::Gmail => words::KIND_GMAIL,
                            GoogleKind::Workspace => words::KIND_WORKSPACE,
                        }
                        .get(lang);
                        let line = match &account.added {
                            Some(_) => words::desktop_added(lang, kind),
                            None => words::desktop_line(lang, kind),
                        };
                        let picked = account.added.is_none()
                            && which.picked.as_deref() == Some(account.goa_account.as_str());
                        let card = Node::new(
                            format!("add:desktop:{n}"),
                            Role::RadioButton,
                            account.address.clone(),
                        )
                        .describe(line)
                        .checked(picked)
                        .set(n + 1, count);
                        group = group.child(match &account.added {
                            Some(_) => card.disabled(true),
                            None => acts.click(card, on(Msg::Pick(account.goa_account.clone()))),
                        });
                    }
                    d = d.child(group).child(button_described(
                        acts,
                        "add:online",
                        join(&[words::NOT_THERE.get(lang), words::ADD_ONLINE.get(lang)]),
                        Some(on(Msg::AddOnline)),
                    ));
                }
                if let Some(note) = refusal(&which.refusal) {
                    d = d.child(note);
                }
                let listed = matches!(self.listing, Listing::Listed(_));
                let label = if listed {
                    words::SERVER_OR
                } else {
                    words::SERVER_ONLY
                };
                d = d.child(
                    button_described(
                        acts,
                        "add:imap",
                        state::action::IMAP_SERVER.get(lang),
                        Some(on(Msg::Imap)),
                    )
                    .describe(join(&[label.get(lang), words::IMAP_LINE.get(lang)])),
                );
                if !self.first {
                    d = d.child(button_described(
                        acts,
                        "add:cancel",
                        sheet::CANCEL.get(lang),
                        Some(Message::Sheet(SheetMsg::Close)),
                    ));
                }
                if listed {
                    let can = which.picked.is_some() && !which.signing;
                    d = d.child(button_described(
                        acts,
                        "add:sign-in",
                        sheet::SIGN_IN.get(lang),
                        can.then(|| on(Msg::SignIn)),
                    ));
                }
                d
            }
            Step::Gnome(gnome) => {
                let mut d = dialog(words::GOA_TITLE.get(lang).to_owned(), 1)
                    .child(note_described("add:wait", words::GOA_WAIT.get(lang)));
                if let Some(note) = refusal(&gnome.refusal) {
                    d = d.child(note);
                }
                d.child(back(acts))
            }
            Step::Imap(imap) => {
                let mut d = dialog(state::action::IMAP_SERVER.get(lang).to_owned(), 1)
                    .child(field_described(
                        "add:address",
                        words::ADDRESS.get(lang),
                        &imap.address,
                        false,
                    ))
                    .child(field_described(
                        "add:server",
                        words::SERVER.get(lang),
                        &imap.server,
                        false,
                    ))
                    .child(field_described(
                        "add:password",
                        words::PASSWORD.get(lang),
                        "",
                        true,
                    ));
                match &imap.refusal {
                    Some(case) if imap.create => {
                        d = d.child(note_described("add:refusal", case.clone())).child(
                            button_described(
                                acts,
                                "add:create",
                                words::CREATE_IT.get(lang),
                                Some(on(Msg::CreateAppPassword)),
                            ),
                        );
                    }
                    said => {
                        if imap.gmail() {
                            d = d
                                .child(Node::new(
                                    "add:gmail",
                                    Role::Label,
                                    words::GMAIL_APP_PASSWORD.get(lang),
                                ))
                                .child(button_described(
                                    acts,
                                    "add:create",
                                    words::CREATE_IT.get(lang),
                                    Some(on(Msg::CreateAppPassword)),
                                ));
                        }
                        if let Some(note) = refusal(said) {
                            d = d.child(note);
                        }
                    }
                }
                let can = imap.complete() && !imap.signing;
                d.child(back(acts)).child(button_described(
                    acts,
                    "add:sign-in",
                    sheet::SIGN_IN.get(lang),
                    can.then(|| on(Msg::SignIn)),
                ))
            }
            Step::Naming(naming) => {
                let survey = match &naming.survey {
                    Survey::Running => words::SURVEYING.get(lang).to_owned(),
                    Survey::Done(facts) => mails_size(lang, facts.messages, facts.bytes),
                    Survey::Failed(why) => why.clone(),
                };
                let mut d = dialog(words::NAME_TITLE.get(lang).to_owned(), 2)
                    .child(Node::new(
                        "add:connected",
                        Role::Label,
                        words::connected(lang, &naming.address),
                    ))
                    .child(field_described(
                        "add:name",
                        account::NAME.get(lang),
                        &naming.name,
                        false,
                    ))
                    .child(super::colours_described(
                        lang,
                        "add",
                        &naming.colour,
                        |c| on(Msg::Colour(c)),
                        acts,
                    ))
                    .child(super::presences_described(
                        lang,
                        "add",
                        naming.presence,
                        |p| on(Msg::Presence(p)),
                        acts,
                    ))
                    .child(note_described("add:survey", survey));
                if let Some(note) = refusal(&naming.refusal) {
                    d = d.child(note);
                }
                if naming.back.is_some() {
                    d = d.child(back(acts));
                }
                d.child(button_described(
                    acts,
                    "add:next",
                    sheet::NEXT.get(lang),
                    naming.can_go_on().then(|| on(Msg::Next)),
                ))
            }
            Step::Before(before) => {
                let added = &before.added;
                let mut d = dialog(words::before_title(lang, &added.name), 3);
                for (n, fact) in before_said(lang, desktop, added).into_iter().enumerate() {
                    let value = match &fact.lead {
                        Some(lead) => join(&[lead, &fact.value]),
                        None => fact.value,
                    };
                    d = d.child(Node::new(
                        format!("add:fact:{n}"),
                        Role::Label,
                        join(&[&fact.key, &value]),
                    ));
                }
                if let Some(note) = refusal(&before.refusal) {
                    d = d.child(note);
                }
                if before.naming.is_some() {
                    d = d.child(back(acts));
                }
                d.child(button_described(
                    acts,
                    "add:not-now",
                    words::NOT_NOW.get(lang),
                    Some(on(Msg::NotNow)),
                ))
                .child(button_described(
                    acts,
                    "add:start",
                    words::START.get(lang),
                    (!before.starting).then(|| on(Msg::Start)),
                ))
            }
        }
    }
}

impl Imap {
    /// Its server looked up now, unless the user wrote one.
    fn find(&mut self) -> Effect {
        let address = self.address.trim().to_owned();
        if self.edited || !looks_whole(&address) {
            return Effect::None;
        }
        self.finding = Finding::Asking;
        Effect::Ask(Ask::FindServer(address))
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
pub(super) fn forget(tried: Result<owl_link::TrySignInAnswer, owl_link::Problem>) -> Effect {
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

/// "48 213 mails, 21 Go".
fn mails_size(lang: Lang, messages: u64, bytes: u64) -> String {
    words::mails_size(
        lang,
        words::MailsSize {
            n: messages,
            count: number::grouped(lang, messages),
            size: number::size(lang, bytes),
        },
    )
}

fn mails(lang: Lang, messages: u64) -> String {
    words::mails(
        lang,
        words::Mails {
            n: messages,
            count: number::grouped(lang, messages),
        },
    )
}

/// One of the desktop's accounts: its address, Gmail or Workspace, and
/// whether it is added already (shown greyed).
fn desktop_row<'a>(
    look: crate::theme::Look,
    lang: Lang,
    account: &DesktopAccount,
    picked: Option<&str>,
) -> Element<'a, Message> {
    let kind = match account.kind {
        GoogleKind::Gmail => words::KIND_GMAIL,
        GoogleKind::Workspace => words::KIND_WORKSPACE,
    }
    .get(lang);
    let (line, on_press) = match &account.added {
        Some(_) => (words::desktop_added(lang, kind), None),
        None => (
            words::desktop_line(lang, kind),
            Some(Message::Sheet(SheetMsg::Add(Msg::Pick(
                account.goa_account.clone(),
            )))),
        ),
    };
    let checked = account.added.is_none() && picked == Some(account.goa_account.as_str());
    let mut card = ui::choice(look, account.address.clone(), checked).line(line);
    if let Some(message) = on_press {
        card = card.on_press(message);
    }
    card.into()
}

/// "Gmail demande un mot de passe d'application… Le créer", the link in
/// the line.
fn gmail_note<'a>(look: crate::theme::Look, lang: Lang) -> Element<'a, Message> {
    let t = look.t;
    rich_text([
        span(format!("{} ", words::GMAIL_APP_PASSWORD.get(lang)))
            .font(fonts::MANROPE)
            .color(t.text2),
        span(words::CREATE_IT.get(lang))
            .font(fonts::MANROPE_BOLD)
            .color(look.accent.text)
            .link(Message::Sheet(SheetMsg::Add(Msg::CreateAppPassword))),
    ])
    .size(12.5)
    .line_height(1.5)
    .on_link_click(|message| message)
    .into()
}

/// A refusal asking for a new app password, "Le créer" after its words.
fn create_refusal<'a>(look: crate::theme::Look, lang: Lang, case: &str) -> Element<'a, Message> {
    let t = look.t;
    let said = rich_text([
        span(format!("{case} ")).font(fonts::MANROPE).color(t.text),
        span(words::CREATE_IT.get(lang))
            .font(fonts::MANROPE_BOLD)
            .color(look.accent.text)
            .link(Message::Sheet(SheetMsg::Add(Msg::CreateAppPassword))),
    ])
    .size(13.0)
    .line_height(1.45)
    .on_link_click(|message| message);
    ui::note(look, Kind::Refused, "").words(said).into()
}

/// One of "Avant de copier"'s facts: its key, its value, its tone; the
/// one saying nothing changes on the server, in two weights.
struct BeforeFact {
    key: String,
    value: String,
    tone: Option<Tone>,
    /// The value's bold lead ("Rien ne change"), before `value`.
    lead: Option<String>,
}

/// "Avant de copier"'s facts (S1): what, where, the space, the time of
/// each phase under the budget, nothing changes on the server, its
/// storage, what Gmail hides; for the view and for screen readers.
fn before_said(lang: Lang, desktop: &crate::desktop::Desktop, added: &Added) -> Vec<BeforeFact> {
    let facts = &added.facts;
    let fact = |key: &str, value: String| BeforeFact {
        key: key.to_owned(),
        value,
        tone: None,
        lead: None,
    };
    let what = if facts.gmail {
        words::what_gmail(
            lang,
            words::WhatGmail {
                mails: mails(lang, facts.messages),
                junk: mails(lang, facts.junk_messages),
            },
        )
    } else {
        words::what_server(
            lang,
            words::WhatServer {
                mails: mails(lang, facts.messages),
                junk: mails(lang, facts.junk_messages),
            },
        )
    };
    let path = desktop.show(&added.store);
    let location = match facts.free_disk {
        Some(free) => words::location_disk(
            lang,
            words::LocationDisk {
                path,
                free: number::size(lang, free),
            },
        ),
        None => words::location_only(lang, path),
    };
    let time = words::time_value(
        lang,
        words::TimeValue {
            recent: mails_size(lang, facts.recent_messages, facts.recent_bytes),
            recent_time: number::duration(lang, facts.recent_seconds),
            all_time: number::duration(lang, facts.all_seconds),
            budget: number::size(lang, facts.budget),
        },
    );
    let safe_key = if facts.gmail {
        words::ON_GMAIL
    } else {
        words::ON_SERVER
    };
    let mut rows = vec![
        fact(words::WHAT.get(lang), what),
        fact(words::LOCATION.get(lang), location),
        fact(
            words::SIZE.get(lang),
            words::size_value(lang, number::size(lang, facts.bytes)),
        ),
        fact(words::TIME.get(lang), time),
        BeforeFact {
            tone: Some(Tone::Safe),
            lead: Some(words::NOTHING_CHANGES.get(lang).to_owned()),
            ..fact(safe_key.get(lang), words::ONLY_READS.get(lang).to_owned())
        },
    ];
    if let Some(quota) = facts.quota
        && quota.limit > 0
    {
        let used = number::size(lang, quota.used);
        let limit = number::size(lang, quota.limit);
        let full = quota.used.saturating_mul(10) > quota.limit.saturating_mul(9);
        rows.push(if full {
            let percent = (quota.used.saturating_mul(100) / quota.limit).min(100);
            BeforeFact {
                tone: Some(Tone::Warning),
                ..fact(
                    words::STORAGE.get(lang),
                    words::storage_full(
                        lang,
                        words::StorageFull {
                            percent,
                            used,
                            limit,
                        },
                    ),
                )
            }
        } else {
            fact(
                words::STORAGE.get(lang),
                words::storage_value(lang, words::StorageValue { used, limit }),
            )
        });
    }
    for warning in &facts.warnings {
        let said = match warning.as_str() {
            "all_mail_hidden" => words::ALL_MAIL_HIDDEN,
            "folder_limit" => words::FOLDER_LIMIT,
            _ => continue,
        };
        rows.push(BeforeFact {
            tone: Some(Tone::Warning),
            ..fact(words::WARNING.get(lang), said.get(lang).to_owned())
        });
    }
    rows
}

/// "Avant de copier"'s facts, drawn.
fn before_facts<'a>(
    look: crate::theme::Look,
    see: &Seen<'_>,
    added: &Added,
) -> Element<'a, Message> {
    let t = look.t;
    let rows: Vec<ui::facts::Fact<'a, Message>> = before_said(see.lang, see.desktop, added)
        .into_iter()
        .map(|said| {
            let mut fact = match said.lead {
                Some(lead) => ui::fact(look, said.key, "").value(
                    rich_text::<(), _, _, _>([
                        span(format!("{lead} "))
                            .font(fonts::MANROPE_BOLD)
                            .color(t.back_t),
                        span(said.value).font(fonts::MANROPE).color(t.back_t),
                    ])
                    .size(13.5)
                    .line_height(1.5)
                    .width(Length::Fill),
                ),
                None => ui::fact(look, said.key, said.value),
            };
            if let Some(tone) = said.tone {
                fact = fact.tone(tone);
            }
            fact
        })
        .collect();
    column![ui::facts(look, rows)].into()
}
