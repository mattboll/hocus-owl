//! "Régler <compte>" (window-reading.md, section 9; S32, S33): the
//! account's connection, its name, colour and presence; what agents may
//! read of it, what is set apart and how much; the agents' switch, in
//! every account; removing it, its copy kept or erased, in a second step.
//! A kept copy's own sheet reconnects the account or erases the copy, in
//! a second step too.
//!
//! Each gesture is a request: the daemon writes the configuration, applies
//! it and tells every window the accounts as they now are. The sheet draws
//! the window's accounts, so it shows the daemon's value, never its own
//! guess; it keeps only what is typed and not yet sent, and the counts it
//! reads from the store.

use iced::widget::{Space, column, rich_text, row, span};
use iced::{Alignment, Element, Font, Length};
use owl_config::{Colour, Presence, Provider, SignInMethod};
use owl_link::{AccountRights, AccountSettings, Problem};
use owl_store::ApartCounts;
use owl_types::{AccountId, AgentsRead, Reason, same_identity};
use owl_words::{Lang, account as account_words, add, number, settings as words, sheet, state};

use super::{
    Answer, Around, Ask, Ctx, Effect, Msg as SheetMsg, Seen, Setting, button_described,
    field_described, ids, note_described,
};
use crate::a11y::{Acts, Node, Role, join};
use crate::app::{Message, apart_of};
use crate::fonts;
use crate::list::Place;
use crate::sidebar;
use crate::states::AccountState;
use crate::ui::{self, Icon, facts::Tone, note::Kind, sheet::Sheet, strip};

/// The user's gestures on the settings sheet.
#[derive(Debug, Clone)]
pub enum Msg {
    Name(String),
    /// Enter in the name's field.
    SubmitName,
    Colour(Colour),
    Presence(Presence),
    Read(AgentsRead),
    Secrets(bool),
    Confidential(bool),
    /// The sender being typed.
    Sender(String),
    /// "Ajouter", or Enter in its field.
    AddSender,
    /// ✕ on a sender.
    DropSender(String),
    /// "Voir lesquelles": the account's "Pas pour les agents".
    SeeWhich,
    /// "Tout couper" (false), "Rebrancher" (true).
    Agents(bool),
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
    /// "Retirer <compte> de hocus-owl ?"
    Remove { keep: bool },
    /// A kept copy's settings.
    Kept,
    /// "Effacer la copie de <compte> ?"
    Erase,
}

/// Where a refusal is said: under what was asked.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum Part {
    /// Its name, colour or presence.
    Account,
    Read,
    Apart,
    Senders,
    Switch,
    /// Removing, erasing, reconnecting a kept copy.
    Step,
}

/// What the sheet does once the name typed is taken.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum Leave {
    Close,
    SeeWhich,
    Reconnect,
}

