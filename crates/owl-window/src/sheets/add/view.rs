//! The add sheet as the window draws it, a step at a time.

use iced::widget::{column, rich_text, row, span, text};
use iced::{Alignment, Element, Length};
use owl_link::{AppPassword, DesktopAccount};
use owl_words::{Lang, account, add as words, sheet, state, window};

use super::{
    Add, Added, Before, Finding, Gnome, Imap, Listing, Msg, Naming, Step, Survey, Which,
    before_said, kind_words, mails_size, on,
};
use crate::app::Message;
use crate::fonts;
use crate::sheets::{Msg as SheetMsg, Seen, ids};
use crate::theme::Look;
use crate::ui::{self, note::Kind, sheet::Sheet};

/// What every step is drawn with.
#[derive(Clone, Copy)]
struct Pen {
    look: Look,
    lang: Lang,
    /// Where the spinners are.
    phase: f32,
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
            Step::Imap(imap) => imap_view(pen, imap),
            Step::Naming(naming) => naming_view(pen, naming),
            Step::Before(before) => before_view(pen, see, before),
        }
    }

    /// Step 1: the desktop's accounts, or an IMAP server.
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
            [
                ui::choice(look, state::action::IMAP_SERVER.get(lang), false)
                    .line(words::IMAP_LINE.get(lang))
                    .on_press(on(Msg::Imap))
                    .into(),
            ],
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

/// Step 1: an IMAP server's address, server and password.
fn imap_view<'a>(pen: Pen, imap: &'a Imap) -> Sheet<'a, Message> {
    let Pen { look, lang, .. } = pen;
    let hint = match &imap.finding {
        Finding::Idle => None,
        Finding::Asking => Some(words::FINDING),
        Finding::Found(found) if imap.edited && imap.server != found.server => None,
        Finding::Found(found) if found.answered => Some(words::FOUND),
        Finding::Found(_) => Some(words::FOUND_SILENT),
    };
    let mut server = ui::field(look, words::SERVER.get(lang), &imap.server)
        .id(ids::server())
        .on_input(|s| on(Msg::Server(s)));
    if let Some(hint) = hint {
        server = server.hint(hint.get(lang));
    }
    let mut s = pen
        .sheet(state::action::IMAP_SERVER.get(lang), 1)
        .push(
            ui::field(look, words::ADDRESS.get(lang), &imap.address)
                .id(ids::address())
                .on_input(|a| on(Msg::Address(a)))
                .on_submit(on(Msg::FindNow)),
        )
        .push(server)
        .push(
            ui::field(look, words::PASSWORD.get(lang), imap.password.expose())
                .password()
                .id(ids::password())
                .on_input(|p| on(Msg::Password(AppPassword::new(p))))
                .on_submit(on(Msg::SignIn)),
        );
    // One statement, one action: a refusal asking for an app password
    // carries "Le créer" in place of the line.
    match &imap.refusal {
        Some(case) if imap.create => s = s.push(create_refusal(look, lang, case)),
        said => {
            if imap.gmail() {
                s = s.push(gmail_note(look, lang));
            }
            s = s.push_maybe(pen.refusal(said));
        }
    }
    let mut sign_in = ui::button(look, sheet::SIGN_IN.get(lang)).primary();
    if imap.can_sign_in() {
        sign_in = sign_in.on_press(on(Msg::SignIn));
    }
    s.back(pen.back()).action(sign_in)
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

/// "Gmail demande un mot de passe d'application… Le créer", the link in
/// the line.
fn gmail_note<'a>(look: Look, lang: Lang) -> Element<'a, Message> {
    let t = look.t;
    rich_text([
        span(format!("{} ", words::GMAIL_APP_PASSWORD.get(lang)))
            .font(fonts::MANROPE)
            .color(t.text2),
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
