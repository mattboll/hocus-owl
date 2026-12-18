//! "Tes adresses" (richer-writing.md section 3; S43): the account's own
//! address, the aliases it keeps, and on Gmail those found in Envoyés
//! with how many mails and the newest; "Proposer" puts one in De, "Par
//! défaut" writes a new message from it, "Ajouter une adresse…" types one
//! (on Gmail, at Google's domains only, then checked by a mail he sends
//! himself). The address picked is the one whose name and signature the
//! sheet below edits (choice 1).

use iced::widget::{column, row};
use iced::{Alignment, Element};
use owl_config::{AddressState, Provider, SendAddress};
use owl_link::AccountSettings;
use owl_store::SentFrom;
use owl_types::same_identity;
use owl_words::{Lang, settings as words};

use super::{Leave, Msg, Settings, Under, on, signature::Sig};
use crate::a11y::{Acts, Node, Role};
use crate::app::Message;
use crate::clock::Clock;
use crate::composer::Open;
use crate::sheets::{Effect, Setting, button_described, field_described, ids};
use crate::theme::Look;
use crate::ui::{self, address_card::tag};

/// The list's part of the sheet.
pub(super) struct Addresses {
    /// The address whose name and signature the sheet shows, lower case.
    picked: String,
    /// What Gmail sent from, once read.
    found: Option<Vec<SentFrom>>,
    /// "Ajouter une adresse…": what is typed.
    adding: Option<String>,
    /// Asked to be checked: the message from it opens once kept.
    verifying: Option<String>,
}

impl Addresses {
    pub(super) fn new(settings: &AccountSettings) -> Addresses {
        Addresses {
            picked: settings.address.trim().to_lowercase(),
            found: None,
            adding: None,
            verifying: None,
        }
    }

    /// What Gmail sent from, read at once: a plain server lists nothing.
    pub(super) fn read(&self, account: &owl_types::AccountId, s: &AccountSettings) -> Effect {
        match s.provider {
            Provider::Gmail => Effect::FoundAliases(account.clone(), s.address.clone()),
            _ => Effect::None,
        }
    }

    pub(super) fn picked(&self) -> &str {
        &self.picked
    }
}

/// One row of the list, as drawn and described.
struct Row<'s> {
    address: &'s str,
    name: &'s str,
    own: bool,
    /// Kept in the configuration: "Proposer" on.
    kept: Option<&'s SendAddress>,
    found: Option<&'s SentFrom>,
}

fn alias<'s>(s: &'s AccountSettings, address: &str) -> Option<&'s SendAddress> {
    s.addresses
        .iter()
        .find(|a| a.address.eq_ignore_ascii_case(address.trim()))
}

fn is_own(s: &AccountSettings, address: &str) -> bool {
    same_identity(address, &s.address)
}

/// The name mail from `address` carries: an alias's own, else the
/// account's.
pub(super) fn name_of<'s>(s: &'s AccountSettings, address: &str) -> &'s str {
    alias(s, address)
        .map(|a| a.name.trim())
        .filter(|n| !n.is_empty())
        .unwrap_or(s.display_name.trim())
}

/// The plain signature of `address`: an alias's own, else the account's
/// (choice 1).
pub(super) fn signature_of<'s>(s: &'s AccountSettings, address: &str) -> &'s str {
    alias(s, address)
        .map(|a| a.signature.as_str())
        .filter(|t| !t.trim().is_empty())
        .unwrap_or(&s.signature)
}

/// Whether `address` has no signature of its own and takes the account's.
pub(super) fn signs_as_account(s: &AccountSettings, address: &str) -> bool {
    !is_own(s, address) && alias(s, address).is_none_or(|a| a.signature.trim().is_empty())
}

/// The domain a Gmail account's aliases are at, for the refusal's words.
fn google_domain(own: &str) -> String {
    let domain = own
        .rsplit_once('@')
        .map(|(_, d)| d.to_ascii_lowercase())
        .unwrap_or_default();
    match domain.as_str() {
        "googlemail.com" => "gmail.com".to_owned(),
        _ => domain,
    }
}