pub struct Settings {
    account: AccountId,
    at: At,
    /// The name as typed, sent at Enter or on leaving.
    name: String,
    /// A sender being typed.
    sender: String,
    /// Messages and bytes on disk, as the daemon counts them.
    size: Option<(u64, u64)>,
    /// What is set apart, by reason, under the account's settings.
    counts: Option<ApartCounts>,
    /// Leaving once the name is taken.
    leaving: Option<Leave>,
    /// Removing, erasing or reconnecting asked: its answer awaited.
    asking: bool,
    /// The account as it was when its removal or erasing was asked: the
    /// daemon tells it gone before its folder is, and the sheet waits for
    /// its answer, a refusal included.
    held: Option<Box<AccountRights>>,
    refusal: Option<(Part, String)>,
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
            name: rights.name.clone(),
            sender: String::new(),
            size: None,
            counts: None,
            leaving: None,
            asking: false,
            held: None,
            refusal: None,
        };
        let effect = Effect::Many(vec![Effect::Ask(Ask::Status), sheet.count(settings)]);
        Some((sheet, effect))
    }

    pub fn at(&self) -> At {
        self.at
    }

    pub fn account(&self) -> &AccountId {
        &self.account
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

    /// What is set apart under `settings`, read again: only an open
    /// account's, whose agents may read it.
    fn count(&self, settings: &AccountSettings) -> Effect {
        if settings.kept {
            return Effect::None;
        }
        Effect::Count(self.account.clone(), apart_of(settings))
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
                    (At::Settings | At::Remove { .. }, true) => self.at = At::Kept,
                    (At::Kept | At::Erase, false) => self.at = At::Settings,
                    _ => {}
                }
                self.count(settings)
            }
        }
    }

    /// The name typed, when it is one and not the account's.
    fn typed_name(&self, ctx: &Ctx<'_>) -> Option<String> {
        let name = self.name.trim();
        let rights = self.rights(ctx.accounts)?;
        (!name.is_empty() && name != rights.name).then(|| name.to_owned())
    }

    fn ask(&self, setting: Setting) -> Effect {
        Effect::Ask(Ask::Setting(self.account.clone(), setting))
    }

    /// Leaving the sheet as `leave` says, the name typed taken first.
    fn leave(&mut self, leave: Leave, ctx: &Ctx<'_>) -> Effect {
        if self.leaving.is_some() {
            return Effect::None;
        }
        match self.typed_name(ctx) {
            Some(name) if self.at == At::Settings => {
                self.leaving = Some(leave);
                self.ask(Setting::Name(name))
            }
            _ => self.left(leave, ctx),
        }
    }

    fn left(&mut self, leave: Leave, ctx: &Ctx<'_>) -> Effect {
        match leave {
            Leave::Close => Effect::Close(None),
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
            Msg::Colour(colour) if colour != settings.colour => self.ask(Setting::Colour(colour)),
            Msg::Presence(presence) if presence != settings.presence => {
                self.ask(Setting::Presence(presence))
            }
            Msg::Read(asked) if asked != read => self.ask(Setting::Read(asked)),
            Msg::Secrets(on) => self.ask(Setting::Secrets(on)),
            Msg::Confidential(on) => self.ask(Setting::Confidential(on)),
            Msg::Sender(typed) => {
                self.sender = typed;
                if self
                    .refusal
                    .as_ref()
                    .is_some_and(|(p, _)| *p == Part::Senders)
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
            Msg::SeeWhich => self.leave(Leave::SeeWhich, ctx),
            Msg::Agents(on) => Effect::Ask(Ask::Agents(on)),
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
            Msg::Back if !self.asking => {
                self.at = match self.at {
                    At::Erase | At::Kept => At::Kept,
                    At::Remove { .. } | At::Settings => At::Settings,
                };
                self.refusal = None;
                Effect::None
            }
            Msg::Done if !self.asking => self.leave(Leave::Close, ctx),
            _ => Effect::None,
        }
    }

    pub(super) fn answered(&mut self, answer: Answer, ctx: &Ctx<'_>) -> Effect {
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
            Answer::Setting(setting, Ok(now)) => {
                if self.refusal.as_ref().is_some_and(|(p, _)| *p != Part::Step) {
                    self.refusal = None;
                }
                let mut effects = Vec::new();
                match &setting {
                    Setting::Name(_) => {
                        if let Some(rights) = &now {
                            self.name = rights.name.clone();
                        }
                        if let Some(leave) = self.leaving.take() {
                            effects.push(self.left(leave, ctx));
                        }
                    }
                    Setting::Senders(_) => self.sender.clear(),
                    _ => {}
                }
                // Counted again when the accounts are told, as they now are.
                Effect::Many(effects)
            }
            Answer::Setting(setting, Err(problem)) => {
                self.leaving = None;
                let part = match setting {
                    Setting::Name(_) | Setting::Colour(_) | Setting::Presence(_) => Part::Account,
                    Setting::Read(_) => Part::Read,
                    Setting::Secrets(_) | Setting::Confidential(_) => Part::Apart,
                    Setting::Senders(_) => Part::Senders,
                };
                self.refusal = Some((part, said(&problem)));
                Effect::None
            }
            Answer::Agents(_, Ok(_)) => {
                if self
                    .refusal
                    .as_ref()
                    .is_some_and(|(p, _)| *p == Part::Switch)
                {
                    self.refusal = None;
                }
                Effect::None
            }
            Answer::Agents(_, Err(problem)) => {
                self.refusal = Some((Part::Switch, said(&problem)));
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
                self.refusal = Some((Part::Step, said(&problem)));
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
                let reason = Reason::ALL.into_iter().find(|r| r.as_str() == problem.code);
                match reason {
                    Some(reason) => Effect::Reconnect(self.account.clone(), Some(reason)),
                    None => {
                        self.refusal = Some((Part::Step, said(&problem)));
                        Effect::None
                    }
                }
            }
            _ => Effect::None,
        }
    }

    /// The sheet, while its account is there.
    pub(super) fn view<'a>(&'a self, see: &Seen<'a>) -> Option<Sheet<'a, Message>> {
        let rights = self.rights(see.around.accounts).or(self.held.as_deref())?;
        let settings = rights.settings.as_ref()?;
        let looks = Looks {
            look: see.look(&settings.colour),
            lang: see.lang,
            name: rights.name.as_str(),
            gmail: settings.provider == Provider::Gmail,
            size: self
                .size
                .map(|(_, bytes)| number::size(see.lang, bytes))
                .unwrap_or_else(|| "…".to_owned()),
        };
        Some(match self.at {
            At::Settings => self.settings(see, &looks, rights, settings),
            At::Remove { keep } => self.removing(&looks, settings, keep),
            At::Kept => self.kept(&looks, settings),
            At::Erase => self.erasing(&looks),
        })
    }

    fn refused<'a>(&self, looks: &Looks<'_>, part: Part) -> Option<Element<'a, Message>> {
        let (at, words) = self.refusal.as_ref()?;
        (*at == part).then(|| ui::note(looks.look, Kind::Refused, words.clone()).into())
    }

    fn settings<'a>(
        &'a self,
        see: &Seen<'a>,
        looks: &Looks<'_>,
        rights: &'a AccountRights,
        settings: &'a AccountSettings,
    ) -> Sheet<'a, Message> {
        let (look, lang) = (looks.look, looks.lang);
        let on = |m: Msg| Message::Sheet(SheetMsg::Settings(m));
        let mut s = ui::sheet(look, words::title(lang, looks.name))
            .push(self.connection(see, looks, rights, settings))
            .push(
                ui::field(look, account_words::NAME.get(lang), &self.name)
                    .id(ids::account_name())
                    .on_input(move |n| on(Msg::Name(n)))
                    .on_submit(on(Msg::SubmitName)),
            )
            .push(super::colours(look, lang, &settings.colour, move |c| {
                on(Msg::Colour(c))
            }))
            .push(super::presences(look, lang, settings.presence, move |p| {
                on(Msg::Presence(p))
            }));
        s = s.push_maybe(self.refused(looks, Part::Account));
        let reads = [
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
        ]
        .into_iter()
        .map(|(read, title, line)| {
            ui::choice(look, title.get(lang), rights.agents_read == read)
                .line(line.get(lang))
                .on_press(on(Msg::Read(read)))
                .into()
        });
        s = s.push(ui::choices(
            look,
            words::agents_read(lang, looks.name),
            reads,
        ));
        s = s.push_maybe(self.refused(looks, Part::Read));
        if rights.agents_read == AgentsRead::AllButSetApart {
            s = self.set_apart(s, looks, settings);
        }
        let on_switch = see.around.agents_on;
        let switch = if on_switch {
            ui::strip(look, strip::Tone::Plain, words::AGENTS_ON.get(lang))
                .action(ui::button(look, words::CUT_ALL.get(lang)).on_press(on(Msg::Agents(false))))
        } else {
            ui::strip(look, strip::Tone::Cut, words::AGENTS_CUT.get(lang)).action(
                ui::button(look, words::PLUG_BACK.get(lang))
                    .primary()
                    .on_press(on(Msg::Agents(true))),
            )
        };
        s = s.push(switch);
        s = s.push_maybe(self.refused(looks, Part::Switch));
        s.push(
            ui::strip(look, strip::Tone::Danger, words::remove(lang, looks.name))
                .action(ui::button(look, words::REMOVE_BUTTON.get(lang)).on_press(on(Msg::Remove))),
        )
        .action(
            ui::button(look, sheet::CLOSE.get(lang))
                .primary()
                .on_press(on(Msg::Done)),
        )
    }

    /// The connection: the address, its state, how it signs in, its
    /// size; "Se reconnecter".
    fn connection<'a>(
        &self,
        see: &Seen<'a>,
        looks: &Looks<'_>,
        rights: &'a AccountRights,
        settings: &'a AccountSettings,
    ) -> Element<'a, Message> {
        let (look, lang) = (looks.look, looks.lang);
        let t = look.t;
        let mut top = row![
            ui::text(settings.address.clone())
                .size(13.0)
                .font(fonts::MANROPE_BOLD)
                .color(t.text)
        ]
        .spacing(8)
        .align_y(Alignment::Center);
        if let Some(sync) = see.around.states.get(&rights.id) {
            let (dot, words) =
                AccountState::of(sync, &see.around.clock).pill(&sidebar::said(lang, rights));
            top = top.push(ui::pill(look, dot, words));
        }
        top = top.push(Space::new().width(Length::Fill)).push(
            ui::link(look, state::action::SIGN_IN_AGAIN.get(lang))
                .on_press(Message::Sheet(SheetMsg::Settings(Msg::Reconnect))),
        );
        let by = match (settings.sign_in, looks.gmail) {
            (SignInMethod::Goa, _) => words::BY_GOA,
            (SignInMethod::AppPassword, true) => words::BY_APP_PASSWORD,
            (SignInMethod::AppPassword, false) => words::BY_PASSWORD,
        };
        let mut line = by.get(lang).to_owned();
        if let Some((messages, bytes)) = self.size {
            line.push_str(" · ");
            line.push_str(&add::mails_size(
                lang,
                add::MailsSize {
                    n: messages,
                    count: number::grouped(lang, messages),
                    size: number::size(lang, bytes),
                },
            ));
        }
        column![
            top,
            ui::text(line)
                .size(13.0)
                .font(fonts::MANROPE)
                .color(t.text2)
        ]
        .spacing(4)
        .into()
    }

    /// With "Tout, sauf ce qui est mis à part": the two checks, the
    /// senders, the count by reason and "Voir lesquelles".
    fn set_apart<'a>(
        &'a self,
        mut s: Sheet<'a, Message>,
        looks: &Looks<'_>,
        settings: &'a AccountSettings,
    ) -> Sheet<'a, Message> {
        let (look, lang) = (looks.look, looks.lang);
        let on = |m: Msg| Message::Sheet(SheetMsg::Settings(m));
        let checks = [
            ui::choice(look, words::SECRETS.get(lang), settings.set_apart_secrets)
                .line(words::SECRETS_LINE.get(lang))
                .on_press(on(Msg::Secrets(!settings.set_apart_secrets)))
                .into(),
            ui::choice(
                look,
                words::CONFIDENTIAL.get(lang),
                settings.set_apart_confidential,
            )
            .line(words::CONFIDENTIAL_LINE.get(lang))
            .on_press(on(Msg::Confidential(!settings.set_apart_confidential)))
            .into(),
        ];
        s = s.push(ui::choices(look, words::SET_APART.get(lang), checks));
        s = s.push_maybe(self.refused(looks, Part::Apart));
        let mut senders = row![].spacing(6).align_y(Alignment::Center).extend(
            settings.set_apart_senders.iter().map(|sender| {
                ui::chip::removable(look, sender.clone(), on(Msg::DropSender(sender.clone())))
            }),
        );
        senders = senders
            .push(
                iced::widget::container(
                    ui::field(look, "", &self.sender)
                        .bare()
                        .id(ids::sender())
                        .placeholder(words::SENDER_PLACEHOLDER.get(lang))
                        .on_input(move |s| on(Msg::Sender(s)))
                        .on_submit(on(Msg::AddSender)),
                )
                .width(240),
            )
            .push({
                let mut add = ui::button(look, words::ADD_SENDER.get(lang)).small();
                if !self.sender.trim().is_empty() {
                    add = add.on_press(on(Msg::AddSender));
                }
                add
            });
        s = s.push(
            column![
                ui::text(words::SENDERS.get(lang))
                    .size(12.5)
                    .font(fonts::MANROPE_BOLD)
                    .color(look.t.dim),
                senders.wrap().vertical_spacing(6),
            ]
            .spacing(6),
        );
        s = s.push_maybe(self.refused(looks, Part::Senders));
        if let Some(counts) = &self.counts {
            s = s.push(counted(looks, counts));
        }
        s
    }

    fn removing<'a>(
        &self,
        looks: &Looks<'_>,
        settings: &'a AccountSettings,
        keep: bool,
    ) -> Sheet<'a, Message> {
        let (look, lang) = (looks.look, looks.lang);
        let on = |m: Msg| Message::Sheet(SheetMsg::Settings(m));
        let leaves = match (settings.sign_in, looks.gmail) {
            (SignInMethod::Goa, _) => words::STAYS_IN_GNOME,
            (SignInMethod::AppPassword, true) => words::APP_PASSWORD_LEAVES,
            (SignInMethod::AppPassword, false) => words::PASSWORD_LEAVES,
        };
        let here = format!(
            "{} {}",
            words::no_longer(lang, &settings.address),
            leaves.get(lang)
        );
        let erase_line = if looks.gmail {
            words::erase_line_gmail(lang, &looks.size)
        } else {
            words::erase_line_server(lang, &looks.size)
        };
        let copies = [
            ui::choice(look, words::KEEP.get(lang), keep)
                .line(words::KEEP_LINE.get(lang))
                .on_press(on(Msg::Keep(true)))
                .into(),
            ui::choice(look, words::ERASE.get(lang), !keep)
                .line(erase_line)
                .on_press(on(Msg::Keep(false)))
                .into(),
        ];
        let mut s = ui::sheet(look, words::remove_title(lang, looks.name))
            .push(ui::facts(
                look,
                [
                    looks.on_server(),
                    ui::fact(look, words::THIS_COMPUTER.get(lang), here),
                ],
            ))
            .push(ui::choices(
                look,
                words::its_copy(
                    lang,
                    words::ItsCopy {
                        name: looks.name,
                        size: &looks.size,
                    },
                ),
                copies,
            ));
        s = s.push_maybe(self.refused(looks, Part::Step));
        let mut go = ui::button(look, words::remove_go(lang, looks.name)).danger();
        if !self.asking {
            go = go.on_press(on(Msg::RemoveNow));
        }
        s.action(ui::button(look, sheet::CANCEL.get(lang)).on_press(on(Msg::Back)))
            .action(go)
    }

    fn kept<'a>(&self, looks: &Looks<'_>, settings: &'a AccountSettings) -> Sheet<'a, Message> {
        let (look, lang) = (looks.look, looks.lang);
        let on = |m: Msg| Message::Sheet(SheetMsg::Settings(m));
        let mut s = ui::sheet(look, words::kept_title(lang, looks.name));
        if self.size.is_some() {
            let (address, size) = (settings.address.as_str(), looks.size.as_str());
            s = s.push(ui::paragraph(
                look,
                if looks.gmail {
                    words::kept_gmail(lang, words::KeptGmail { address, size })
                } else {
                    words::kept_server(lang, words::KeptServer { address, size })
                },
            ));
        }
        s = s.push_maybe(self.refused(looks, Part::Step));
        let mut reconnect = ui::button(look, words::RECONNECT.get(lang));
        let mut erase = ui::button(look, words::ERASE_COPY.get(lang)).danger();
        if !self.asking {
            reconnect = reconnect.on_press(on(Msg::Reconnect));
            erase = erase.on_press(on(Msg::Erase));
        }
        s.action(reconnect).action(erase).action(
            ui::button(look, sheet::CLOSE.get(lang))
                .primary()
                .on_press(on(Msg::Done)),
        )
    }

    fn erasing<'a>(&self, looks: &Looks<'_>) -> Sheet<'a, Message> {
        let (look, lang) = (looks.look, looks.lang);
        let on = |m: Msg| Message::Sheet(SheetMsg::Settings(m));
        let mut s = ui::sheet(look, words::erase_title(lang, looks.name)).push(ui::facts(
            look,
            [
                looks.on_server(),
                ui::fact(
                    look,
                    words::THIS_COMPUTER.get(lang),
                    words::erased_here(lang, &looks.size),
                ),
            ],
        ));
        s = s.push_maybe(self.refused(looks, Part::Step));
        let mut go = ui::button(look, words::ERASE_COPY.get(lang)).danger();
        if !self.asking {
            go = go.on_press(on(Msg::EraseNow));
        }
        s.action(ui::button(look, sheet::CANCEL.get(lang)).on_press(on(Msg::Back)))
            .action(go)
    }
}

