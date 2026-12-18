//! "Régler <compte>" (window-reading.md, section 9; S32, S33, S37, S54):
//! the account's connection at the top (a plain server's servers,
//! "Modifier les serveurs" tried before they are kept, opening.md section
//! 3.3), then three parts, one shown at a time. "Le compte": its name,
//! colour and presence, where Ranger and sent mail go, removing it, its
//! copy kept or erased, in a second step. "Écrire": its addresses, the
//! name and the signature its mail carries (writing.md, section 8). "Les
//! agents": what they may read of it and do, what is not for them and how
//! much. Under the part shown, pinned, "Tous les comptes": the agents'
//! switch and "Apparence", the window light or dark. A kept copy's own
//! sheet reconnects the account or erases the copy, in a second step too.
//!
//! Each gesture is a request: the daemon writes the configuration, applies
//! it and tells every window the accounts as they now are. The sheet draws
//! the window's accounts, so it shows the daemon's value, never its own
//! guess; it keeps only what is typed and not yet sent, and the counts it
//! reads from the store.

mod addresses;
mod described;
mod signature;
mod view;

pub use signature::{KeptNow, SigMsg, removed_words};

use iced::widget::text_editor;
use owl_config::{Appearance, Colour, Presence, Provider, SignInMethod};
use owl_link::{AccountRights, AccountSettings, Problem};
use owl_store::ApartCounts;
use owl_types::{AccountId, AgentsDo, AgentsRead, Reason, same_identity};
use owl_words::{Lang, Text, add, number, settings as words};

use super::{
    Answer, AppPasswords, Ask, Ctx, Effect, Folders, Msg as SheetMsg, Setting, Signing, refused,
};
use crate::app::{Message, apart_of};
use crate::list::Place;
use crate::sidebar;

/// The user's gestures on the settings sheet.
#[derive(Debug, Clone)]
pub enum Msg {
    Name(String),
    /// Enter in the name's field.
    SubmitName,
    /// "Nom affiché" typed.
    DisplayName(String),
    /// Enter in its field.
    SubmitDisplayName,
    /// The signature edited.
    Signature(text_editor::Action),
    /// An address of "Tes adresses" pressed: its name and signature shown
    /// (richer-writing.md section 3).
    PickAddress(String),
    /// "Proposer" on (true) or off.
    Propose(String, bool),
    /// "Par défaut".
    DefaultFrom(String),
    /// "Ajouter une adresse…": its field.
    AddAddress,
    /// The address being typed.
    NewAddress(String),
    /// "Vérifier en t'envoyant un mail" ("Ajouter" on a plain server), or
    /// Enter in its field.
    KeepAddress,
    /// "Vérifier en t'envoyant un mail" on an address of the list.
    Verify(String),
    /// A signature with an image or HTML (richer-writing.md section 2).
    Sig(SigMsg),
    Colour(Colour),
    Presence(Presence),
    Read(AgentsRead),
    /// "Lire seulement", "Aussi ranger…".
    Do(AgentsDo),
    Secrets(bool),
    Confidential(bool),
    /// The sender being typed.
    Sender(String),
    /// "Ajouter", or Enter in its field.
    AddSender,
    /// ✕ on a sender.
    DropSender(String),
    /// One of the sheet's parts pressed: shown.
    Part(Part),
    /// "Voir lesquelles": the account's "Pas pour les agents".
    SeeWhich,
    /// "Tout couper" (false), "Rebrancher" (true).
    Agents(bool),
    /// "Apparence": "Comme le bureau", "Clair", "Sombre".
    Appearance(Appearance),
    /// "Se reconnecter", "Reconnecter le compte".
    Reconnect,
    /// "Retirer…": the second step.
    Remove,
    /// Its copy kept (true) or erased.
    Keep(bool),
    /// "Retirer <nom>".
    RemoveNow,
    /// "Effacer la copie" of a kept copy: the second step.
    Erase,
    /// "Effacer la copie", in the second step.
    EraseNow,
    /// "Modifier les serveurs": the servers' step.
    EditServers,
    /// The servers' fields.
    Imap(String),
    Smtp(String),
    User(String),
    /// "Essayer et garder".
    KeepServers,
    /// "Annuler": back from a second step.
    Back,
    /// "Fermer".
    Done,
}