impl Settings {
    /// The list's rows: its own address, those kept, then those found and
    /// not kept, the most sent from first.
    fn rows<'s>(&'s self, s: &'s AccountSettings) -> Vec<Row<'s>> {
        let found = self.addresses.found.as_deref().unwrap_or_default();
        let found_of = |a: &str| found.iter().find(|f| f.address.eq_ignore_ascii_case(a));
        let mut rows = vec![Row {
            address: s.address.trim(),
            name: s.display_name.trim(),
            own: true,
            kept: None,
            found: None,
        }];
        rows.extend(s.addresses.iter().map(|a| Row {
            address: &a.address,
            name: name_of(s, &a.address),
            own: false,
            kept: Some(a),
            found: found_of(&a.address),
        }));
        rows.extend(
            found
                .iter()
                .filter(|f| alias(s, &f.address).is_none() && !is_own(s, &f.address))
                .map(|f| Row {
                    address: &f.address,
                    name: f.name.as_deref().unwrap_or(s.display_name.trim()),
                    own: false,
                    kept: None,
                    found: Some(f),
                }),
        );
        rows
    }

    /// Whether the address is the one a new message is written from.
    fn is_default(s: &AccountSettings, row: &Row<'_>) -> bool {
        let alias_default = s
            .addresses
            .iter()
            .any(|a| a.default && a.state == AddressState::Offered);
        match row.kept {
            None => row.own && !alias_default,
            Some(a) => a.default && a.state == AddressState::Offered,
        }
    }

    /// What is known of an address, in one line.
    fn line(lang: Lang, clock: &Clock, s: &AccountSettings, row: &Row<'_>, said: bool) -> String {
        let mut line = match (row.own, row.kept.map(|a| a.state), row.found) {
            (true, _, _) => words::ADDRESS_OWN.get(lang).to_owned(),
            (_, Some(AddressState::Rewritten), _) => {
                return words::address_rewritten(lang, s.address.trim());
            }
            (_, Some(AddressState::Checking), _) => words::ADDRESS_CHECKING.get(lang).to_owned(),
            (_, _, Some(found)) => {
                let at = clock.local(found.newest);
                let date = owl_words::when::day(lang, at.day, clock.today());
                words::address_found(
                    lang,
                    words::AddressFound {
                        n: u64::from(found.count),
                        date: &date,
                    },
                )
            }
            _ => words::ADDRESS_TYPED.get(lang).to_owned(),
        };
        // Drawn as a tag; said to screen readers in the line.
        if said && Self::is_default(s, row) {
            line = format!("{line}, {}", words::ADDRESS_DEFAULT.get(lang));
        }
        line
    }

    /// The name and the signature fields as `address` has them.
    pub(super) fn load_picked(&mut self, s: &AccountSettings, address: String) {
        self.display_name = name_of(s, &address).to_owned();
        self.signature = iced::widget::text_editor::Content::with_text(signature_of(s, &address));
        self.sig = Sig::of(address.clone());
        self.addresses.picked = address;
    }

    /// Back to its own address when the one picked is no longer kept.
    pub(super) fn keep_picked(&mut self, s: &AccountSettings) -> Effect {
        let picked = self.addresses.picked.clone();
        if is_own(s, &picked) || alias(s, &picked).is_some() {
            return Effect::None;
        }
        self.load_picked(s, s.address.trim().to_lowercase());
        self.sig.read(&self.account)
    }

    pub(super) fn picks_own(&self, s: &AccountSettings) -> bool {
        is_own(s, &self.addresses.picked)
    }

    /// The list with `change` made to it.
    fn with(&self, s: &AccountSettings, change: impl FnOnce(&mut Vec<SendAddress>)) -> Setting {
        let mut list = s.addresses.clone();
        change(&mut list);
        Setting::Addresses(list)
    }

