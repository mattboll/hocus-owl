//! Signing an account in again (window-reading.md, sections 8 and 10;
//! S4): through GNOME's online accounts, opened and waited for until the
//! daemon signs the account in (`reconnect`, asked again each time the
//! window gets the focus back or GNOME's accounts change: never on a
//! timer, so a refused token is never tried in a loop), or with a new
//! password. Then "<nom> est reconnecté": the copy goes on where it was.

use owl_config::{Colour, Provider, SignInMethod};
use owl_link::AppPassword;
use owl_types::{AccountId, Reason};
use owl_words::{Lang, add as words, reconnect, sheet, state};

use super::{
    Answer, AppPasswords, Ask, Ctx, Effect, Msg as SheetMsg, Outside, Seen, Signing,
    button_described, field_described, ids, note_described, refused,
};
use crate::a11y::{Acts, Node, Role};
use crate::app::Message;
use crate::ui::{self, Icon, note::Kind, sheet::Sheet};

#[derive(Debug, Clone)]
pub enum Msg {
    /// "Ouvrir les comptes en ligne de GNOME".
    OpenOnlineAccounts,
    Password(AppPassword),
    /// "Créer un mot de passe d'application".
    CreateAppPassword,
    /// "Se connecter".
    SignIn,
    /// "Fermer", once reconnected.
    Done,
}

/// Which step the sheet is at.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum At {
    /// GNOME's accounts asked to be opened.
    Gnome,
    /// Opened: the daemon asked again when the user comes back.
    Waiting,
    /// A new password.
    Password,
    Done,
}

#[derive(Debug)]
enum Step {
    Gnome,
    Waiting {
        asking: bool,
        refusal: Option<String>,
    },
    Password {
        password: AppPassword,
        asking: bool,
        refusal: Option<String>,
    },
    Done,
}

pub struct Reconnect {
    account: AccountId,
    name: String,
    address: String,
    server: Option<String>,
    gmail: bool,
    colour: Colour,
    /// Why it needs signing in, as the daemon says.
    reason: Option<Reason>,
    step: Step,
}

impl Reconnect {
    /// The sheet for `account`, as its settings and its state say.
    pub(super) fn of(account: &AccountId, ctx: &Ctx<'_>) -> Option<Reconnect> {
        let rights = ctx.accounts.iter().find(|a| &a.id == account)?;
        let settings = rights.settings.as_ref()?;
        let step = match settings.sign_in {
            SignInMethod::Goa => Step::Gnome,
            SignInMethod::AppPassword => Step::Password {
                password: AppPassword::new(""),
                asking: false,
                refusal: None,
            },
        };
        Some(Reconnect {
            account: account.clone(),
            name: rights.name.clone(),
            address: settings.address.clone(),
            server: settings.server.clone(),
            gmail: settings.provider == Provider::Gmail,
            colour: settings.colour.clone(),
            reason: ctx.states.get(account).and_then(|s| s.reason),
            step,
        })
    }

    /// Why it needs signing in, when the daemon just said it (a kept
    /// copy has no state to tell it).
    pub(super) fn because(mut self, reason: Option<Reason>) -> Reconnect {
        if reason.is_some() {
            self.reason = reason;
        }
        self
    }

    pub fn at(&self) -> At {
        match self.step {
            Step::Gnome => At::Gnome,
            Step::Waiting { .. } => At::Waiting,
            Step::Password { .. } => At::Password,
            Step::Done => At::Done,
        }
    }

    pub fn refusal(&self) -> Option<&str> {
        match &self.step {
            Step::Waiting { refusal, .. } | Step::Password { refusal, .. } => refusal.as_deref(),
            Step::Gnome | Step::Done => None,
        }
    }

    pub(super) fn close(&mut self) -> Effect {
        Effect::Close(None)
    }

    pub(super) fn linked(&mut self) -> Effect {
        match self.step {
            Step::Waiting { .. } => Effect::Ask(Ask::DesktopAccounts),
            _ => Effect::None,
        }
    }

    pub(super) fn spinning(&self) -> bool {
        matches!(self.step, Step::Waiting { .. })
    }

