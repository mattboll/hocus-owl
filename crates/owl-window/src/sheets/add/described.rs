//! The add sheet for screen readers, a step at a time as [`Add::view`]
//! draws it: a modal dialog named by its title, its step said, its
//! choices, fields, notes and buttons.

use owl_words::{Lang, account, add as words, sheet, window};

use super::{
    Add, Before, Finding, Gnome, Listing, Mail, Msg, Naming, Step, Survey, Which, before_said,
    kind_words, mails_size, on,
};
use crate::a11y::{Acts, Node, Role, join};
use crate::app::Message;
use crate::desktop::Desktop;
use crate::sheets::{
    Msg as SheetMsg, button_described, colours_described, field_described, note_described,
    presences_described,
};

/// The dialog at step `at` of three.
fn dialog(lang: Lang, title: impl Into<String>, at: usize) -> Node {
    Node::new("add", Role::Dialog, title).describe(window::step(lang, window::Step { at, of: 3 }))
}

/// "Retour".
fn back(lang: Lang, acts: &mut Acts<Message>) -> Node {
    button_described(acts, "add:back", sheet::BACK.get(lang), Some(on(Msg::Back)))
}

/// The refusal under the fields, if any.
fn refusal(said: &Option<String>) -> Option<Node> {
    said.as_ref()
        .map(|w| note_described("add:refusal", w.clone()))
}

/// The dialog with `child`, when there is one.
fn with(dialog: Node, child: Option<Node>) -> Node {
    match child {
        Some(child) => dialog.child(child),
        None => dialog,
    }
}

impl Add {
    pub(in crate::sheets) fn accessible(
        &self,
        lang: Lang,
        desktop: &Desktop,
        acts: &mut Acts<Message>,
    ) -> Node {
        match &self.step {
            Step::Which(which) => self.which_described(lang, which, acts),
            Step::Gnome(gnome) => gnome_described(lang, gnome, acts),
            Step::Mail(mail) => mail_described(lang, mail, acts),
            Step::Naming(naming) => naming_described(lang, naming, acts),
            Step::Before(before) => before_described(lang, desktop, before, acts),
        }
    }