impl Settings {
    /// The sheet for screen readers, as [`Settings::view`] draws it, step
    /// by step: a modal dialog of its controls.
    pub(super) fn accessible(&self, around: Around<'_>, acts: &mut Acts<Message>) -> Option<Node> {
        let rights = self.rights(around.accounts).or(self.held.as_deref())?;
        let settings = rights.settings.as_ref()?;
        let lang = around.lang;
        let name = rights.name.as_str();
        let gmail = settings.provider == Provider::Gmail;
        let size = self
            .size
            .map(|(_, bytes)| number::size(lang, bytes))
            .unwrap_or_else(|| "…".to_owned());
        let on = |m: Msg| Message::Sheet(SheetMsg::Settings(m));
        let can = |m: Msg| (!self.asking).then(|| on(m));
        let refused = |part: Part| {
            let (at, words) = self.refusal.as_ref()?;
            (*at == part).then(|| note_described("settings:refusal", words.clone()))
        };
        let on_server = join(&[
            if gmail { add::ON_GMAIL } else { add::ON_SERVER }.get(lang),
            words::NOTHING_DELETED.get(lang),
        ]);
        let mut d;
        match self.at {
            At::Settings => {
                d = Node::new("settings", Role::Dialog, words::title(lang, name));
                let state = around.states.get(&rights.id).map(|sync| {
                    AccountState::of(sync, &around.clock)
                        .pill(&sidebar::said(lang, rights))
                        .1
                });
                let by = match (settings.sign_in, gmail) {
                    (SignInMethod::Goa, _) => words::BY_GOA,
                    (SignInMethod::AppPassword, true) => words::BY_APP_PASSWORD,
                    (SignInMethod::AppPassword, false) => words::BY_PASSWORD,
                };
                d = d
                    .child(Node::new(
                        "settings:connection",
                        Role::Label,
                        join(&[
                            &settings.address,
                            state.as_deref().unwrap_or_default(),
                            by.get(lang),
                        ]),
                    ))
                    .child(button_described(
                        acts,
                        "settings:reconnect",
                        state::action::SIGN_IN_AGAIN.get(lang),
                        Some(on(Msg::Reconnect)),
                    ))
                    .child(field_described(
                        "settings:name",
                        account_words::NAME.get(lang),
                        &self.name,
                        false,
                    ))
                    .child(super::colours_described(
                        lang,
                        "settings",
                        &settings.colour,
                        |c| on(Msg::Colour(c)),
                        acts,
                    ))
                    .child(super::presences_described(
                        lang,
                        "settings",
                        settings.presence,
                        |p| on(Msg::Presence(p)),
                        acts,
                    ));
                if let Some(note) = refused(Part::Account) {
                    d = d.child(note);
                }
                let mut reads = Node::new(
                    "settings:read",
                    Role::RadioGroup,
                    words::agents_read(lang, name),
                );
                for (n, (read, title, line)) in [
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
                ]
                .into_iter()
                .enumerate()
                {
                    let card = Node::new(
                        format!("settings:read:{n}"),
                        Role::RadioButton,
                        title.get(lang),
                    )
                    .describe(line.get(lang))
                    .checked(rights.agents_read == read)
                    .set(n + 1, 3);
                    reads = reads.child(acts.click(card, on(Msg::Read(read))));
                }
                d = d.child(reads);
                if let Some(note) = refused(Part::Read) {
                    d = d.child(note);
                }
                if rights.agents_read == AgentsRead::AllButSetApart {
                    d = d.child(self.set_apart_described(lang, name, settings, acts));
                    for part in [Part::Apart, Part::Senders] {
                        if let Some(note) = refused(part) {
                            d = d.child(note);
                        }
                    }
                }
                let (said, button, on_switch) = if around.agents_on {
                    (words::AGENTS_ON, words::CUT_ALL, false)
                } else {
                    (words::AGENTS_CUT, words::PLUG_BACK, true)
                };
                d = d
                    .child(Node::new("settings:agents", Role::Label, said.get(lang)))
                    .child(button_described(
                        acts,
                        "settings:switch",
                        button.get(lang),
                        Some(on(Msg::Agents(on_switch))),
                    ));
                if let Some(note) = refused(Part::Switch) {
                    d = d.child(note);
                }
                d = d
                    .child(Node::new(
                        "settings:remove-why",
                        Role::Label,
                        words::remove(lang, name),
                    ))
                    .child(button_described(
                        acts,
                        "settings:remove",
                        words::REMOVE_BUTTON.get(lang),
                        Some(on(Msg::Remove)),
                    ))
                    .child(button_described(
                        acts,
                        "settings:close",
                        sheet::CLOSE.get(lang),
                        Some(on(Msg::Done)),
                    ));
            }
            At::Remove { keep } => {
                let leaves = match (settings.sign_in, gmail) {
                    (SignInMethod::Goa, _) => words::STAYS_IN_GNOME,
                    (SignInMethod::AppPassword, true) => words::APP_PASSWORD_LEAVES,
                    (SignInMethod::AppPassword, false) => words::PASSWORD_LEAVES,
                };
                let erase_line = if gmail {
                    words::erase_line_gmail(lang, &size)
                } else {
                    words::erase_line_server(lang, &size)
                };
                let keep_card =
                    Node::new("settings:keep", Role::RadioButton, words::KEEP.get(lang))
                        .describe(words::KEEP_LINE.get(lang))
                        .checked(keep)
                        .set(1, 2);
                let erase_card =
                    Node::new("settings:erase", Role::RadioButton, words::ERASE.get(lang))
                        .describe(erase_line)
                        .checked(!keep)
                        .set(2, 2);
                d = Node::new("settings", Role::Dialog, words::remove_title(lang, name))
                    .child(Node::new("settings:server", Role::Label, on_server.clone()))
                    .child(Node::new(
                        "settings:here",
                        Role::Label,
                        join(&[
                            words::THIS_COMPUTER.get(lang),
                            &format!(
                                "{} {}",
                                words::no_longer(lang, &settings.address),
                                leaves.get(lang)
                            ),
                        ]),
                    ))
                    .child(
                        Node::new(
                            "settings:copy",
                            Role::RadioGroup,
                            words::its_copy(lang, words::ItsCopy { name, size: &size }),
                        )
                        .child(acts.click(keep_card, on(Msg::Keep(true))))
                        .child(acts.click(erase_card, on(Msg::Keep(false)))),
                    );
                if let Some(note) = refused(Part::Step) {
                    d = d.child(note);
                }
                d = d
                    .child(button_described(
                        acts,
                        "settings:cancel",
                        sheet::CANCEL.get(lang),
                        Some(on(Msg::Back)),
                    ))
                    .child(button_described(
                        acts,
                        "settings:remove-now",
                        words::remove_go(lang, name),
                        can(Msg::RemoveNow),
                    ));
            }
            At::Kept => {
                d = Node::new("settings", Role::Dialog, words::kept_title(lang, name));
                if self.size.is_some() {
                    let (address, size) = (settings.address.as_str(), size.as_str());
                    d = d.child(Node::new(
                        "settings:kept",
                        Role::Label,
                        if gmail {
                            words::kept_gmail(lang, words::KeptGmail { address, size })
                        } else {
                            words::kept_server(lang, words::KeptServer { address, size })
                        },
                    ));
                }
                if let Some(note) = refused(Part::Step) {
                    d = d.child(note);
                }
                d = d
                    .child(button_described(
                        acts,
                        "settings:reconnect",
                        words::RECONNECT.get(lang),
                        can(Msg::Reconnect),
                    ))
                    .child(button_described(
                        acts,
                        "settings:erase-copy",
                        words::ERASE_COPY.get(lang),
                        can(Msg::Erase),
                    ))
                    .child(button_described(
                        acts,
                        "settings:close",
                        sheet::CLOSE.get(lang),
                        Some(on(Msg::Done)),
                    ));
            }
            At::Erase => {
                d = Node::new("settings", Role::Dialog, words::erase_title(lang, name))
                    .child(Node::new("settings:server", Role::Label, on_server))
                    .child(Node::new(
                        "settings:here",
                        Role::Label,
                        join(&[
                            words::THIS_COMPUTER.get(lang),
                            &words::erased_here(lang, &size),
                        ]),
                    ));
                if let Some(note) = refused(Part::Step) {
                    d = d.child(note);
                }
                d = d
                    .child(button_described(
                        acts,
                        "settings:cancel",
                        sheet::CANCEL.get(lang),
                        Some(on(Msg::Back)),
                    ))
                    .child(button_described(
                        acts,
                        "settings:erase-now",
                        words::ERASE_COPY.get(lang),
                        can(Msg::EraseNow),
                    ));
            }
        }
        Some(d)
    }

