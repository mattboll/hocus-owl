//! The settings sheet as the window draws it, a step at a time.

use iced::widget::{Space, column, rich_text, row, span};
use iced::{Alignment, Element, Font, Length};
use owl_config::Provider;
use owl_link::{AccountRights, AccountSettings};
use owl_store::ApartCounts;
use owl_types::AgentsRead;
use owl_words::{Lang, account as account_words, number, settings as words, sheet, state};

use super::{
    APPEARANCES, At, DOES, Msg, PARTS, Part, READS, Settings, Under, apart_said, erase_line,
    kept_said, leaves, on, on_server_key, sign_in_words,
};
use crate::app::Message;
use crate::fonts;
use crate::sheets::{Around, Seen, add, colours, ids, presences};
use crate::sidebar;
use crate::states::AccountState;
use crate::theme::Look;
use crate::ui::{self, Icon, facts::Tone, note::Kind, sheet::Sheet, strip};

impl Settings {
    /// The sheet, while its account is there.
    pub(in crate::sheets) fn view<'a>(&'a self, see: &Seen<'a>) -> Option<Sheet<'a, Message>> {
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
            At::Servers => self.servers_step(&looks),
            At::Gmail => self.gmail_step(
                looks.look,
                looks.lang,
                see.around.clock,
                see.scheme.reader(),
                see.around.asides,
            ),
            At::Html => self.html_step(
                looks.look,
                looks.lang,
                see.scheme.reader(),
                see.around.asides,
            ),
        })
    }

    fn refused<'a>(&self, looks: &Looks<'_>, under: Under) -> Option<Element<'a, Message>> {
        let (at, words) = self.refusal.as_ref()?;
        (*at == under).then(|| ui::note(looks.look, Kind::Refused, words.clone()).into())
    }

    /// The connection and the three parts; the one shown, which alone
    /// scrolls; pinned under it, what holds for every account.
    fn settings<'a>(
        &'a self,
        see: &Seen<'a>,
        looks: &Looks<'_>,
        rights: &'a AccountRights,
        settings: &'a AccountSettings,
    ) -> Sheet<'a, Message> {
        let (look, lang) = (looks.look, looks.lang);
        let parts = PARTS.map(|(part, title)| (title.get(lang).to_owned(), part));
        let s = ui::sheet(look, words::title(lang, looks.name))
            .wide()
            .push(self.connection(see, looks, rights, settings))
            .push(ui::seg::parts(look, parts, &self.part, |part| {
                on(Msg::Part(part))
            }))
            .scrolls();
        let s = match self.part {
            Part::Account => self.account_part(s, looks, settings),
            Part::Writing => self.writing_part(s, see, looks, settings),
            Part::Agents => self.agents_part(s, looks, rights, settings),
        };
        s.pin(all_accounts(looks, &see.around))
            .pin_maybe(self.refused(looks, Under::AllAccounts))
            .action(
                ui::button(look, sheet::CLOSE.get(lang))
                    .primary()
                    .on_press(on(Msg::Done)),
            )
    }

    /// "Le compte": its name, its colour, its presence; where a plain
    /// server's mail goes; removing it.
    fn account_part<'a>(
        &'a self,
        mut s: Sheet<'a, Message>,
        looks: &Looks<'_>,
        settings: &'a AccountSettings,
    ) -> Sheet<'a, Message> {
        let (look, lang) = (looks.look, looks.lang);
        s = s
            .push(
                ui::field(look, account_words::NAME.get(lang), &self.name)
                    .id(ids::account_name())
                    .on_input(move |n| on(Msg::Name(n)))
                    .on_submit(on(Msg::SubmitName)),
            )
            .push(colours(look, lang, &settings.colour, move |c| {
                on(Msg::Colour(c))
            }))
            .push(presences(look, lang, settings.presence, move |p| {
                on(Msg::Presence(p))
            }))
            .push_maybe(self.refused(looks, Under::Account));
        if let Some(folder) = self.archive_folder(settings) {
            s = s.push(archive_in(
                looks,
                folder,
                self.sent_folder(settings),
                self.drafts_folder(settings),
            ));
        }
        s.push(
            ui::strip(look, strip::Tone::Danger, words::remove(lang, looks.name))
                .action(ui::button(look, words::REMOVE_BUTTON.get(lang)).on_press(on(Msg::Remove))),
        )
    }

    /// "Écrire": its addresses, then the name and the signature of the
    /// one picked.
    fn writing_part<'a>(
        &'a self,
        s: Sheet<'a, Message>,
        see: &Seen<'a>,
        looks: &Looks<'_>,
        settings: &'a AccountSettings,
    ) -> Sheet<'a, Message> {
        let (look, lang) = (looks.look, looks.lang);
        s.push(self.addresses_part(look, lang, &see.around.clock, settings))
            .push_maybe(self.refused(looks, Under::Addresses))
            .push(
                ui::field(look, words::DISPLAY_NAME.get(lang), &self.display_name)
                    .id(ids::display_name())
                    .placeholder(words::DISPLAY_NAME_PLACEHOLDER.get(lang))
                    .on_input(move |n| on(Msg::DisplayName(n)))
                    .on_submit(on(Msg::SubmitDisplayName)),
            )
            .push(self.signature_part(
                look,
                lang,
                looks.gmail,
                see.scheme.reader(),
                see.around.asides,
                settings,
            ))
            .push_maybe(self.refused(looks, Under::Writing))
    }

    /// "Les agents": what they may read, what they may do, and with
    /// "Tout, sauf…", what is not for them.
    fn agents_part<'a>(
        &'a self,
        mut s: Sheet<'a, Message>,
        looks: &Looks<'_>,
        rights: &'a AccountRights,
        settings: &'a AccountSettings,
    ) -> Sheet<'a, Message> {
        let (look, lang) = (looks.look, looks.lang);
        let reads = READS.into_iter().map(|(read, title, line)| {
            ui::choice(look, title.get(lang), rights.agents_read == read)
                .line(line.get(lang))
                .on_press(on(Msg::Read(read)))
                .into()
        });
        s = s
            .push(ui::choices(
                look,
                words::agents_read(lang, looks.name),
                reads,
            ))
            .push_maybe(self.refused(looks, Under::Read));
        if rights.agents_read != AgentsRead::Nothing {
            s = s
                .push(self.does(looks, rights))
                .push_maybe(self.refused(looks, Under::Do));
        }
        if rights.agents_read == AgentsRead::AllButSetApart {
            s = self.set_apart(s, looks, settings);
        }
        s
    }

    /// "Ce qu'ils peuvent faire": its two choices, and what no setting
    /// allows (`.note2`, 10 px under them).
    fn does<'a>(&self, looks: &Looks<'_>, rights: &AccountRights) -> Element<'a, Message> {
        let (look, lang) = (looks.look, looks.lang);
        let doing = rights.agents_do;
        let does = DOES.into_iter().map(|(agents_do, title, line)| {
            ui::choice(look, title.get(lang), doing == agents_do)
                .line(line.get(lang))
                .on_press(on(Msg::Do(agents_do)))
                .into()
        });
        column![
            ui::choices(look, words::AGENTS_DO.get(lang), does),
            note2(look, words::NEVER.get(lang)),
        ]
        .spacing(10)
        .into()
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
        top = top.push(Space::new().width(Length::Fill));
        if !looks.gmail {
            top = top.push(
                ui::link(look, state::action::EDIT_SERVERS.get(lang))
                    .on_press(on(Msg::EditServers)),
            );
        }
        top = top.push(
            ui::link(look, state::action::SIGN_IN_AGAIN.get(lang)).on_press(on(Msg::Reconnect)),
        );
        // A plain server's: its servers first (opening.md section 3.3).
        let mut line = String::new();
        if !looks.gmail {
            if let Some(imap) = &settings.server {
                line.push_str(imap.strip_suffix(":993").unwrap_or(imap));
                line.push_str(" · ");
            }
            if !settings.smtp.is_empty() {
                line.push_str(&settings.smtp);
                line.push_str(" · ");
            }
        }
        line.push_str(sign_in_words(settings, looks.gmail).get(lang));
        if let Some((messages, bytes)) = self.size {
            line.push_str(" · ");
            line.push_str(&add::mails_size(lang, messages, bytes));
        }
        // A plain server's line is long: it wraps, as the mockup's.
        column![
            top,
            iced::widget::text(line)
                .size(13.0)
                .line_height(1.45)
                .font(fonts::MANROPE)
                .color(t.text2)
        ]
        .spacing(4)
        .into()
    }

    /// With "Tout, sauf ce qui n’est pas pour les agents": the two checks,
    /// the senders, the count by reason and "Voir lesquelles".
    fn set_apart<'a>(
        &'a self,
        mut s: Sheet<'a, Message>,
        looks: &Looks<'_>,
        settings: &'a AccountSettings,
    ) -> Sheet<'a, Message> {
        let (look, lang) = (looks.look, looks.lang);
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
        s = s.push_maybe(self.refused(looks, Under::Apart));
        let mut senders = row![].spacing(6).align_y(Alignment::Center).extend(
            settings.set_apart_senders.iter().map(|sender| {
                ui::chip::removable(
                    look,
                    sender.clone(),
                    owl_words::composer::remove(lang, sender),
                    on(Msg::DropSender(sender.clone())),
                )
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
        s = s.push_maybe(self.refused(looks, Under::Senders));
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
        let here = leaves(lang, settings, looks.gmail);
        let copies = [
            ui::choice(look, words::KEEP.get(lang), keep)
                .line(words::KEEP_LINE.get(lang))
                .on_press(on(Msg::Keep(true)))
                .into(),
            ui::choice(look, words::ERASE.get(lang), !keep)
                .line(erase_line(lang, looks.gmail, &looks.size))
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
        s = s.push_maybe(self.refused(looks, Under::Step));
        let mut go = ui::button(look, words::remove_go(lang, looks.name)).danger();
        if !self.asking {
            go = go.on_press(on(Msg::RemoveNow));
        }
        s.action(ui::button(look, sheet::CANCEL.get(lang)).on_press(on(Msg::Back)))
            .action(go)
    }

    fn kept<'a>(&self, looks: &Looks<'_>, settings: &'a AccountSettings) -> Sheet<'a, Message> {
        let (look, lang) = (looks.look, looks.lang);
        let mut s = ui::sheet(look, words::kept_title(lang, looks.name));
        if self.size.is_some() {
            s = s.push(ui::paragraph(
                look,
                kept_said(lang, settings, looks.gmail, &looks.size),
            ));
        }
        s = s.push_maybe(self.refused(looks, Under::Step));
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

    /// "Les serveurs de <compte>": the three fields, tried before they are
    /// kept.
    fn servers_step<'a>(&'a self, looks: &Looks<'_>) -> Sheet<'a, Message> {
        let (look, lang) = (looks.look, looks.lang);
        let servers = &self.servers;
        let mut s = ui::sheet(look, words::servers_title(lang, looks.name))
            .push(
                ui::field(look, owl_words::add::IMAP_SERVER.get(lang), &servers.imap)
                    .id(ids::settings_imap())
                    .on_input(move |i| on(Msg::Imap(i))),
            )
            .push(
                ui::field(look, owl_words::add::SMTP_SERVER.get(lang), &servers.smtp)
                    .id(ids::settings_smtp())
                    .placeholder(owl_words::add::SERVERS_FOUND.get(lang))
                    .on_input(move |i| on(Msg::Smtp(i))),
            )
            .push(
                ui::field(look, owl_words::add::USER.get(lang), &servers.user)
                    .id(ids::settings_user())
                    .on_input(move |u| on(Msg::User(u)))
                    .on_submit(on(Msg::KeepServers)),
            );
        s = s.push_maybe(self.refused(looks, Under::Servers));
        let mut keep = ui::button(look, words::TRY_AND_KEEP.get(lang)).primary();
        let mut cancel = ui::button(look, sheet::CANCEL.get(lang));
        if !servers.trying {
            keep = keep.on_press(on(Msg::KeepServers));
            cancel = cancel.on_press(on(Msg::Back));
        }
        s.action(cancel).action(keep)
    }

    fn erasing<'a>(&self, looks: &Looks<'_>) -> Sheet<'a, Message> {
        let (look, lang) = (looks.look, looks.lang);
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
        s = s.push_maybe(self.refused(looks, Under::Step));
        let mut go = ui::button(look, words::ERASE_COPY.get(lang)).danger();
        if !self.asking {
            go = go.on_press(on(Msg::EraseNow));
        }
        s.action(ui::button(look, sheet::CANCEL.get(lang)).on_press(on(Msg::Back)))
            .action(go)
    }
}

/// What every step reads of the account.
struct Looks<'a> {
    look: Look,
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
        ui::fact(
            self.look,
            on_server_key(self.gmail).get(self.lang),
            words::NOTHING_DELETED.get(self.lang),
        )
        .tone(Tone::Safe)
    }
}