/// Which step the sheet is at.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum At {
    /// An account's settings.
    Settings,
    /// "Retirer <compte> de Hocus Owl ?"
    Remove { keep: bool },
    /// A kept copy's settings.
    Kept,
    /// "Effacer la copie de <compte> ?"
    Erase,
    /// "Les serveurs de <compte>": its servers and the name it signs in
    /// with, tried before they are kept.
    Servers,
    /// "Ta signature sur Gmail": what was found, before "La garder".
    Gmail,
    /// "Coller du HTML".
    Html,
}

/// The sheet's parts, one shown at a time under the connection; what
/// holds for every account stays under them all.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Part {
    /// "Le compte": its name, colour and presence, where a plain
    /// server's mail goes, removing it.
    Account,
    /// "Écrire": its addresses, the name and the signature its mail
    /// carries.
    Writing,
    /// "Les agents": what they read and do, what is not for them.
    Agents,
}

/// The parts in the sheet's order, each with its title.
const PARTS: [(Part, Text); 3] = [
    (Part::Account, words::PART_ACCOUNT),
    (Part::Writing, words::PART_WRITING),
    (Part::Agents, words::PART_AGENTS),
];

/// Where a refusal is said: under what was asked.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum Under {
    /// Its name, colour or presence.
    Account,
    /// The name or the signature its mail carries.
    Writing,
    Read,
    Do,
    Apart,
    Senders,
    /// "Tous les comptes": the agents' switch, "Apparence".
    AllAccounts,
    /// Removing, erasing, reconnecting a kept copy.
    Step,
    /// The servers tried.
    Servers,
    /// "Tes adresses".
    Addresses,
}

impl Under {
    /// The part that holds what was asked; none for what every part
    /// shows, and for a step of its own.
    fn part(self) -> Option<Part> {
        match self {
            Self::Account => Some(Part::Account),
            Self::Writing | Self::Addresses => Some(Part::Writing),
            Self::Read | Self::Do | Self::Apart | Self::Senders => Some(Part::Agents),
            Self::AllAccounts | Self::Step | Self::Servers => None,
        }
    }
}

/// The servers as typed in their step, from the account's own.
#[derive(Debug, Clone, Default)]
struct Servers {
    imap: String,
    smtp: String,
    user: String,
    /// Tried: the answer awaited.
    trying: bool,
}

/// What the sheet does once the name typed is taken.
#[derive(Debug, Clone, PartialEq, Eq)]
enum Leave {
    Close,
    SeeWhich,
    Reconnect,
    /// Another address picked: the sheet stays.
    Stay,
    /// A message from this address to the account's own, to check it.
    Write(String),
}

pub struct Settings {
    account: AccountId,
    at: At,
    /// The part shown.
    part: Part,
    /// The name as typed, sent at Enter or on leaving.
    name: String,
    /// "Nom affiché" as typed, sent at Enter or on leaving.
    display_name: String,
    /// The signature as typed, sent on leaving.
    signature: text_editor::Content,
    /// A sender being typed.
    sender: String,
    /// Messages and bytes on disk, as the daemon counts them.
    size: Option<(u64, u64)>,
    /// What is set apart, by reason, under the account's settings.
    counts: Option<ApartCounts>,
    /// A plain server's folders found in its store, once read.
    folders: Option<Folders>,
    /// The servers being set.
    servers: Servers,
    /// Leaving once what was typed is taken: what is left to send.
    leaving: Option<(Leave, Vec<Setting>)>,
    /// Removing, erasing or reconnecting asked: its answer awaited.
    asking: bool,
    /// The account as it was when its removal or erasing was asked: the
    /// daemon tells it gone before its folder is, and the sheet waits for
    /// its answer, a refusal included.
    held: Option<Box<AccountRights>>,
    refusal: Option<(Under, String)>,
    /// The address's signature with an image or HTML.
    sig: signature::Sig,
    /// "Tes adresses", and the one whose name and signature are shown.
    addresses: addresses::Addresses,
}

impl Settings {
    /// The sheet for `account`, and what it asks first: the account's
    /// size, and what is set apart in it.
    pub(super) fn open(account: &AccountId, ctx: &Ctx<'_>) -> Option<(Settings, Effect)> {
        let rights = ctx.accounts.iter().find(|a| &a.id == account)?;
        let settings = rights.settings.as_ref()?;
        let at = if settings.kept {
            At::Kept
        } else {
            At::Settings
        };
        let sheet = Settings {
            account: account.clone(),
            at,
            part: Part::Account,
            name: rights.name.clone(),
            display_name: settings.display_name.clone(),
            signature: text_editor::Content::with_text(&settings.signature),
            sender: String::new(),
            size: None,
            counts: None,
            folders: None,
            servers: Servers::default(),
            leaving: None,
            asking: false,
            held: None,
            refusal: None,
            sig: signature::Sig::new(settings),
            addresses: addresses::Addresses::new(settings),
        };
        let effect = Effect::Many(vec![
            Effect::Ask(Ask::Status),
            sheet.count(settings),
            sheet.sig.read(account),
            sheet.addresses.read(account, settings),
        ]);
        Some((sheet, effect))
    }