    fn which_described(&self, lang: Lang, which: &Which, acts: &mut Acts<Message>) -> Node {
        let mut d = dialog(lang, self.title().get(lang), 1);
        if let Listing::Listed(accounts) = &self.listing {
            let mut group = Node::new("add:desktop", Role::RadioGroup, words::DESKTOP.get(lang));
            if accounts.is_empty() {
                group = group.child(Node::new(
                    "add:desktop:none",
                    Role::Label,
                    words::DESKTOP_NONE.get(lang),
                ));
            }
            let count = accounts.len();
            for (n, account) in accounts.iter().enumerate() {
                let kind = kind_words(account.kind).get(lang);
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
        d = with(d, refusal(&which.refusal)).child(
            button_described(
                acts,
                "add:mail-server",
                words::MAIL_SERVER.get(lang),
                Some(on(Msg::MailServer)),
            )
            .describe(join(&[
                self.server_label().get(lang),
                words::MAIL_SERVER_LINE.get(lang),
            ])),
        );
        if !self.first {
            d = d.child(button_described(
                acts,
                "add:cancel",
                sheet::CANCEL.get(lang),
                Some(Message::Sheet(SheetMsg::Close)),
            ));
        }
        if self.listed_here() {
            d = d.child(button_described(
                acts,
                "add:sign-in",
                sheet::SIGN_IN.get(lang),
                which.can_sign_in().then(|| on(Msg::SignIn)),
            ));
        }
        d
    }
}

fn gnome_described(lang: Lang, gnome: &Gnome, acts: &mut Acts<Message>) -> Node {
    let d = dialog(lang, words::GOA_TITLE.get(lang), 1)
        .child(note_described("add:wait", words::GOA_WAIT.get(lang)));
    with(d, refusal(&gnome.refusal)).child(back(lang, acts))
}

fn mail_described(lang: Lang, mail: &Mail, acts: &mut Acts<Message>) -> Node {
    let mut d = dialog(lang, words::MAIL_SERVER.get(lang), 1)
        .child(field_described(
            "add:address",
            words::ADDRESS.get(lang),
            &mail.address,
            false,
        ))
        .child(
            field_described("add:password", words::PASSWORD.get(lang), "", true)
                .describe(words::PASSWORD_KEPT.get(lang)),
        );
    let create = |acts: &mut Acts<Message>| {
        button_described(
            acts,
            "add:create",
            words::CREATE_IT.get(lang),
            Some(on(Msg::CreateAppPassword)),
        )
    };
    let create_said = mail.refusal.is_some() && mail.create;
    if !create_said && let Some(provider) = mail.app_passwords() {
        let said = match provider {
            crate::sheets::AppPasswords::Google => words::GMAIL_APP_PASSWORD.get(lang).to_owned(),
            other => words::app_password(lang, other.name()),
        };
        d = d
            .child(Node::new("add:app-password", Role::Label, said))
            .child(create(acts));
    }
    match &mail.finding {
        Finding::Microsoft(domain) => {
            d = d.child(note_described(
                "add:microsoft",
                words::microsoft(lang, domain),
            ));
        }
        _ if mail.editing => {
            d = d
                .child(field_described(
                    "add:imap",
                    words::IMAP_SERVER.get(lang),
                    &mail.imap,
                    false,
                ))
                .child(field_described(
                    "add:smtp",
                    words::SMTP_SERVER.get(lang),
                    &mail.smtp,
                    false,
                ))
                .child(field_described(
                    "add:user",
                    words::USER.get(lang),
                    mail.user_shown(),
                    false,
                ));
        }
        Finding::Asking => {
            d = d.child(Node::new(
                "add:servers",
                Role::Label,
                join(&[words::SERVERS.get(lang), words::FINDING.get(lang)]),
            ));
        }
        Finding::Found(_) => {
            let mut said = vec![words::SERVERS.get(lang).to_owned(), mail.imap.clone()];
            if !mail.smtp.is_empty() {
                said.push(mail.smtp.clone());
            }
            if let Some(how) = mail.found_said(lang) {
                said.push(how);
            }
            let said: Vec<&str> = said.iter().map(String::as_str).collect();
            d = d
                .child(Node::new("add:servers", Role::Label, join(&said)))
                .child(button_described(
                    acts,
                    "add:edit",
                    words::EDIT.get(lang),
                    Some(on(Msg::Edit)),
                ));
        }
        Finding::Idle | Finding::Failed => {}
    }
    match &mail.refusal {
        Some(case) if mail.create => {
            d = d
                .child(note_described("add:refusal", case.clone()))
                .child(create(acts));
        }
        said => d = with(d, refusal(said)),
    }
    d.child(back(lang, acts)).child(button_described(
        acts,
        "add:sign-in",
        sheet::SIGN_IN.get(lang),
        mail.can_sign_in().then(|| on(Msg::SignIn)),
    ))
}

fn naming_described(lang: Lang, naming: &Naming, acts: &mut Acts<Message>) -> Node {
    let survey = match &naming.survey {
        Survey::Running => words::SURVEYING.get(lang).to_owned(),
        Survey::Done(facts) => mails_size(lang, facts.messages, facts.bytes),
        Survey::Failed(why) => why.clone(),
    };
    let mut d = dialog(lang, words::NAME_TITLE.get(lang), 2)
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
        .child(colours_described(
            lang,
            "add",
            &naming.colour,
            |c| on(Msg::Colour(c)),
            acts,
        ))
        .child(presences_described(
            lang,
            "add",
            naming.presence,
            |p| on(Msg::Presence(p)),
            acts,
        ))
        .child(note_described("add:survey", survey));
    d = with(d, refusal(&naming.refusal));
    if naming.back.is_some() {
        d = d.child(back(lang, acts));
    }
    d.child(button_described(
        acts,
        "add:next",
        sheet::NEXT.get(lang),
        naming.can_go_on().then(|| on(Msg::Next)),
    ))
}

fn before_described(
    lang: Lang,
    desktop: &Desktop,
    before: &Before,
    acts: &mut Acts<Message>,
) -> Node {
    let added = &before.added;
    let mut d = dialog(lang, words::before_title(lang, &added.name), 3);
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
    d = with(d, refusal(&before.refusal));
    if before.naming.is_some() {
        d = d.child(back(lang, acts));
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