    fn signing(&self) -> Signing<'_> {
        Signing {
            address: &self.address,
            server: self.server.as_deref(),
            smtp: None,
            gmail: self.gmail,
        }
    }

    pub(super) fn update(&mut self, msg: Msg) -> Effect {
        match (msg, &mut self.step) {
            (Msg::OpenOnlineAccounts, Step::Gnome) => {
                self.step = Step::Waiting {
                    asking: false,
                    refusal: None,
                };
                // GNOME's accounts followed: an account added again there
                // is told at once.
                Effect::Many(vec![
                    Effect::Start(Outside::OnlineAccounts),
                    Effect::Ask(Ask::DesktopAccounts),
                ])
            }
            (
                Msg::Password(new),
                Step::Password {
                    password, refusal, ..
                },
            ) => {
                *password = new;
                *refusal = None;
                Effect::None
            }
            (Msg::CreateAppPassword, Step::Password { .. }) => {
                let provider =
                    AppPasswords::of(self.server.as_deref().unwrap_or_default(), &self.address);
                Effect::Start(Outside::AppPasswords(
                    provider.unwrap_or(AppPasswords::Google),
                ))
            }
            (
                Msg::SignIn,
                Step::Password {
                    password,
                    asking,
                    refusal,
                },
            ) => {
                if *asking || password.expose().is_empty() {
                    return Effect::None;
                }
                *asking = true;
                *refusal = None;
                Effect::Ask(Ask::Reconnect {
                    account: self.account.clone(),
                    app_password: Some(password.clone()),
                })
            }
            (Msg::Done, Step::Done) => Effect::Close(Some(self.account.clone())),
            _ => Effect::None,
        }
    }

    /// The password step's title: Gmail's app password, or the server's.
    fn password_title(&self, lang: Lang) -> String {
        if self.gmail {
            reconnect::password_title_gmail(lang, &self.name)
        } else {
            reconnect::password_title(lang, &self.name)
        }
    }

    /// Back from GNOME's Settings: the daemon asked to sign in again.
    pub(super) fn focused(&mut self) -> Effect {
        match &mut self.step {
            Step::Waiting { asking, .. } if !*asking => {
                *asking = true;
                Effect::Ask(Ask::Reconnect {
                    account: self.account.clone(),
                    app_password: None,
                })
            }
            _ => Effect::None,
        }
    }

    pub(super) fn answered(&mut self, answer: Answer, lang: Lang) -> Effect {
        match answer {
            // GNOME's accounts changed: perhaps this one is back.
            Answer::Desktop(Ok(_)) => self.focused(),
            Answer::Reconnected(Ok(_)) => {
                self.step = Step::Done;
                Effect::None
            }
            Answer::Reconnected(Err(problem)) => {
                let words = refused(lang, &problem, self.signing());
                match &mut self.step {
                    Step::Waiting { asking, refusal }
                    | Step::Password {
                        asking, refusal, ..
                    } => {
                        *asking = false;
                        *refusal = Some(words);
                    }
                    Step::Gnome | Step::Done => {}
                }
                Effect::None
            }
            Answer::Opened(outside, Err(_)) => {
                let words = match outside {
                    Outside::OnlineAccounts => words::GOA_NOT_OPENED,
                    Outside::AppPasswords(_) => words::BROWSER_NOT_OPENED,
                };
                if let Step::Waiting { refusal, .. } | Step::Password { refusal, .. } =
                    &mut self.step
                {
                    *refusal = Some(words.get(lang).to_owned());
                }
                Effect::None
            }
            _ => Effect::None,
        }
    }

    pub(super) fn view<'a>(&'a self, see: &Seen<'_>) -> Sheet<'a, Message> {
        let lang = see.lang;
        let look = see.look(&self.colour);
        let on = |m: Msg| Message::Sheet(SheetMsg::Reconnect(m));
        let later =
            ui::button(look, sheet::NOT_NOW.get(lang)).on_press(Message::Sheet(SheetMsg::Close));
        let refusal = |words: &Option<String>| {
            words
                .as_ref()
                .map(|w| ui::note(look, Kind::Refused, w.clone()))
        };
        // The case, in the catalogue's words: why it needs signing in.
        let case = self.reason.map(|reason| {
            refused(
                lang,
                &owl_link::Problem::new(reason.as_str(), ""),
                self.signing(),
            )
        });
        let title = reconnect::title(lang, &self.name);
        match &self.step {
            Step::Gnome => {
                let mut s = ui::sheet(look, title);
                if let Some(case) = case {
                    s = s.push(ui::paragraph(look, case));
                }
                s.action(later).action(
                    ui::button(look, state::action::OPEN_ONLINE_ACCOUNTS.get(lang))
                        .primary()
                        .on_press(on(Msg::OpenOnlineAccounts)),
                )
            }
            Step::Waiting { refusal: said, .. } => {
                let mut s = ui::sheet(look, title).push(ui::note(
                    look,
                    Kind::Waiting(see.phase),
                    reconnect::wait(lang, &self.address),
                ));
                if let Some(note) = refusal(said) {
                    s = s.push(note);
                }
                s.action(later)
            }
            Step::Password {
                password,
                asking,
                refusal: said,
            } => {
                let title = self.password_title(lang);
                let mut s = ui::sheet(look, title);
                // The case, until a refusal under the field says the
                // latest one.
                if let Some(case) = case.filter(|_| said.is_none()) {
                    s = s.push(ui::paragraph(look, case));
                }
                if self.gmail {
                    s = s.push(iced::widget::row![
                        ui::button(look, state::action::CREATE_APP_PASSWORD.get(lang))
                            .small()
                            .icon(Icon::External)
                            .on_press(on(Msg::CreateAppPassword)),
                    ]);
                }
                s = s.push(
                    ui::field(look, words::PASSWORD.get(lang), password.expose())
                        .password()
                        .id(ids::new_password())
                        .on_input(move |p| on(Msg::Password(AppPassword::new(p))))
                        .on_submit(on(Msg::SignIn)),
                );
                if let Some(note) = refusal(said) {
                    s = s.push(note);
                }
                let mut sign_in = ui::button(look, sheet::SIGN_IN.get(lang)).primary();
                if !*asking && !password.expose().is_empty() {
                    sign_in = sign_in.on_press(on(Msg::SignIn));
                }
                s.action(later).action(sign_in)
            }
            Step::Done => ui::sheet(look, reconnect::done_title(lang, &self.name))
                .push(ui::paragraph(look, reconnect::DONE.get(lang)))
                .action(
                    ui::button(look, sheet::CLOSE.get(lang))
                        .primary()
                        .on_press(on(Msg::Done)),
                ),
        }
    }

    /// The sheet for screen readers, as [`Reconnect::view`] draws it.
    pub(super) fn accessible(&self, lang: Lang, acts: &mut Acts<Message>) -> Node {
        let on = |m: Msg| Message::Sheet(SheetMsg::Reconnect(m));
        let later = |acts: &mut Acts<Message>| {
            button_described(
                acts,
                "reconnect:later",
                sheet::NOT_NOW.get(lang),
                Some(Message::Sheet(SheetMsg::Close)),
            )
        };
        let case = self.reason.map(|reason| {
            refused(
                lang,
                &owl_link::Problem::new(reason.as_str(), ""),
                self.signing(),
            )
        });
        let title = reconnect::title(lang, &self.name);
        let refusal = |said: &Option<String>| {
            said.as_ref()
                .map(|w| note_described("reconnect:refusal", w.clone()))
        };
        match &self.step {
            Step::Gnome => {
                let mut d = Node::new("reconnect", Role::Dialog, title);
                if let Some(case) = case {
                    d = d.child(Node::new("reconnect:case", Role::Label, case));
                }
                let open = button_described(
                    acts,
                    "reconnect:open",
                    state::action::OPEN_ONLINE_ACCOUNTS.get(lang),
                    Some(on(Msg::OpenOnlineAccounts)),
                );
                d.child(later(acts)).child(open)
            }
            Step::Waiting { refusal: said, .. } => {
                let mut d = Node::new("reconnect", Role::Dialog, title).child(note_described(
                    "reconnect:wait",
                    reconnect::wait(lang, &self.address),
                ));
                if let Some(note) = refusal(said) {
                    d = d.child(note);
                }
                d.child(later(acts))
            }
            Step::Password {
                password,
                asking,
                refusal: said,
            } => {
                let title = self.password_title(lang);
                let mut d = Node::new("reconnect", Role::Dialog, title);
                if let Some(case) = case.filter(|_| said.is_none()) {
                    d = d.child(Node::new("reconnect:case", Role::Label, case));
                }
                if self.gmail {
                    d = d.child(button_described(
                        acts,
                        "reconnect:create",
                        state::action::CREATE_APP_PASSWORD.get(lang),
                        Some(on(Msg::CreateAppPassword)),
                    ));
                }
                d = d.child(field_described(
                    "reconnect:password",
                    words::PASSWORD.get(lang),
                    "",
                    true,
                ));
                if let Some(note) = refusal(said) {
                    d = d.child(note);
                }
                let can = !*asking && !password.expose().is_empty();
                let sign_in = button_described(
                    acts,
                    "reconnect:sign-in",
                    sheet::SIGN_IN.get(lang),
                    can.then(|| on(Msg::SignIn)),
                );
                d.child(later(acts)).child(sign_in)
            }
            Step::Done => Node::new(
                "reconnect",
                Role::Dialog,
                reconnect::done_title(lang, &self.name),
            )
            .child(Node::new(
                "reconnect:done",
                Role::Label,
                reconnect::DONE.get(lang),
            ))
            .child(button_described(
                acts,
                "reconnect:close",
                sheet::CLOSE.get(lang),
                Some(on(Msg::Done)),
            )),
        }
    }
}