    pub fn at(&self) -> At {
        self.at
    }

    pub fn account(&self) -> &AccountId {
        &self.account
    }

    /// The part its settings show.
    pub fn part(&self) -> Part {
        self.part
    }

    /// The refusal the sheet says, if any.
    pub fn refusal(&self) -> Option<&str> {
        self.refusal.as_ref().map(|(_, words)| words.as_str())
    }

    /// What is set apart, once counted.
    pub fn counts(&self) -> Option<&ApartCounts> {
        self.counts.as_ref()
    }

    fn rights<'c>(&self, accounts: &'c [AccountRights]) -> Option<&'c AccountRights> {
        accounts.iter().find(|a| a.id == self.account)
    }

    /// What is set apart under `settings`, and a plain server's folders,
    /// read again: only an open account's.
    fn count(&self, settings: &AccountSettings) -> Effect {
        if settings.kept {
            return Effect::None;
        }
        let count = Effect::Count(self.account.clone(), apart_of(settings));
        if settings.provider == Provider::Gmail {
            return count;
        }
        Effect::Many(vec![count, Effect::Folders(self.account.clone())])
    }

    /// Where Ranger puts mail, on a plain server: the account's setting,
    /// else the folder its store lists, else "Archives", which the first
    /// Ranger creates (triage.md, section 2). `None` on Gmail, and until
    /// the store was read.
    fn archive_folder(&self, settings: &AccountSettings) -> Option<String> {
        if settings.provider == Provider::Gmail {
            return None;
        }
        let set = settings.archive_folder.trim();
        if !set.is_empty() {
            return Some(set.to_owned());
        }
        let found = self.folders.as_ref()?;
        Some(
            found
                .archive
                .clone()
                .unwrap_or_else(|| owl_types::ARCHIVE_NAMES[1].to_owned()),
        )
    }

    /// Where a plain server's sent mail goes, as its store lists it
    /// ("Les envoyés vont dans : Sent"): `Some(None)` without a Sent
    /// folder (no copy is made, none created). `None` on Gmail, and until
    /// the store was read.
    fn sent_folder(&self, settings: &AccountSettings) -> Option<Option<String>> {
        if settings.provider == Provider::Gmail {
            return None;
        }
        Some(self.folders.as_ref()?.sent.clone())
    }

    /// Where a plain server's drafts live, as its store says: its
    /// `\Drafts`, or `Some(None)` on this computer. `None` on Gmail, and
    /// until its gesture session found out.
    fn drafts_folder(&self, settings: &AccountSettings) -> Option<Option<String>> {
        if settings.provider == Provider::Gmail {
            return None;
        }
        self.folders.as_ref()?.drafts.clone()
    }

    /// The servers' step is being tried.
    pub fn trying_servers(&self) -> bool {
        self.at == At::Servers && self.servers.trying
    }

    /// The accounts changed (after each setting, a hand edit, another
    /// window): gone, the sheet closes; else what is set apart is counted
    /// again under their settings.
    pub(super) fn accounts(&mut self, ctx: &Ctx<'_>) -> Effect {
        // Removing or erasing: its answer closes the sheet, or says why not.
        if self.asking {
            return Effect::None;
        }
        match self.rights(ctx.accounts).and_then(|r| r.settings.as_ref()) {
            None => Effect::Close(None),
            Some(settings) => {
                // Kept or reconnected elsewhere: its own sheet.
                match (self.at, settings.kept) {
                    (At::Settings | At::Remove { .. } | At::Servers, true) => self.at = At::Kept,
                    (At::Kept | At::Erase, false) => self.at = At::Settings,
                    _ => {}
                }
                let picked = self.keep_picked(settings);
                Effect::Many(vec![self.count(settings), picked])
            }
        }
    }

    /// The name typed, when it is one and not the account's.
    fn typed_name(&self, ctx: &Ctx<'_>) -> Option<String> {
        let name = self.name.trim();
        let rights = self.rights(ctx.accounts)?;
        (!name.is_empty() && name != rights.name).then(|| name.to_owned())
    }

    /// "Nom affiché" typed, when it is not the picked address's.
    fn typed_display_name(&self, settings: &AccountSettings) -> Option<String> {
        let name = self.display_name.trim();
        (name != addresses::name_of(settings, self.addresses.picked())).then(|| name.to_owned())
    }

    /// The signature typed, when it is not the picked address's.
    fn typed_signature(&self, settings: &AccountSettings) -> Option<String> {
        if self.sig_is_rich() {
            return None;
        }
        let text = self.signature.text();
        let typed = text.trim_end_matches('\n');
        (typed != addresses::signature_of(settings, self.addresses.picked()))
            .then(|| typed.to_owned())
    }

    /// The picked address's name and signature as typed and not yet sent:
    /// the account's own settings, or an alias's in the list.
    fn typed_fields(&self, settings: &AccountSettings) -> Vec<Setting> {
        if !self.picks_own(settings) {
            return self.typed_alias(settings).into_iter().collect();
        }
        let mut typed = Vec::new();
        if let Some(name) = self.typed_display_name(settings) {
            typed.push(Setting::DisplayName(name));
        }
        if let Some(text) = self.typed_signature(settings) {
            typed.push(Setting::Signature(text));
        }
        typed
    }

    /// What was typed and not yet sent, in the sheet's order.
    fn typed(&self, ctx: &Ctx<'_>) -> Vec<Setting> {
        let Some(settings) = self.rights(ctx.accounts).and_then(|r| r.settings.as_ref()) else {
            return Vec::new();
        };
        let mut typed = Vec::new();
        if let Some(name) = self.typed_name(ctx) {
            typed.push(Setting::Name(name));
        }
        typed.extend(self.typed_fields(settings));
        typed
    }

    /// The next of what was typed, or gone as `leave` says when all is
    /// taken.
    fn go_on(&mut self, leave: Leave, mut left: Vec<Setting>, ctx: &Ctx<'_>) -> Effect {
        if left.is_empty() {
            return self.left(leave, ctx);
        }
        let next = left.remove(0);
        self.leaving = Some((leave, left));
        self.ask(next)
    }

    fn ask(&self, setting: Setting) -> Effect {
        Effect::Ask(Ask::Setting(self.account.clone(), setting))
    }

    /// Leaving the sheet as `leave` says, what was typed taken first, one
    /// setting after the other.
    fn leave(&mut self, leave: Leave, ctx: &Ctx<'_>) -> Effect {
        if self.leaving.is_some() {
            return Effect::None;
        }
        let typed = if self.at == At::Settings {
            self.typed(ctx)
        } else {
            Vec::new()
        };
        self.go_on(leave, typed, ctx)
    }

    fn left(&mut self, leave: Leave, ctx: &Ctx<'_>) -> Effect {
        match leave {
            Leave::Close => Effect::Close(None),
            Leave::Stay => Effect::None,
            Leave::Write(address) => {
                match self.rights(ctx.accounts).and_then(|r| r.settings.as_ref()) {
                    Some(s) => self.verify_open(s, address),
                    None => Effect::None,
                }
            }
            Leave::SeeWhich => Effect::Show(self.account.clone(), Place::SetApart),
            Leave::Reconnect => {
                let settings = self.rights(ctx.accounts).and_then(|r| r.settings.as_ref());
                match settings {
                    // A kept copy of GNOME's account signs in again by
                    // itself, its token at hand; else the sheet asks.
                    Some(s) if s.kept && s.sign_in == SignInMethod::Goa => {
                        self.asking = true;
                        self.refusal = None;
                        Effect::Ask(Ask::Reconnect {
                            account: self.account.clone(),
                            app_password: None,
                        })
                    }
                    _ => Effect::Reconnect(self.account.clone(), None),
                }
            }
        }
    }

    /// Escape, a click outside: closed, the name typed taken.
    pub(super) fn close(&mut self, ctx: &Ctx<'_>) -> Effect {
        if self.asking {
            return Effect::None;
        }
        self.leave(Leave::Close, ctx)
    }

    pub(super) fn update(&mut self, msg: Msg, ctx: &Ctx<'_>) -> Effect {
        let Some(rights) = self.rights(ctx.accounts) else {
            return Effect::Close(None);
        };
        let Some(settings) = rights.settings.clone() else {
            return Effect::None;
        };
        let read = rights.agents_read;
        match msg {
            Msg::Name(name) => {
                self.name = name;
                Effect::None
            }
            Msg::SubmitName => match self.typed_name(ctx) {
                Some(name) => self.ask(Setting::Name(name)),
                None => Effect::None,
            },
            Msg::DisplayName(name) => {
                self.display_name = name;
                Effect::None
            }
            Msg::SubmitDisplayName if !self.picks_own(&settings) => {
                match self.typed_alias(&settings) {
                    Some(setting) => self.ask(setting),
                    None => Effect::None,
                }
            }
            Msg::SubmitDisplayName => match self.typed_display_name(&settings) {
                Some(name) => self.ask(Setting::DisplayName(name)),
                None => Effect::None,
            },
            Msg::PickAddress(_)
            | Msg::Propose(..)
            | Msg::DefaultFrom(_)
            | Msg::AddAddress
            | Msg::NewAddress(_)
            | Msg::KeepAddress
            | Msg::Verify(_) => self.addresses_update(msg, &settings, ctx),
            Msg::Signature(action) => {
                self.signature.perform(action);
                Effect::None
            }
            Msg::Sig(msg) => self.sig_update(msg, &settings),
            Msg::Colour(colour) if colour != settings.colour => self.ask(Setting::Colour(colour)),
            Msg::Presence(presence) if presence != settings.presence => {
                self.ask(Setting::Presence(presence))
            }
            Msg::Read(asked) if asked != read => self.ask(Setting::Read(asked)),
            Msg::Do(asked) if asked != rights.agents_do => self.ask(Setting::Do(asked)),
            Msg::Secrets(on) => self.ask(Setting::Secrets(on)),
            Msg::Confidential(on) => self.ask(Setting::Confidential(on)),
            Msg::Sender(typed) => {
                self.sender = typed;
                if self
                    .refusal
                    .as_ref()
                    .is_some_and(|(p, _)| *p == Under::Senders)
                {
                    self.refusal = None;
                }
                Effect::None
            }
            Msg::AddSender => {
                let sender = self.sender.trim();
                if sender.is_empty() {
                    return Effect::None;
                }
                let mut senders = settings.set_apart_senders.clone();
                if !senders.iter().any(|s| same_identity(s, sender)) {
                    senders.push(sender.to_owned());
                }
                self.ask(Setting::Senders(senders))
            }
            Msg::DropSender(sender) => {
                let senders = settings
                    .set_apart_senders
                    .iter()
                    .filter(|s| **s != sender)
                    .cloned()
                    .collect();
                self.ask(Setting::Senders(senders))
            }
            Msg::Part(part) if self.at == At::Settings => {
                self.part = part;
                Effect::None
            }
            Msg::SeeWhich => self.leave(Leave::SeeWhich, ctx),
            Msg::Agents(on) => Effect::Ask(Ask::Agents(on)),
            Msg::Appearance(appearance) => Effect::Ask(Ask::Appearance(appearance)),
            Msg::Reconnect if !self.asking => self.leave(Leave::Reconnect, ctx),
            Msg::Remove if self.at == At::Settings => {
                self.at = At::Remove { keep: true };
                self.refusal = None;
                Effect::None
            }
            Msg::Keep(keep) if matches!(self.at, At::Remove { .. }) && !self.asking => {
                self.at = At::Remove { keep };
                Effect::None
            }
            Msg::RemoveNow if !self.asking => match self.at {
                At::Remove { keep } => {
                    self.asking = true;
                    self.held = Some(Box::new(rights.clone()));
                    self.refusal = None;
                    Effect::Ask(Ask::Remove {
                        account: self.account.clone(),
                        keep,
                    })
                }
                _ => Effect::None,
            },
            Msg::Erase if self.at == At::Kept && !self.asking => {
                self.at = At::Erase;
                self.refusal = None;
                Effect::None
            }
            Msg::EraseNow if self.at == At::Erase && !self.asking => {
                self.asking = true;
                self.held = Some(Box::new(rights.clone()));
                self.refusal = None;
                Effect::Ask(Ask::Erase(self.account.clone()))
            }
            Msg::EditServers if self.at == At::Settings && settings.provider != Provider::Gmail => {
                self.at = At::Servers;
                self.refusal = None;
                self.servers = Servers {
                    imap: settings.server.clone().unwrap_or_default(),
                    smtp: settings.smtp.clone(),
                    user: match settings.user.as_str() {
                        "" => settings.address.clone(),
                        user => user.to_owned(),
                    },
                    trying: false,
                };
                Effect::None
            }
            Msg::Imap(imap) if self.at == At::Servers => {
                self.servers.imap = imap;
                Effect::None
            }
            Msg::Smtp(smtp) if self.at == At::Servers => {
                self.servers.smtp = smtp;
                Effect::None
            }
            Msg::User(user) if self.at == At::Servers => {
                self.servers.user = user;
                Effect::None
            }
            Msg::KeepServers if self.at == At::Servers && !self.servers.trying => {
                self.servers.trying = true;
                self.refusal = None;
                let smtp = self.servers.smtp.trim().to_owned();
                // Its TLS as kept while it is the same server.
                let smtp_tls = (smtp == settings.smtp).then_some(settings.smtp_tls);
                self.ask(Setting::Servers {
                    imap: self.servers.imap.trim().to_owned(),
                    smtp,
                    smtp_tls,
                    user: self.servers.user.trim().to_owned(),
                })
            }
            Msg::Back if !self.asking && !self.trying_servers() => {
                self.at = match self.at {
                    At::Erase | At::Kept => At::Kept,
                    At::Remove { .. } | At::Settings | At::Servers | At::Gmail | At::Html => {
                        At::Settings
                    }
                };
                self.refusal = None;
                Effect::None
            }
            Msg::Done if !self.asking => self.leave(Leave::Close, ctx),
            _ => Effect::None,
        }
    }

    pub(super) fn answered(&mut self, answer: Answer, ctx: &Ctx<'_>) -> Effect {
        let answer = match self.sig_answered(answer, ctx.lang) {
            Ok(effect) => return effect,
            Err(answer) => *answer,
        };
        let lang = ctx.lang;
        let said = |problem: &Problem| crate::words::refusal(lang, problem).to_owned();
        match answer {
            Answer::Status(Ok(status)) => {
                self.size = status
                    .accounts
                    .iter()
                    .find(|a| a.id == self.account)
                    .map(|a| (a.messages, a.size));
                Effect::None
            }
            Answer::Status(Err(problem)) => {
                tracing::warn!(code = %problem.code, "the accounts' sizes");
                Effect::None
            }
            // Counted under the settings the window has now: an older
            // count, come late, is not theirs.
            Answer::Counted(account, apart, counts) if account == self.account => {
                let now = self
                    .rights(ctx.accounts)
                    .and_then(|r| r.settings.as_ref())
                    .map(apart_of);
                if now.as_ref() == Some(&apart) {
                    self.counts = counts;
                }
                Effect::None
            }
            Answer::Folders(account, found) if account == self.account => {
                self.folders = Some(found);
                Effect::None
            }
            Answer::FoundAliases(account, found) if account == self.account => {
                self.found_aliases(found);
                Effect::None
            }
            Answer::Setting(setting, Ok(now)) => {
                if self
                    .refusal
                    .as_ref()
                    .is_some_and(|(p, _)| *p != Under::Step)
                {
                    self.refusal = None;
                }
                let mut effects = Vec::new();
                match &setting {
                    Setting::Name(_) | Setting::DisplayName(_) | Setting::Signature(_) => {
                        // As kept: trimmed, the separator left out.
                        match (&setting, now.as_ref().and_then(|r| r.settings.as_ref())) {
                            (Setting::Name(_), _) => {
                                if let Some(rights) = &now {
                                    self.name = rights.name.clone();
                                }
                            }
                            // Another address picked meanwhile: its own
                            // fields stay.
                            (Setting::DisplayName(_), Some(kept)) if self.picks_own(kept) => {
                                self.display_name = kept.display_name.clone();
                            }
                            (Setting::Signature(_), Some(kept)) if self.picks_own(kept) => {
                                self.signature = text_editor::Content::with_text(&kept.signature);
                            }
                            _ => {}
                        }
                        if let Some((leave, left)) = self.leaving.take() {
                            effects.push(self.go_on(leave, left, ctx));
                        }
                    }
                    Setting::Addresses(_) => {
                        let kept = now.as_ref().and_then(|r| r.settings.as_ref());
                        match self.leaving.take() {
                            Some((leave, left)) => effects.push(self.go_on(leave, left, ctx)),
                            None => effects.push(self.addresses_kept(kept, ctx)),
                        }
                    }
                    Setting::Senders(_) => self.sender.clear(),
                    Setting::Servers { .. } => {
                        // Tried and kept: back to the settings, said.
                        self.servers.trying = false;
                        self.at = At::Settings;
                        effects.push(Effect::Told(
                            words::SERVERS_KEPT.get(lang).to_owned(),
                            words::SERVERS_KEPT_LINE.get(lang).to_owned(),
                        ));
                    }
                    _ => {}
                }
                // Counted again when the accounts are told, as they now are.
                Effect::Many(effects)
            }
            Answer::Setting(setting, Err(problem)) => {
                self.leaving = None;
                let under = match &setting {
                    Setting::Name(_) | Setting::Colour(_) | Setting::Presence(_) => Under::Account,
                    Setting::DisplayName(_) | Setting::Signature(_) => Under::Writing,
                    Setting::Read(_) => Under::Read,
                    Setting::Do(_) => Under::Do,
                    Setting::Secrets(_) | Setting::Confidential(_) => Under::Apart,
                    Setting::Senders(_) => Under::Senders,
                    Setting::Servers { .. } => Under::Servers,
                    Setting::Addresses(_) => {
                        self.addresses_refused();
                        Under::Addresses
                    }
                };
                let words = match &setting {
                    // In the servers' own words, each named.
                    Setting::Servers { imap, smtp, .. } => {
                        self.servers.trying = false;
                        let address = self
                            .rights(ctx.accounts)
                            .and_then(|r| r.settings.as_ref())
                            .map(|s| s.address.clone())
                            .unwrap_or_default();
                        refused(
                            lang,
                            &problem,
                            Signing {
                                address: &address,
                                server: Some(imap),
                                smtp: Some(smtp),
                                gmail: false,
                            },
                        )
                    }
                    _ => said(&problem),
                };
                // Said where it was asked: a name typed in a part and
                // refused as the sheet closes from another shows its own.
                if let Some(holds) = under.part() {
                    self.part = holds;
                }
                self.refusal = Some((under, words));
                Effect::None
            }
            Answer::Agents(Ok(_)) | Answer::Appearance(Ok(_)) => {
                if self
                    .refusal
                    .as_ref()
                    .is_some_and(|(p, _)| *p == Under::AllAccounts)
                {
                    self.refusal = None;
                }
                Effect::None
            }
            Answer::Agents(Err(problem)) | Answer::Appearance(Err(problem)) => {
                self.refusal = Some((Under::AllAccounts, said(&problem)));
                Effect::None
            }
            Answer::Removed(keep, Ok(_)) => {
                self.asking = false;
                // Another account shown, one that connects: a kept copy
                // stays shown when there is none.
                let next = sidebar::in_order(ctx.accounts)
                    .into_iter()
                    .find(|a| a.id != self.account && sidebar::group_of(a) != sidebar::Group::Kept)
                    .map(|a| a.id.clone());
                match (next, keep) {
                    (Some(next), _) => Effect::Close(Some(next)),
                    (None, true) => Effect::Close(Some(self.account.clone())),
                    (None, false) => Effect::Close(None),
                }
            }
            Answer::Erased(Ok(_)) => {
                self.asking = false;
                Effect::Close(None)
            }
            Answer::Removed(_, Err(problem)) | Answer::Erased(Err(problem)) => {
                self.asking = false;
                self.refusal = Some((Under::Step, said(&problem)));
                Effect::None
            }
            // A kept copy of GNOME's account, signed in again.
            Answer::Reconnected(Ok(_)) => {
                self.asking = false;
                Effect::Close(Some(self.account.clone()))
            }
            // Refused: the sheet that signs it in says why, and how.
            Answer::Reconnected(Err(problem)) => {
                self.asking = false;
                let reason = Reason::from_code(&problem.code);
                match reason {
                    Some(reason) => Effect::Reconnect(self.account.clone(), Some(reason)),
                    None => {
                        self.refusal = Some((Under::Step, said(&problem)));
                        Effect::None
                    }
                }
            }
            _ => Effect::None,
        }
    }
}