/// "Tous les comptes": what holds for each, whatever the part shown, a
/// strip each. The agents' switch; "Apparence", the window light or dark.
fn all_accounts<'a>(looks: &Looks<'_>, around: &Around<'_>) -> Element<'a, Message> {
    let (look, lang) = (looks.look, looks.lang);
    let switch = if around.agents_on {
        ui::strip(look, strip::Tone::Plain, words::AGENTS_ON.get(lang))
            .action(ui::button(look, words::CUT_ALL.get(lang)).on_press(on(Msg::Agents(false))))
    } else {
        ui::strip(look, strip::Tone::Cut, words::AGENTS_CUT.get(lang)).action(
            ui::button(look, words::PLUG_BACK.get(lang))
                .primary()
                .on_press(on(Msg::Agents(true))),
        )
    };
    let choices = APPEARANCES.map(|(appearance, words)| (words.get(lang).to_owned(), appearance));
    let appearance = ui::strip(look, strip::Tone::Plain, words::APPEARANCE.get(lang)).action(
        ui::seg(look, choices, &around.appearance, |appearance| {
            on(Msg::Appearance(appearance))
        }),
    );
    strip::strips(look, words::ALL_ACCOUNTS.get(lang), [switch, appearance])
}

/// A small line under what it qualifies (`.note2`).
fn note2<'a>(look: Look, words: impl Into<String>) -> Element<'a, Message> {
    ui::text(words.into())
        .size(12.5)
        .line_height(1.5)
        .font(fonts::MANROPE)
        .color(look.t.text2)
        .into()
}