    /// The picked alias's name and signature as typed, when they changed:
    /// the account's own kept empty, so that it follows the account's.
    pub(super) fn typed_alias(&self, s: &AccountSettings) -> Option<Setting> {
        let address = self.addresses.picked.clone();
        alias(s, &address)?;
        let name = self.typed_display_name(s);
        let signature = self.typed_signature(s);
        if name.is_none() && signature.is_none() {
            return None;
        }
        Some(self.with(s, |list| {
            if let Some(a) = list
                .iter_mut()
                .find(|a| a.address.eq_ignore_ascii_case(&address))
            {
                if let Some(name) = name {
                    a.name = if name == s.display_name.trim() {
                        String::new()
                    } else {
                        name
                    };
                }
                if let Some(text) = signature {
                    a.signature = if text == s.signature {
                        String::new()
                    } else {
                        text
                    };
                }
            }
        }))
    }

    /// A gesture on the list.
    pub(super) fn addresses_update(
        &mut self,
        msg: Msg,
        s: &AccountSettings,
        ctx: &crate::sheets::Ctx<'_>,
    ) -> Effect {
        let gmail = s.provider == Provider::Gmail;
        match msg {
            Msg::PickAddress(address) => {
                let address = address.trim().to_lowercase();
                if address == self.addresses.picked
                    || !(is_own(s, &address) || alias(s, &address).is_some())
                {
                    return Effect::None;
                }
                // What was typed for the one shown is kept first.
                let typed = self.typed_fields(s);
                self.load_picked(s, address);
                let read = self.sig.read(&self.account);
                Effect::Many(vec![self.go_on(Leave::Stay, typed, ctx), read])
            }
            Msg::Propose(address, on) => {
                let found = self
                    .addresses
                    .found
                    .as_deref()
                    .unwrap_or_default()
                    .iter()
                    .find(|f| f.address.eq_ignore_ascii_case(&address))
                    .and_then(|f| f.name.clone());
                let setting = self.with(s, |list| {
                    list.retain(|a| !a.address.eq_ignore_ascii_case(&address));
                    if on {
                        list.push(SendAddress {
                            address: address.clone(),
                            name: found.unwrap_or_default(),
                            signature: String::new(),
                            default: false,
                            state: AddressState::Offered,
                        });
                    }
                });
                self.ask(setting)
            }
            Msg::DefaultFrom(address) => {
                let setting = self.with(s, |list| {
                    for a in list.iter_mut() {
                        a.default = a.address.eq_ignore_ascii_case(&address);
                    }
                });
                self.ask(setting)
            }
            Msg::AddAddress => {
                self.addresses.adding = Some(String::new());
                self.drop_refusal(Under::Addresses);
                Effect::None
            }
            Msg::NewAddress(typed) => {
                self.addresses.adding = Some(typed);
                self.drop_refusal(Under::Addresses);
                Effect::None
            }
            Msg::KeepAddress => {
                let Some(typed) = self.addresses.adding.as_deref() else {
                    return Effect::None;
                };
                let typed = typed.trim().to_lowercase();
                if typed.is_empty() {
                    return Effect::None;
                }
                let lang = ctx.lang;
                if !owl_types::address::valid(&typed) {
                    self.refusal = Some((Under::Addresses, words::address_not_one(lang, &typed)));
                    return Effect::None;
                }
                let found = self
                    .addresses
                    .found
                    .as_deref()
                    .unwrap_or_default()
                    .iter()
                    .any(|f| f.address.eq_ignore_ascii_case(&typed));
                if gmail && !owl_types::address::google_send_as(&s.address, &typed, found) {
                    let domain = google_domain(&s.address);
                    // A Workspace's other domains are known only by Gmail
                    // sending from them (section 3.1).
                    let words = if domain == "gmail.com" {
                        words::address_other_provider(lang, &domain)
                    } else {
                        words::address_not_found(lang, &domain)
                    };
                    self.refusal = Some((Under::Addresses, words));
                    return Effect::None;
                }
                if is_own(s, &typed) || alias(s, &typed).is_some() {
                    self.addresses.adding = None;
                    return Effect::None;
                }
                if gmail {
                    self.addresses.verifying = Some(typed.clone());
                }
                let setting = self.with(s, |list| {
                    list.push(SendAddress {
                        address: typed,
                        name: String::new(),
                        signature: String::new(),
                        default: false,
                        // Gmail's is offered once its own mail keeps its
                        // From; a plain server's as typed (section 3.4).
                        state: if gmail {
                            AddressState::Checking
                        } else {
                            AddressState::Offered
                        },
                    });
                });
                self.ask(setting)
            }
            Msg::Verify(address) if gmail => {
                self.addresses.verifying = Some(address.to_lowercase());
                let setting = self.with(s, |list| {
                    if let Some(a) = list
                        .iter_mut()
                        .find(|a| a.address.eq_ignore_ascii_case(&address))
                    {
                        a.state = AddressState::Checking;
                    }
                });
                self.ask(setting)
            }
            _ => Effect::None,
        }
    }

