//! The add sheet as the window draws it, a step at a time.

use iced::widget::{column, rich_text, row, span, text};
use iced::{Alignment, Element, Length};
use owl_link::{AppPassword, DesktopAccount};
use owl_words::{Lang, account, add as words, sheet, window};

use super::{
    Add, Added, Before, Finding, Gnome, Listing, Mail, Msg, Naming, Step, Survey, Which,
    before_said, kind_words, mails_size, on,
};
use crate::app::Message;
use crate::fonts;
use crate::sheets::{AppPasswords, Msg as SheetMsg, Seen, ids};
use crate::theme::Look;
use crate::ui::{self, note::Kind, sheet::Sheet};

/// What every step is drawn with.
#[derive(Clone, Copy)]
struct Pen {
    look: Look,
    lang: Lang,
    /// Where the spinners are.
    phase: Option<f32>,
}

impl Pen {
    /// The sheet at step `at` of three.
    fn sheet<'a>(self, title: impl Into<String>, at: usize) -> Sheet<'a, Message> {
        ui::sheet(self.look, title).steps(
            at,
            3,
            window::step(self.lang, window::Step { at, of: 3 }),
        )
    }

    /// "Retour".
    fn back<'a>(self) -> ui::button::Button<'a, Message> {
        ui::button(self.look, sheet::BACK.get(self.lang)).on_press(on(Msg::Back))
    }

    /// The refusal under the fields, if any.
    fn refusal<'a>(self, words: &Option<String>) -> Option<ui::note::Note<'a, Message>> {
        words
            .as_ref()
            .map(|w| ui::note(self.look, Kind::Refused, w.clone()))
    }
}

impl Add {
    pub(in crate::sheets) fn view<'a>(&'a self, see: &Seen<'_>) -> Sheet<'a, Message> {
        let pen = Pen {
            look: see.look(self.colour()),
            lang: see.lang,
            phase: see.phase,
        };
        match &self.step {
            Step::Which(which) => self.which(pen, which),
            Step::Gnome(gnome) => gnome_view(pen, gnome),
            Step::Mail(mail) => mail_view(pen, mail),
            Step::Naming(naming) => naming_view(pen, naming),
            Step::Before(before) => before_view(pen, see, before),
        }
    }

    /// Step 1: the desktop's accounts, or a mail server.
    fn which<'a>(&'a self, pen: Pen, which: &'a Which) -> Sheet<'a, Message> {
        let Pen { look, lang, .. } = pen;
        let mut s = pen.sheet(self.title().get(lang), 1);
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
                        ui::link(look, words::ADD_ONLINE.get(lang)).on_press(on(Msg::AddOnline)),
                    ]
                    .spacing(8)
                    .align_y(Alignment::Center),
                );
        }
        s = s.push_maybe(pen.refusal(&which.refusal)).push(ui::choices(
            look,
            self.server_label().get(lang),
            [ui::choice(look, words::MAIL_SERVER.get(lang), false)
                .line(words::MAIL_SERVER_LINE.get(lang))
                .on_press(on(Msg::MailServer))
                .into()],
        ));
        if !self.first {
            s = s.action(
                ui::button(look, sheet::CANCEL.get(lang)).on_press(Message::Sheet(SheetMsg::Close)),
            );
        }
        if self.listed_here() {
            let mut sign_in = ui::button(look, sheet::SIGN_IN.get(lang)).primary();
            if which.can_sign_in() {
                sign_in = sign_in.on_press(on(Msg::SignIn));
            }
            s = s.action(sign_in);
        }
        s
    }
}

/// Step 1: GNOME's Settings opened, the account waited for.
fn gnome_view<'a>(pen: Pen, gnome: &Gnome) -> Sheet<'a, Message> {
    let Pen { look, lang, phase } = pen;
    pen.sheet(words::GOA_TITLE.get(lang), 1)
        .push(ui::note(
            look,
            Kind::Waiting(phase),
            words::GOA_WAIT.get(lang),
        ))
        .push_maybe(pen.refusal(&gnome.refusal))
        .back(pen.back())
}