/// A settings sheet's gesture, as the window's message.
fn on(msg: Msg) -> Message {
    Message::Sheet(SheetMsg::Settings(msg))
}

/// "Apparence": each choice, its words.
const APPEARANCES: [(Appearance, Text); 3] = [
    (Appearance::Desktop, words::AS_DESKTOP),
    (Appearance::Light, words::LIGHT),
    (Appearance::Dark, words::DARK),
];

/// What agents may read of an account: each choice, its words.
const READS: [(AgentsRead, Text, Text); 3] = [
    (AgentsRead::All, words::READ_ALL, words::READ_ALL_LINE),
    (
        AgentsRead::AllButSetApart,
        words::READ_MOST,
        words::READ_MOST_LINE,
    ),
    (
        AgentsRead::Nothing,
        words::READ_NOTHING,
        words::READ_NOTHING_LINE,
    ),
];

/// What agents may do of an account: each choice, its words, ordered as
/// the rights are (writing.md, section 7: drafts between the two).
const DOES: [(AgentsDo, Text, Text); 3] = [
    (AgentsDo::Read, words::DO_READ, words::DO_READ_LINE),
    (AgentsDo::Drafts, words::DO_DRAFTS, words::DO_DRAFTS_LINE),
    (AgentsDo::Tidy, words::DO_TIDY, words::DO_TIDY_LINE),
];

