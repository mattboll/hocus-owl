//! The settings sheet for screen readers, a step at a time as
//! [`Settings::view`] draws it: a modal dialog of its controls.

use owl_config::{Appearance, Provider};
use owl_link::{AccountRights, AccountSettings};
use owl_types::AgentsRead;
use owl_words::{Lang, account as account_words, number, settings as words, sheet, state};

use super::{
    APPEARANCES, At, DOES, Msg, PARTS, Part, READS, Settings, Under, apart_said, erase_line,
    kept_said, leaves, on, on_server_key, sign_in_words,
};
use crate::a11y::{Acts, Node, Role, join};
use crate::app::Message;
use crate::sheets::{
    Around, button_described, colours_described, field_described, note_described,
    presences_described,
};
use crate::sidebar;
use crate::states::AccountState;

/// "Apparence" for screen readers: its three choices, `chosen` checked.
fn appearance_described(lang: Lang, chosen: Appearance, acts: &mut Acts<Message>) -> Node {
    let mut group = Node::new(
        "settings:appearance",
        Role::RadioGroup,
        words::APPEARANCE.get(lang),
    );
    for (n, (appearance, title)) in APPEARANCES.into_iter().enumerate() {
        let choice = Node::new(
            format!("settings:appearance:{n}"),
            Role::RadioButton,
            title.get(lang),
        )
        .checked(chosen == appearance)
        .set(n + 1, APPEARANCES.len());
        group = group.child(acts.click(choice, on(Msg::Appearance(appearance))));
    }
    group
}

/// What every step says of the account.
struct Said<'a> {
    lang: Lang,
    rights: &'a AccountRights,
    settings: &'a AccountSettings,
    /// "Gmail" is said of a Gmail account only.
    gmail: bool,
    /// Its size on disk, in words; "…" until the daemon said it.
    size: String,
}

impl Said<'_> {
    fn name(&self) -> &str {
        self.rights.name.as_str()
    }

    /// "Sur Gmail" (or the server): nothing changes there.
    fn on_server(&self) -> Node {
        Node::new(
            "settings:server",
            Role::Label,
            join(&[
                on_server_key(self.gmail).get(self.lang),
                words::NOTHING_DELETED.get(self.lang),
            ]),
        )
    }
}

impl Settings {
    pub(in crate::sheets) fn accessible(
        &self,
        around: Around<'_>,
        acts: &mut Acts<Message>,
    ) -> Option<Node> {
        let rights = self.rights(around.accounts).or(self.held.as_deref())?;
        let settings = rights.settings.as_ref()?;
        let lang = around.lang;
        let said = Said {
            lang,
            rights,
            settings,
            gmail: settings.provider == Provider::Gmail,
            size: self
                .size
                .map(|(_, bytes)| number::size(lang, bytes))
                .unwrap_or_else(|| "…".to_owned()),
        };
        Some(match self.at {
            At::Settings => self.settings_described(&said, around, acts),
            At::Remove { keep } => self.removing_described(&said, keep, acts),
            At::Kept => self.kept_described(&said, acts),
            At::Erase => self.erasing_described(&said, acts),
            At::Servers => self.servers_described(&said, acts),
            At::Gmail | At::Html => self.signature_step_described(&said, acts),
        })
    }

    /// The refusal said under what was asked, if any.
    fn refused_described(&self, under: Under) -> Option<Node> {
        let (at, words) = self.refusal.as_ref()?;
        (*at == under).then(|| note_described("settings:refusal", words.clone()))
    }

    /// `dialog` with the refusal said under what was asked, if any.
    fn with_refused(&self, dialog: Node, under: Under) -> Node {
        match self.refused_described(under) {
            Some(note) => dialog.child(note),
            None => dialog,
        }
    }

    /// A step's button, shown disabled while its answer is awaited.
    fn can(&self, msg: Msg) -> Option<Message> {
        (!self.asking).then(|| on(msg))
    }