/// Step 1: "Un serveur de courrier" (opening.md section 3.3): the address
/// and the password asked; the provider's app password said; both servers
/// found, or behind "Modifier", as fields with the name it signs in with;
/// Outlook's refusal in their place.
fn mail_view<'a>(pen: Pen, mail: &'a Mail) -> Sheet<'a, Message> {
    let Pen { look, lang, .. } = pen;
    let mut s = pen
        .sheet(words::MAIL_SERVER.get(lang), 1)
        .push(
            ui::field(look, words::ADDRESS.get(lang), &mail.address)
                .id(ids::address())
                .on_input(|a| on(Msg::Address(a)))
                .on_submit(on(Msg::FindNow)),
        )
        .push(
            ui::field(look, words::PASSWORD.get(lang), mail.password.expose())
                .password()
                .id(ids::password())
                .hint(words::PASSWORD_KEPT.get(lang))
                .on_input(|p| on(Msg::Password(AppPassword::new(p))))
                .on_submit(on(Msg::SignIn)),
        );
    // One statement, one action: a refusal asking for an app password
    // carries "Le créer" in place of the line.
    let create = mail.refusal.is_some() && mail.create;
    if !create && let Some(provider) = mail.app_passwords() {
        s = s.push(app_password_note(look, lang, provider));
    }
    match &mail.finding {
        Finding::Microsoft(domain) => {
            s = s.push(ui::note(
                look,
                Kind::Refused,
                words::microsoft(lang, domain),
            ));
        }
        _ if mail.editing => {
            s = s
                .push(
                    ui::field(look, words::IMAP_SERVER.get(lang), &mail.imap)
                        .id(ids::server())
                        .on_input(|i| on(Msg::Imap(i))),
                )
                .push(
                    ui::field(look, words::SMTP_SERVER.get(lang), &mail.smtp)
                        .id(ids::smtp())
                        .on_input(|i| on(Msg::Smtp(i))),
                )
                .push(
                    ui::field(look, words::USER.get(lang), mail.user_shown())
                        .id(ids::user())
                        .on_input(|u| on(Msg::User(u)))
                        .on_submit(on(Msg::SignIn)),
                );
        }
        Finding::Asking => {
            s = s.push(
                ui::labelled(
                    look,
                    words::SERVERS.get(lang),
                    ui::text("…").color(look.t.faint),
                )
                .hint(words::FINDING.get(lang)),
            );
        }
        Finding::Found(_) => {
            let mut servers = row![ui::path(look, imap_host(&mail.imap))]
                .spacing(6)
                .align_y(Alignment::Center);
            if !mail.smtp.is_empty() {
                servers = servers
                    .push(text("·").size(13.0).color(look.t.text2))
                    .push(ui::path(look, mail.smtp.clone()));
            }
            servers = servers.push(ui::link(look, words::EDIT.get(lang)).on_press(on(Msg::Edit)));
            let mut found = ui::labelled(look, words::SERVERS.get(lang), servers.wrap());
            if let Some(said) = mail.found_said(lang) {
                found = found.hint(said);
            }
            s = s.push(found);
        }
        Finding::Idle | Finding::Failed => {}
    }
    match &mail.refusal {
        Some(case) if mail.create => s = s.push(create_refusal(look, lang, case)),
        said => s = s.push_maybe(pen.refusal(said)),
    }
    let mut sign_in = ui::button(look, sheet::SIGN_IN.get(lang)).primary();
    if mail.can_sign_in() {
        sign_in = sign_in.on_press(on(Msg::SignIn));
    }
    s.back(pen.back()).action(sign_in)
}

/// An IMAP server as the sheet names it: its port when not IMAP's own.
fn imap_host(imap: &str) -> String {
    imap.strip_suffix(":993").unwrap_or(imap).to_owned()
}