/// How the account signs in: an app password where the provider asks for
/// one (Gmail, Fastmail, iCloud), else a password.
fn sign_in_words(settings: &AccountSettings, gmail: bool) -> Text {
    let imap = settings.server.as_deref().unwrap_or_default();
    let app_password = gmail || AppPasswords::of(imap, &settings.address).is_some();
    match (settings.sign_in, app_password) {
        (SignInMethod::Goa, _) => words::BY_GOA,
        (SignInMethod::AppPassword, true) => words::BY_APP_PASSWORD,
        (SignInMethod::AppPassword, false) => words::BY_PASSWORD,
    }
}

/// "Sur Gmail", or on the server.
fn on_server_key(gmail: bool) -> Text {
    if gmail { add::ON_GMAIL } else { add::ON_SERVER }
}

/// What leaves this computer with the account: it, and its password
/// (GNOME keeps its own).
fn leaves(lang: Lang, settings: &AccountSettings, gmail: bool) -> String {
    let leaves = match (settings.sign_in, gmail) {
        (SignInMethod::Goa, _) => words::STAYS_IN_GNOME,
        (SignInMethod::AppPassword, true) => words::APP_PASSWORD_LEAVES,
        (SignInMethod::AppPassword, false) => words::PASSWORD_LEAVES,
    };
    format!(
        "{} {}",
        words::no_longer(lang, &settings.address),
        leaves.get(lang)
    )
}