    fn settings_described(
        &self,
        said: &Said<'_>,
        around: Around<'_>,
        acts: &mut Acts<Message>,
    ) -> Node {
        let Said {
            lang,
            rights,
            settings,
            gmail,
            ..
        } = *said;
        let name = said.name();
        let state = around.states.get(&rights.id).map(|sync| {
            AccountState::of(sync, &around.clock)
                .pill(&sidebar::said(lang, rights))
                .1
        });
        let imap = settings.server.as_deref().unwrap_or_default();
        let servers: [&str; 2] = if gmail {
            ["", ""]
        } else {
            [imap.strip_suffix(":993").unwrap_or(imap), &settings.smtp]
        };
        let mut d = Node::new("settings", Role::Dialog, words::title(lang, name)).child(Node::new(
            "settings:connection",
            Role::Label,
            join(&[
                &settings.address,
                state.as_deref().unwrap_or_default(),
                servers[0],
                servers[1],
                sign_in_words(settings, gmail).get(lang),
            ]),
        ));
        if !gmail {
            d = d.child(button_described(
                acts,
                "settings:servers",
                state::action::EDIT_SERVERS.get(lang),
                Some(on(Msg::EditServers)),
            ));
        }
        d = d.child(button_described(
            acts,
            "settings:reconnect",
            state::action::SIGN_IN_AGAIN.get(lang),
            Some(on(Msg::Reconnect)),
        ));
        // The parts, the one shown selected; then what it holds, named
        // as it is.
        let mut parts = Node::new("settings:parts", Role::TabList, words::title(lang, name));
        let mut shown = "";
        for (n, (part, title)) in PARTS.into_iter().enumerate() {
            let title = title.get(lang);
            if part == self.part {
                shown = title;
            }
            let tab = Node::new(format!("settings:part:{n}"), Role::Tab, title)
                .selected(part == self.part)
                .set(n + 1, PARTS.len());
            parts = parts.child(acts.click(tab, on(Msg::Part(part))));
        }
        let panel = Node::new("settings:part", Role::TabPanel, shown);
        let panel = match self.part {
            Part::Account => self.account_described(panel, said, acts),
            Part::Writing => self.writing_described(panel, said, around, acts),
            Part::Agents => self.agents_described(panel, said, acts),
        };
        let (agents, button, on_switch) = if around.agents_on {
            (words::AGENTS_ON, words::CUT_ALL, false)
        } else {
            (words::AGENTS_CUT, words::PLUG_BACK, true)
        };
        let all = Node::new(
            "settings:all-accounts",
            Role::Group,
            words::ALL_ACCOUNTS.get(lang),
        )
        .child(Node::new("settings:agents", Role::Label, agents.get(lang)))
        .child(button_described(
            acts,
            "settings:switch",
            button.get(lang),
            Some(on(Msg::Agents(on_switch))),
        ))
        .child(appearance_described(lang, around.appearance, acts));
        self.with_refused(d.child(parts).child(panel).child(all), Under::AllAccounts)
            .child(button_described(
                acts,
                "settings:close",
                sheet::CLOSE.get(lang),
                Some(on(Msg::Done)),
            ))
    }

    /// "Le compte", as [`Settings::account_part`] draws it.
    fn account_described(&self, mut d: Node, said: &Said<'_>, acts: &mut Acts<Message>) -> Node {
        let Said { lang, settings, .. } = *said;
        d = d
            .child(field_described(
                "settings:name",
                account_words::NAME.get(lang),
                &self.name,
                false,
            ))
            .child(colours_described(
                lang,
                "settings",
                &settings.colour,
                |c| on(Msg::Colour(c)),
                acts,
            ))
            .child(presences_described(
                lang,
                "settings",
                settings.presence,
                |p| on(Msg::Presence(p)),
                acts,
            ));
        d = self.with_refused(d, Under::Account);
        if let Some(folder) = self.archive_folder(settings) {
            let sent = match self.sent_folder(settings) {
                Some(Some(sent)) => words::sent_in(lang, sent),
                Some(None) => words::SENT_NOWHERE.get(lang).to_owned(),
                None => String::new(),
            };
            let drafts = match self.drafts_folder(settings) {
                Some(Some(drafts)) => words::drafts_in(lang, drafts),
                Some(None) => words::DRAFTS_HERE.get(lang).to_owned(),
                None => String::new(),
            };
            d = d.child(Node::new(
                "settings:archive",
                Role::Label,
                join(&[
                    words::ARCHIVE.get(lang),
                    &words::archive_in(lang, folder),
                    &sent,
                    &drafts,
                ]),
            ));
        }
        d.child(Node::new(
            "settings:remove-why",
            Role::Label,
            words::remove(lang, said.name()),
        ))
        .child(button_described(
            acts,
            "settings:remove",
            words::REMOVE_BUTTON.get(lang),
            Some(on(Msg::Remove)),
        ))
    }