    /// "Mis à part pour les agents": the two checks, the senders (each
    /// removable), the field for another, the counts and "Voir
    /// lesquelles".
    fn set_apart_described(
        &self,
        lang: Lang,
        name: &str,
        settings: &AccountSettings,
        acts: &mut Acts<Message>,
    ) -> Node {
        let on = |m: Msg| Message::Sheet(SheetMsg::Settings(m));
        let secrets = Node::new("settings:secrets", Role::CheckBox, words::SECRETS.get(lang))
            .describe(words::SECRETS_LINE.get(lang))
            .checked(settings.set_apart_secrets);
        let confidential = Node::new(
            "settings:confidential",
            Role::CheckBox,
            words::CONFIDENTIAL.get(lang),
        )
        .describe(words::CONFIDENTIAL_LINE.get(lang))
        .checked(settings.set_apart_confidential);
        let mut group = Node::new("settings:apart", Role::Group, words::SET_APART.get(lang))
            .child(acts.click(secrets, on(Msg::Secrets(!settings.set_apart_secrets))))
            .child(acts.click(
                confidential,
                on(Msg::Confidential(!settings.set_apart_confidential)),
            ));
        let mut senders = Node::new("settings:senders", Role::Group, words::SENDERS.get(lang));
        for (n, sender) in settings.set_apart_senders.iter().enumerate() {
            senders = senders.child(button_described(
                acts,
                format!("settings:sender:{n}"),
                format!("{sender} ✕"),
                Some(on(Msg::DropSender(sender.clone()))),
            ));
        }
        senders = senders
            .child(field_described(
                "settings:sender",
                words::SENDER_PLACEHOLDER.get(lang),
                &self.sender,
                false,
            ))
            .child(button_described(
                acts,
                "settings:add-sender",
                words::ADD_SENDER.get(lang),
                (!self.sender.trim().is_empty()).then(|| on(Msg::AddSender)),
            ));
        group = group.child(senders);
        if let Some(counts) = &self.counts {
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
            group = group.child(Node::new("settings:counted", Role::Label, said));
            if n > 0 {
                group = group.child(button_described(
                    acts,
                    "settings:see-which",
                    words::SEE_WHICH.get(lang),
                    Some(on(Msg::SeeWhich)),
                ));
            }
        }
        group
    }
}