/// "Effacer la copie"'s line, the copy `size` big.
fn erase_line(lang: Lang, gmail: bool, size: &str) -> String {
    if gmail {
        words::erase_line_gmail(lang, size)
    } else {
        words::erase_line_server(lang, size)
    }
}

/// What a kept copy is, `size` big.
fn kept_said(lang: Lang, settings: &AccountSettings, gmail: bool, size: &str) -> String {
    let address = settings.address.as_str();
    if gmail {
        words::kept_gmail(lang, words::KeptGmail { address, size })
    } else {
        words::kept_server(lang, words::KeptServer { address, size })
    }
}

/// "Dans Travail, 4 conversations ne sont pas pour les agents", and the
/// whole sentence with its reasons.
fn apart_said(lang: Lang, name: &str, counts: &ApartCounts) -> (String, String) {
    let n = counts.conversations;
    let head = words::apart_count(
        lang,
        words::ApartCount {
            n,
            count: number::grouped(lang, n),
            name,
        },
    );
    let reasons = by_reason(lang, counts);
    let said = if reasons.is_empty() {
        words::apart_alone(lang, &head)
    } else {
        words::apart_why(
            lang,
            words::ApartWhy {
                counted: &head,
                reasons: &reasons.join(", "),
            },
        )
    };
    (head, said)
}