/// Step 2: its name, colour and presence, while it is surveyed.
fn naming_view<'a>(pen: Pen, naming: &'a Naming) -> Sheet<'a, Message> {
    let Pen { look, lang, phase } = pen;
    let survey: Element<'a, Message> = match &naming.survey {
        Survey::Running => ui::note(look, Kind::Busy(phase), words::SURVEYING.get(lang)).into(),
        Survey::Done(facts) => ui::note(
            look,
            Kind::Found,
            mails_size(lang, facts.messages, facts.bytes),
        )
        .into(),
        Survey::Failed(why) => ui::note(look, Kind::Refused, why.clone()).into(),
    };
    let mut s = pen
        .sheet(words::NAME_TITLE.get(lang), 2)
        .push(ui::note(
            look,
            Kind::Done,
            words::connected(lang, &naming.address),
        ))
        .push(
            ui::field(look, account::NAME.get(lang), &naming.name)
                .id(ids::name())
                .placeholder(words::NAME_PLACEHOLDER.get(lang))
                .on_input(|n| on(Msg::Name(n)))
                .on_submit(on(Msg::Next)),
        )
        .push(crate::sheets::colours(look, lang, &naming.colour, |c| {
            on(Msg::Colour(c))
        }))
        .push(crate::sheets::presences(look, lang, naming.presence, |p| {
            on(Msg::Presence(p))
        }))
        .push(survey)
        .push_maybe(pen.refusal(&naming.refusal));
    if naming.back.is_some() {
        s = s.back(pen.back());
    }
    let mut next = ui::button(look, sheet::NEXT.get(lang)).primary();
    if naming.can_go_on() {
        next = next.on_press(on(Msg::Next));
    }
    s.action(next)
}

/// Step 3: "Avant de copier".
fn before_view<'a>(pen: Pen, see: &Seen<'_>, before: &'a Before) -> Sheet<'a, Message> {
    let Pen { look, lang, .. } = pen;
    let added = &before.added;
    let mut s = pen
        .sheet(words::before_title(lang, &added.name), 3)
        .push(before_facts(look, see, added))
        .push_maybe(pen.refusal(&before.refusal));
    if before.naming.is_some() {
        s = s.back(pen.back());
    }
    let mut start = ui::button(look, words::START.get(lang)).primary();
    if !before.starting {
        start = start.on_press(on(Msg::Start));
    }
    s.action(ui::button(look, words::NOT_NOW.get(lang)).on_press(on(Msg::NotNow)))
        .action(start)
}

/// One of the desktop's accounts: its address, Gmail or Workspace, and
/// whether it is added already (shown greyed).
fn desktop_row<'a>(
    look: Look,
    lang: Lang,
    account: &DesktopAccount,
    picked: Option<&str>,
) -> Element<'a, Message> {
    let kind = kind_words(account.kind).get(lang);
    let (line, on_press) = match &account.added {
        Some(_) => (words::desktop_added(lang, kind), None),
        None => (
            words::desktop_line(lang, kind),
            Some(on(Msg::Pick(account.goa_account.clone()))),
        ),
    };
    let checked = account.added.is_none() && picked == Some(account.goa_account.as_str());
    let mut card = ui::choice(look, account.address.clone(), checked).line(line);
    if let Some(message) = on_press {
        card = card.on_press(message);
    }
    card.into()
}

/// "Fastmail demande un mot de passe d'application… Le créer", Gmail's
/// with its 2-Step Verification first, the link in the line.
fn app_password_note<'a>(look: Look, lang: Lang, provider: AppPasswords) -> Element<'a, Message> {
    let t = look.t;
    let said = match provider {
        AppPasswords::Google => words::GMAIL_APP_PASSWORD.get(lang).to_owned(),
        other => words::app_password(lang, other.name()),
    };
    rich_text([
        span(format!("{said} ")).font(fonts::MANROPE).color(t.text2),
        span(words::CREATE_IT.get(lang))
            .font(fonts::MANROPE_BOLD)
            .color(look.accent.text)
            .link(on(Msg::CreateAppPassword)),
    ])
    .size(12.5)
    .line_height(1.5)
    .on_link_click(|message| message)
    .into()
}

/// A refusal asking for a new app password, "Le créer" after its words.
fn create_refusal<'a>(look: Look, lang: Lang, case: &str) -> Element<'a, Message> {
    let t = look.t;
    let said = rich_text([
        span(format!("{case} ")).font(fonts::MANROPE).color(t.text),
        span(words::CREATE_IT.get(lang))
            .font(fonts::MANROPE_BOLD)
            .color(look.accent.text)
            .link(on(Msg::CreateAppPassword)),
    ])
    .size(13.0)
    .line_height(1.45)
    .on_link_click(|message| message);
    ui::note(look, Kind::Refused, "").words(said).into()
}

/// "Avant de copier"'s facts, drawn.
fn before_facts<'a>(look: Look, see: &Seen<'_>, added: &Added) -> Element<'a, Message> {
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