    fn drop_refusal(&mut self, under: Under) {
        if self.refusal.as_ref().is_some_and(|(p, _)| *p == under) {
            self.refusal = None;
        }
    }

    /// The list kept by the background process: the field typed in
    /// closes; an address asked to be checked opens a message from it to
    /// the account's own, once what was typed is taken.
    pub(super) fn addresses_kept(
        &mut self,
        kept: Option<&AccountSettings>,
        ctx: &crate::sheets::Ctx<'_>,
    ) -> Effect {
        self.addresses.adding = None;
        let Some(address) = self.addresses.verifying.take() else {
            return Effect::None;
        };
        let checking = kept
            .and_then(|s| alias(s, &address))
            .is_some_and(|a| a.state == AddressState::Checking);
        if checking {
            self.leave(Leave::Write(address), ctx)
        } else {
            Effect::None
        }
    }

    pub(super) fn addresses_refused(&mut self) {
        self.addresses.verifying = None;
    }

    /// The message that checks `address`: from it, to the account's own.
    pub(super) fn verify_open(&self, s: &AccountSettings, address: String) -> Effect {
        let to = format!("mailto:{}", s.address.trim());
        Effect::Write(Box::new(Open {
            from: Some(address),
            ..Open::mailto(self.account.clone(), to, false)
        }))
    }

    pub(super) fn found_aliases(&mut self, found: Vec<SentFrom>) {
        self.addresses.found = Some(found);
    }