    /// "Écrire", as [`Settings::writing_part`] draws it.
    fn writing_described(
        &self,
        mut d: Node,
        said: &Said<'_>,
        around: Around<'_>,
        acts: &mut Acts<Message>,
    ) -> Node {
        let Said {
            lang,
            settings,
            gmail,
            ..
        } = *said;
        d = d.child(self.addresses_described(lang, &around.clock, settings, acts));
        d = self.with_refused(d, Under::Addresses);
        d = d.child(field_described(
            "settings:display-name",
            words::DISPLAY_NAME.get(lang),
            &self.display_name,
            false,
        ));
        // A text signature is written in its field; a kept one (HTML, an
        // image) is shown, not written.
        if self.signature_written() {
            d = d.child(
                field_described(
                    "settings:signature",
                    words::SIGNATURE.get(lang),
                    &self.signature.text(),
                    false,
                )
                .describe(words::SIGNATURE_LINE.get(lang)),
            );
        }
        let idle = self.signature_idle();
        d = d
            .child(button_described(
                acts,
                "settings:signature-gmail",
                words::SIG_FROM_GMAIL.get(lang),
                (gmail && idle).then(|| on(Msg::Sig(super::SigMsg::FromGmail))),
            ))
            .child(button_described(
                acts,
                "settings:signature-image",
                words::SIG_IMAGE.get(lang),
                idle.then(|| on(Msg::Sig(super::SigMsg::Image))),
            ))
            .child(button_described(
                acts,
                "settings:signature-html",
                words::SIG_HTML.get(lang),
                idle.then(|| on(Msg::Sig(super::SigMsg::Html))),
            ));
        self.with_refused(d, Under::Writing)
    }

    /// "Les agents", as [`Settings::agents_part`] draws it.
    fn agents_described(&self, mut d: Node, said: &Said<'_>, acts: &mut Acts<Message>) -> Node {
        let Said {
            lang,
            rights,
            settings,
            ..
        } = *said;
        let name = said.name();
        let mut reads = Node::new(
            "settings:read",
            Role::RadioGroup,
            words::agents_read(lang, name),
        );
        for (n, (read, title, line)) in READS.into_iter().enumerate() {
            let card = Node::new(
                format!("settings:read:{n}"),
                Role::RadioButton,
                title.get(lang),
            )
            .describe(line.get(lang))
            .checked(rights.agents_read == read)
            .set(n + 1, READS.len());
            reads = reads.child(acts.click(card, on(Msg::Read(read))));
        }
        d = self.with_refused(d.child(reads), Under::Read);
        if rights.agents_read != AgentsRead::Nothing {
            let mut does = Node::new("settings:do", Role::RadioGroup, words::AGENTS_DO.get(lang));
            let doing = rights.agents_do;
            for (n, (agents_do, title, line)) in DOES.into_iter().enumerate() {
                let card = Node::new(
                    format!("settings:do:{n}"),
                    Role::RadioButton,
                    title.get(lang),
                )
                .describe(line.get(lang))
                .checked(doing == agents_do)
                .set(n + 1, DOES.len());
                does = does.child(acts.click(card, on(Msg::Do(agents_do))));
            }
            d = d.child(does).child(Node::new(
                "settings:never",
                Role::Label,
                words::NEVER.get(lang),
            ));
            d = self.with_refused(d, Under::Do);
        }
        if rights.agents_read == AgentsRead::AllButSetApart {
            d = d.child(self.set_apart_described(lang, name, settings, acts));
            d = self.with_refused(d, Under::Apart);
            d = self.with_refused(d, Under::Senders);
        }
        d
    }