/// The counts by reason, in the mockup's order; none of those at 0.
fn by_reason(lang: Lang, counts: &ApartCounts) -> Vec<String> {
    let count = |n: u64| number::grouped(lang, n);
    let mut said = Vec::new();
    if counts.secret > 0 {
        let n = counts.secret;
        said.push(words::apart_secret(
            lang,
            words::ApartSecret { n, count: count(n) },
        ));
    }
    if counts.confidential > 0 {
        let n = counts.confidential;
        said.push(words::apart_confidential(
            lang,
            words::ApartConfidential { n, count: count(n) },
        ));
    }
    if counts.sender > 0 {
        let n = counts.sender;
        said.push(words::apart_sender(lang, count(n)));
    }
    if counts.by_hand > 0 {
        let n = counts.by_hand;
        said.push(words::apart_by_hand(
            lang,
            words::ApartByHand { n, count: count(n) },
        ));
    }
    if counts.unsure > 0 {
        let n = counts.unsure;
        said.push(words::apart_unsure(
            lang,
            words::ApartUnsure { n, count: count(n) },
        ));
    }
    if counts.unchecked > 0 {
        let n = counts.unchecked;
        said.push(words::apart_unchecked(
            lang,
            words::ApartUnchecked { n, count: count(n) },
        ));
    }
    said
}