    /// "Tes adresses", drawn.
    pub(super) fn addresses_part<'a>(
        &'a self,
        look: Look,
        lang: Lang,
        clock: &Clock,
        s: &'a AccountSettings,
    ) -> Element<'a, Message> {
        let gmail = s.provider == Provider::Gmail;
        let mut list = column![].spacing(6);
        let mut picked_row = None;
        for row in self.rows(s) {
            let picked = row.address.eq_ignore_ascii_case(&self.addresses.picked);
            let pickable = row.own || row.kept.is_some();
            let mut card = ui::address_card(
                look,
                row.name,
                row.address,
                Self::line(lang, clock, s, &row, false),
            )
            .picked(picked);
            if pickable {
                card = card.on_pick(on(Msg::PickAddress(row.address.to_owned())));
            }
            if Self::is_default(s, &row) {
                card = card.push(tag(look, words::ADDRESS_DEFAULT.get(lang)));
            }
            if !row.own {
                card = card.push(ui::switch(
                    look,
                    words::ADDRESS_PROPOSE.get(lang),
                    row.kept.is_some(),
                    on(Msg::Propose(row.address.to_owned(), row.kept.is_none())),
                ));
            }
            if picked {
                picked_row = Some((row.own, row.kept.cloned(), Self::is_default(s, &row)));
            }
            list = list.push(card);
        }
        // The picked address's gestures: "Par défaut", "Vérifier…".
        let mut acts = row![].spacing(8).align_y(Alignment::Center);
        let mut any = false;
        if let Some((own, kept, default)) = picked_row {
            let offered = own
                || kept
                    .as_ref()
                    .is_some_and(|a| a.state == AddressState::Offered);
            if offered && !default {
                any = true;
                acts = acts.push(
                    ui::button(look, words::ADDRESS_MAKE_DEFAULT.get(lang))
                        .small()
                        .on_press(on(Msg::DefaultFrom(self.addresses.picked.clone()))),
                );
            }
            if gmail && kept.is_some_and(|a| a.state != AddressState::Offered) {
                any = true;
                acts = acts.push(
                    ui::button(look, words::ADDRESS_VERIFY.get(lang))
                        .small()
                        .on_press(on(Msg::Verify(self.addresses.picked.clone()))),
                );
            }
        }
        if any {
            list = list.push(acts);
        }
        let adding = match &self.addresses.adding {
            Some(typed) => {
                let keep = if gmail {
                    words::ADDRESS_VERIFY.get(lang)
                } else {
                    words::ADDRESS_ADD_NOW.get(lang)
                };
                Some(
                    row![
                        ui::field(look, words::ADDRESS_FIELD.get(lang), typed)
                            .id(ids::new_address())
                            .on_input(|t| on(Msg::NewAddress(t)))
                            .on_submit(on(Msg::KeepAddress)),
                        ui::button(look, keep)
                            .primary()
                            .on_press(on(Msg::KeepAddress)),
                    ]
                    .spacing(8)
                    .align_y(Alignment::End),
                )
            }
            None => {
                list = list.push(
                    ui::button(look, words::ADDRESS_ADD.get(lang))
                        .small()
                        .icon(ui::Icon::Plus)
                        .on_press(on(Msg::AddAddress)),
                );
                None
            }
        };
        column![ui::labelled(look, words::ADDRESSES.get(lang), list)]
            .push(adding)
            .spacing(8)
            .into()
    }

    /// "Tes adresses", for screen readers.
    pub(super) fn addresses_described(
        &self,
        lang: Lang,
        clock: &Clock,
        s: &AccountSettings,
        acts: &mut Acts<Message>,
    ) -> Node {
        let gmail = s.provider == Provider::Gmail;
        let mut group = Node::new(
            "settings:addresses",
            Role::Group,
            words::ADDRESSES.get(lang),
        );
        for (n, row) in self.rows(s).into_iter().enumerate() {
            let picked = row.address.eq_ignore_ascii_case(&self.addresses.picked);
            let line = Self::line(lang, clock, s, &row, true);
            let mut card = Node::new(
                format!("settings:address:{n}"),
                Role::ToggleButton,
                format!("{} {}", row.name, row.address),
            )
            .describe(line)
            .checked(picked);
            if row.own || row.kept.is_some() {
                card = acts.click(card, on(Msg::PickAddress(row.address.to_owned())));
            }
            group = group.child(card);
            if !row.own {
                let switch = Node::new(
                    format!("settings:address:{n}:propose"),
                    Role::Switch,
                    format!("{} {}", words::ADDRESS_PROPOSE.get(lang), row.address),
                )
                .checked(row.kept.is_some());
                group = group.child(acts.click(
                    switch,
                    on(Msg::Propose(row.address.to_owned(), row.kept.is_none())),
                ));
            }
        }
        match &self.addresses.adding {
            Some(typed) => {
                let keep = if gmail {
                    words::ADDRESS_VERIFY.get(lang)
                } else {
                    words::ADDRESS_ADD_NOW.get(lang)
                };
                group = group
                    .child(field_described(
                        "settings:new-address",
                        words::ADDRESS_FIELD.get(lang),
                        typed,
                        false,
                    ))
                    .child(button_described(
                        acts,
                        "settings:keep-address",
                        keep,
                        Some(on(Msg::KeepAddress)),
                    ));
            }
            None => {
                group = group.child(button_described(
                    acts,
                    "settings:add-address",
                    words::ADDRESS_ADD.get(lang),
                    Some(on(Msg::AddAddress)),
                ));
            }
        }
        group
    }
}