/// What every step reads of the account.
struct Looks<'a> {
    look: crate::theme::Look,
    lang: Lang,
    name: &'a str,
    /// "Gmail" is said of a Gmail account only.
    gmail: bool,
    /// Its size on disk, in words; "…" until the daemon said it.
    size: String,
}

impl Looks<'_> {
    /// "Sur Gmail" (or the server): nothing changes there.
    fn on_server<'a>(&self) -> ui::facts::Fact<'a, Message> {
        let key = if self.gmail {
            add::ON_GMAIL
        } else {
            add::ON_SERVER
        };
        ui::fact(
            self.look,
            key.get(self.lang),
            words::NOTHING_DELETED.get(self.lang),
        )
        .tone(Tone::Safe)
    }
}

/// "Dans Travail, 4 conversations sont mises à part : …", and "Voir
/// lesquelles" when there are some.
fn counted<'a>(looks: &Looks<'_>, counts: &ApartCounts) -> Element<'a, Message> {
    let (look, lang) = (looks.look, looks.lang);
    let n = counts.conversations;
    let count = |n: u64| number::grouped(lang, n);
    let head = words::apart_count(
        lang,
        words::ApartCount {
            n,
            count: count(n),
            name: looks.name,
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
    // The count in bold, its reasons after it.
    let rest = said.strip_prefix(head.as_str()).unwrap_or(&said).to_owned();
    let bold = Font {
        weight: iced::font::Weight::Bold,
        ..fonts::MANROPE
    };
    let t = look.t;
    let mut inside = column![
        rich_text::<(), _, _, _>([
            span(head).font(bold).color(t.text),
            span(rest).font(fonts::MANROPE).color(t.text2),
        ])
        .size(12.5)
        .line_height(1.55)
    ]
    .spacing(8);
    if n > 0 {
        inside = inside.push(
            ui::button(look, words::SEE_WHICH.get(lang))
                .small()
                .icon(Icon::Shield)
                .on_press(Message::Sheet(SheetMsg::Settings(Msg::SeeWhich))),
        );
    }
    ui::note(look, Kind::Plain, "").words(inside).into()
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