    fn removing_described(&self, said: &Said<'_>, keep: bool, acts: &mut Acts<Message>) -> Node {
        let Said {
            lang,
            settings,
            gmail,
            ..
        } = *said;
        let name = said.name();
        let size = said.size.as_str();
        let keep_card = Node::new("settings:keep", Role::RadioButton, words::KEEP.get(lang))
            .describe(words::KEEP_LINE.get(lang))
            .checked(keep)
            .set(1, 2);
        let erase_card = Node::new("settings:erase", Role::RadioButton, words::ERASE.get(lang))
            .describe(erase_line(lang, gmail, size))
            .checked(!keep)
            .set(2, 2);
        let d = Node::new("settings", Role::Dialog, words::remove_title(lang, name))
            .child(said.on_server())
            .child(Node::new(
                "settings:here",
                Role::Label,
                join(&[
                    words::THIS_COMPUTER.get(lang),
                    &leaves(lang, settings, gmail),
                ]),
            ))
            .child(
                Node::new(
                    "settings:copy",
                    Role::RadioGroup,
                    words::its_copy(lang, words::ItsCopy { name, size }),
                )
                .child(acts.click(keep_card, on(Msg::Keep(true))))
                .child(acts.click(erase_card, on(Msg::Keep(false)))),
            );
        self.with_refused(d, Under::Step)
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
                self.can(Msg::RemoveNow),
            ))
    }

    fn kept_described(&self, said: &Said<'_>, acts: &mut Acts<Message>) -> Node {
        let lang = said.lang;
        let mut d = Node::new(
            "settings",
            Role::Dialog,
            words::kept_title(lang, said.name()),
        );
        if self.size.is_some() {
            d = d.child(Node::new(
                "settings:kept",
                Role::Label,
                kept_said(lang, said.settings, said.gmail, &said.size),
            ));
        }
        self.with_refused(d, Under::Step)
            .child(button_described(
                acts,
                "settings:reconnect",
                words::RECONNECT.get(lang),
                self.can(Msg::Reconnect),
            ))
            .child(button_described(
                acts,
                "settings:erase-copy",
                words::ERASE_COPY.get(lang),
                self.can(Msg::Erase),
            ))
            .child(button_described(
                acts,
                "settings:close",
                sheet::CLOSE.get(lang),
                Some(on(Msg::Done)),
            ))
    }

    /// "Les serveurs de <compte>": its three fields, tried before they are
    /// kept.
    fn servers_described(&self, said: &Said<'_>, acts: &mut Acts<Message>) -> Node {
        let lang = said.lang;
        let servers = &self.servers;
        let d = Node::new(
            "settings",
            Role::Dialog,
            words::servers_title(lang, said.name()),
        )
        .child(field_described(
            "settings:imap",
            owl_words::add::IMAP_SERVER.get(lang),
            &servers.imap,
            false,
        ))
        .child(field_described(
            "settings:smtp",
            owl_words::add::SMTP_SERVER.get(lang),
            &servers.smtp,
            false,
        ))
        .child(field_described(
            "settings:user",
            owl_words::add::USER.get(lang),
            &servers.user,
            false,
        ));
        let idle = |msg| (!servers.trying).then(|| on(msg));
        self.with_refused(d, Under::Servers)
            .child(button_described(
                acts,
                "settings:cancel",
                sheet::CANCEL.get(lang),
                idle(Msg::Back),
            ))
            .child(button_described(
                acts,
                "settings:keep-servers",
                words::TRY_AND_KEEP.get(lang),
                idle(Msg::KeepServers),
            ))
    }

    /// "Ta signature sur Gmail", "Coller du HTML".
    fn signature_step_described(&self, said: &Said<'_>, acts: &mut Acts<Message>) -> Node {
        let lang = said.lang;
        let title = if self.at == At::Gmail {
            words::SIG_GMAIL_TITLE
        } else {
            words::SIG_HTML_TITLE
        };
        Node::new("settings", Role::Dialog, title.get(lang))
            .child(button_described(
                acts,
                "settings:cancel",
                sheet::CANCEL.get(lang),
                Some(on(Msg::Back)),
            ))
            .child(button_described(
                acts,
                "settings:keep-signature",
                words::SIG_KEEP.get(lang),
                Some(on(Msg::Sig(super::SigMsg::Keep))),
            ))
    }

    fn erasing_described(&self, said: &Said<'_>, acts: &mut Acts<Message>) -> Node {
        let lang = said.lang;
        let d = Node::new(
            "settings",
            Role::Dialog,
            words::erase_title(lang, said.name()),
        )
        .child(said.on_server())
        .child(Node::new(
            "settings:here",
            Role::Label,
            join(&[
                words::THIS_COMPUTER.get(lang),
                &words::erased_here(lang, &said.size),
            ]),
        ));
        self.with_refused(d, Under::Step)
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
                self.can(Msg::EraseNow),
            ))
    }
    /// "Pas pour les agents": the two checks, the senders (each
    /// removable), the field for another, the counts and "Voir
    /// lesquelles".
    fn set_apart_described(
        &self,
        lang: Lang,
        name: &str,
        settings: &AccountSettings,
        acts: &mut Acts<Message>,
    ) -> Node {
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
            let (_, said) = apart_said(lang, name, counts);
            group = group.child(Node::new("settings:counted", Role::Label, said));
            if counts.conversations > 0 {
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
