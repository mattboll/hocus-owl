//! "Ajouter un compte" (window-reading.md, section 8), three steps in one
//! sheet: which account (one of the desktop's online accounts, or "Un
//! serveur de courrier", its IMAP and SMTP servers found from its address,
//! opening.md section 3.3), signed in by `try_sign_in` while the
//! daemon surveys it; its name, colour and presence, written by
//! `add_account` at "Suivant" and not before; "Avant de copier", then the
//! copy started or left waiting. Closed before "Suivant", nothing remains
//! but the attempt the daemon forgets with the connection.

mod described;
mod facts;
mod view;

use std::path::PathBuf;

use owl_config::{Colour, Presence, SignInMethod, SmtpTls};
use owl_link::{
    AddAccountAnswer, AppPassword, CopyFacts, DesktopAccount, DesktopAccountsAnswer, FoundBy,
    FoundServer, GoogleKind, Problem, SurveyEvent, TrySignInAnswer, code,
};
use owl_types::AccountId;
use owl_words::{Lang, Text, add as words, refusal};

use super::{Answer, AppPasswords, Ask, Ctx, Effect, Msg as SheetMsg, Outside, Signing, refused};
use crate::app::Message;
use facts::before_said;
pub(super) use facts::mails_size;

/// The user's gestures on the add sheet.
#[derive(Debug, Clone)]
pub enum Msg {
    /// One of the desktop's accounts, by GNOME's id.
    Pick(String),
    /// "L'ajouter aux comptes en ligne de GNOME".
    AddOnline,
    /// "Un serveur de courrier".
    MailServer,
    Address(String),
    Password(AppPassword),
    /// "Modifier": the servers and the name it signs in with, as fields.
    Edit,
    /// The fields behind "Modifier".
    Imap(String),
    Smtp(String),
    User(String),
    /// The address rested: its server looked up, if it is still `n`.
    Find(u64),
    /// Enter in the address.
    FindNow,
    /// "Le créer": the provider's page for app passwords.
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
    /// Step 1: the desktop's accounts, or a mail server.
    Which,
    /// Step 1: GNOME's Settings opened, the account waited for.
    Gnome,
    /// Step 1: "Un serveur de courrier", its address and password, its
    /// servers found.
    MailServer,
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
    Mail(Mail),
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

/// "Un serveur de courrier": what is asked (the address, the password),
/// what is found (both servers), and behind "Modifier", the servers and the
/// name it signs in with as fields.
#[derive(Debug)]
struct Mail {
    address: String,
    password: AppPassword,
    /// `host:port`, as found or typed.
    imap: String,
    smtp: String,
    /// How `smtp`'s TLS begins, as found: sent with it, tried first; none
    /// once typed.
    smtp_tls: Option<SmtpTls>,
    /// The name it signs in with, typed behind "Modifier"; none, the
    /// address.
    user: Option<String>,
    /// "Modifier" pressed, or nothing found: the fields shown.
    editing: bool,
    /// A server typed: what is found no longer replaces them.
    edited: bool,
    finding: Finding,
    /// Each change of the address: a lookup is for the last one only.
    typed: u64,
    signing: bool,
    refusal: Option<String>,
    /// The refusal asks for a new app password: it carries "Le créer",
    /// and the line above it goes.
    create: bool,
}

impl Default for Mail {
    fn default() -> Self {
        Mail {
            address: String::new(),
            password: AppPassword::new(""),
            imap: String::new(),
            smtp: String::new(),
            smtp_tls: None,
            user: None,
            editing: false,
            edited: false,
            finding: Finding::Idle,
            typed: 0,
            signing: false,
            refusal: None,
            create: false,
        }
    }
}

/// The servers found from the address.
#[derive(Debug)]
enum Finding {
    Idle,
    Asking,
    Found(FoundServer),
    /// The address's mail is at Microsoft (Outlook, Microsoft 365): said in
    /// words, its domain named; nothing to sign in to.
    Microsoft(String),
    /// Nothing found: the fields, to write them.
    Failed,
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
            Step::Mail(_) => At::MailServer,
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
            Step::Mail(m) => m.refusal.as_deref(),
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
            Step::Mail(m) => m.signing || matches!(m.finding, Finding::Asking),
            Step::Naming(n) => n.asking,
            Step::Before(b) => b.starting,
        }
    }

    /// The IMAP server shown, at the mail server's step.
    pub fn server(&self) -> Option<&str> {
        match &self.step {
            Step::Mail(m) => Some(&m.imap),
            _ => None,
        }
    }

    /// The submission server shown, at the mail server's step.
    pub fn smtp(&self) -> Option<&str> {
        match &self.step {
            Step::Mail(m) => Some(&m.smtp),
            _ => None,
        }
    }

    /// The address's mail is at Microsoft, refused in words.
    pub fn at_microsoft(&self) -> bool {
        matches!(&self.step, Step::Mail(m) if matches!(m.finding, Finding::Microsoft(_)))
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
            Step::Mail(m) => m.signing,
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
            Step::Mail(m) => m.refusal = Some(words),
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

    /// Whether the desktop's accounts are shown, above the mail server.
    fn listed_here(&self) -> bool {
        matches!(self.listing, Listing::Listed(_))
    }

    /// The mail server's label: "or", under the desktop's accounts.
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
            (Msg::MailServer, Step::Which(_)) => {
                self.step = Step::Mail(Mail::default());
                Effect::None
            }
            (Msg::Address(address), Step::Mail(mail)) => mail.address(address),
            (Msg::Find(typed), Step::Mail(mail)) if typed == mail.typed => mail.find(),
            (Msg::FindNow, Step::Mail(mail)) => mail.find(),
            (Msg::Edit, Step::Mail(mail)) => {
                mail.editing = true;
                Effect::None
            }
            (Msg::Imap(imap), Step::Mail(mail)) => {
                mail.imap = imap;
                mail.typed_in();
                Effect::None
            }
            (Msg::Smtp(smtp), Step::Mail(mail)) => {
                mail.smtp = smtp;
                // Typed: its TLS is found when it is tried.
                mail.smtp_tls = None;
                mail.typed_in();
                Effect::None
            }
            (Msg::User(user), Step::Mail(mail)) => {
                mail.user = Some(user);
                mail.refusal = None;
                mail.create = false;
                Effect::None
            }
            (Msg::Password(password), Step::Mail(mail)) => {
                mail.password = password;
                mail.refusal = None;
                mail.create = false;
                Effect::None
            }
            (Msg::CreateAppPassword, Step::Mail(mail)) => Effect::Start(Outside::AppPasswords(
                mail.app_passwords().unwrap_or(AppPasswords::Google),
            )),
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
                    smtp: None,
                    smtp_tls: None,
                    user: None,
                })
            }
            (Msg::SignIn, Step::Mail(mail)) => mail.sign_in(),
            (Msg::Back, Step::Gnome(_) | Step::Mail(_)) => {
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
                    Step::Mail(m) => m.signing = false,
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
                if let Step::Mail(mail) = &mut self.step
                    && mail.address.trim() == address
                {
                    mail.found(found);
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
                    Outside::AppPasswords(_) => words::BROWSER_NOT_OPENED,
                };
                self.set_refusal(words.get(lang).to_owned());
                Effect::None
            }
            Answer::Opened(_, Ok(()))
            | Answer::Reconnected(_)
            | Answer::Forgot(_)
            | Answer::Facts(..)
            | Answer::Setting(..)
            | Answer::Agents(_)
            | Answer::Appearance(_)
            | Answer::Removed(..)
            | Answer::Erased(_)
            | Answer::Status(_)
            | Answer::Counted(..)
            | Answer::Folders(..)
            | Answer::FoundAliases(..)
            | Answer::GmailSignature(_)
            | Answer::KeptSignature(..)
            | Answer::SignatureKept(_)
            | Answer::SignatureChosen(..)
            | Answer::SignatureHtml(_) => Effect::None,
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
        let (address, server, smtp, provider) = match &step {
            Step::Which(which) => {
                let address = which
                    .picked
                    .as_ref()
                    .and_then(|p| self.listed().iter().find(|a| &a.goa_account == p))
                    .map(|a| a.address.clone())
                    .unwrap_or_default();
                (address, None, None, Some(AppPasswords::Google))
            }
            Step::Mail(mail) => (
                mail.address.trim().to_owned(),
                Some(mail.imap.trim().to_owned()),
                Some(mail.smtp.trim().to_owned()).filter(|s| !s.is_empty()),
                mail.app_passwords(),
            ),
            _ => {
                self.step = step;
                return Effect::None;
            }
        };
        let gmail_guess = provider == Some(AppPasswords::Google);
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
                    Step::Mail(m) => m.signing = false,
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
                        smtp: smtp.as_deref(),
                        gmail: gmail_guess,
                    },
                );
                self.step = step;
                match &mut self.step {
                    Step::Which(w) => {
                        w.signing = false;
                        w.refusal = Some(words);
                    }
                    Step::Mail(m) => {
                        m.signing = false;
                        m.refusal = Some(words);
                        // A provider that asks for an app password: its
                        // page, beside the refusal.
                        m.create = provider.is_some()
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

impl Mail {
    /// The address typed: what was found for the former one forgotten, its
    /// servers looked up once it rests, unless the user wrote them.
    fn address(&mut self, address: String) -> Effect {
        self.address = address;
        self.typed += 1;
        self.refusal = None;
        self.create = false;
        if !self.edited {
            self.imap.clear();
            self.smtp.clear();
            self.smtp_tls = None;
            self.finding = Finding::Idle;
        } else if matches!(self.finding, Finding::Microsoft(_)) {
            self.finding = Finding::Idle;
        }
        if looks_whole(&self.address) && !self.edited {
            Effect::FindLater(self.typed)
        } else {
            Effect::None
        }
    }

    /// A server typed: kept as typed from now on.
    fn typed_in(&mut self) {
        self.edited = true;
        self.refusal = None;
        self.create = false;
    }

    /// Its servers looked up now, unless the user wrote them.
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

    /// `find_server`'s answer: both servers, unless the user wrote them;
    /// Outlook's refusal in words; nothing found, the fields to write them.
    fn found(&mut self, found: Result<FoundServer, Problem>) {
        match found {
            Ok(found) => {
                if !self.edited {
                    self.imap = found.server.clone();
                    if let Some(smtp) = &found.smtp {
                        self.smtp = smtp.server.clone();
                        self.smtp_tls = Some(smtp.tls);
                    }
                }
                self.finding = Finding::Found(found);
            }
            Err(problem) if problem.code == code::MICROSOFT => {
                let domain = self.address.trim().rsplit_once('@').map(|(_, d)| d);
                self.finding = Finding::Microsoft(domain.unwrap_or_default().to_lowercase());
            }
            Err(problem) => {
                tracing::info!(code = %problem.code, "no server found");
                self.finding = Finding::Failed;
                self.editing = true;
            }
        }
    }

    /// "Se connecter": the address, the password and both servers tried.
    fn sign_in(&mut self) -> Effect {
        if !self.can_sign_in() {
            return Effect::None;
        }
        self.signing = true;
        self.refusal = None;
        self.create = false;
        let address = self.address.trim().to_owned();
        let smtp = Some(self.smtp.trim().to_owned()).filter(|s| !s.is_empty());
        let user = self
            .user
            .as_deref()
            .map(str::trim)
            .filter(|u| !u.is_empty() && *u != address)
            .map(str::to_owned);
        Effect::Ask(Ask::TrySignIn {
            address,
            sign_in: SignInMethod::AppPassword,
            goa_account: None,
            server: Some(self.imap.trim().to_owned()),
            app_password: Some(self.password.clone()),
            smtp_tls: smtp.as_ref().and(self.smtp_tls),
            smtp,
            user,
        })
    }

    /// Complete, not at Microsoft, and not signing in yet.
    fn can_sign_in(&self) -> bool {
        self.complete() && !self.signing && !matches!(self.finding, Finding::Microsoft(_))
    }

    fn complete(&self) -> bool {
        looks_whole(self.address.trim())
            && !self.imap.trim().is_empty()
            && !self.password.expose().is_empty()
    }

    /// The provider that asks for an app password, by the address or the
    /// IMAP server found: its words and "Le créer".
    fn app_passwords(&self) -> Option<AppPasswords> {
        if matches!(self.finding, Finding::Microsoft(_)) {
            return None;
        }
        AppPasswords::of(self.imap.trim(), self.address.trim())
    }

    /// The name it signs in with, as its field shows it: the address
    /// unless he changed it.
    fn user_shown(&self) -> &str {
        self.user.as_deref().unwrap_or(self.address.trim())
    }

    /// How the servers were found, said under them; none while they are
    /// not shown.
    fn found_said(&self, lang: Lang) -> Option<String> {
        let Finding::Found(found) = &self.finding else {
            return None;
        };
        let silent = |server: &str| {
            let host = server.strip_suffix(":993").unwrap_or(server);
            words::servers_silent(lang, host)
        };
        if !found.answered {
            return Some(silent(&found.server));
        }
        if let Some(smtp) = found.smtp.as_ref().filter(|s| !s.answered) {
            return Some(silent(&smtp.server));
        }
        let domain = self.address.trim().rsplit_once('@').map(|(_, d)| d);
        Some(match (found.found_by, domain) {
            (FoundBy::Srv, Some(domain)) => words::servers_found_dns(lang, domain),
            _ => words::SERVERS_FOUND.get(lang).to_owned(),
        })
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