/// "Ranger", where it puts a plain server's mail, where its sent mail's
/// copy goes and where its drafts live, once read (opening.md section
/// 3.3, writing.md section 8).
fn archive_in<'a>(
    looks: &Looks<'_>,
    folder: String,
    sent: Option<Option<String>>,
    drafts: Option<Option<String>>,
) -> Element<'a, Message> {
    let (look, lang) = (looks.look, looks.lang);
    let mut said = column![
        ui::text(words::ARCHIVE.get(lang))
            .size(12.5)
            .font(fonts::MANROPE_BOLD)
            .color(look.t.dim),
        note2(look, words::archive_in(lang, folder)),
    ];
    match sent {
        Some(Some(sent)) => said = said.push(note2(look, words::sent_in(lang, sent))),
        Some(None) => said = said.push(note2(look, words::SENT_NOWHERE.get(lang))),
        None => {}
    }
    match drafts {
        Some(Some(drafts)) => said = said.push(note2(look, words::drafts_in(lang, drafts))),
        Some(None) => said = said.push(note2(look, words::DRAFTS_HERE.get(lang))),
        None => {}
    }
    said.into()
}

/// "Dans Travail, 4 conversations ne sont pas pour les agents : …", and
/// "Voir lesquelles" when there are some.
fn counted<'a>(looks: &Looks<'_>, counts: &ApartCounts) -> Element<'a, Message> {
    let (look, lang) = (looks.look, looks.lang);
    let n = counts.conversations;
    let (head, said) = apart_said(lang, looks.name, counts);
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
                .on_press(on(Msg::SeeWhich)),
        );
    }
    ui::note(look, Kind::Plain, "").words(inside).into()
}
