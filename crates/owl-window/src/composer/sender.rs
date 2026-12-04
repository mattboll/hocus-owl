//! De among the account's addresses (richer-writing.md section 3.2; S43):
//! with more than one offered, a choice whose menu, "Écrire depuis
//! <compte>", lists this account's addresses only, its own first, each
//! with its name, "reçu ici" on the one the message answered was written
//! to. ↑ ↓ move in it, ↵ chooses, Échap closes it. Choosing asks the
//! background process, which saves the draft from it and answers its
//! signature: the block under the text is swapped.
//!
//! A draft from an address the account does not offer (written on the
//! phone) says so in one line: found in Envoyés, "la proposer ?"; else De
//! falls back to the default.

use iced::widget::{Space, container, row, text};
use iced::{Alignment, Element, Length, Task};
use owl_config::AddressState;
use owl_link::{AccountRights, AccountSettings, Person};
use owl_types::{AccountId, same_identity};
use owl_words::{Lang, composer as words};

use super::view::Cx;
use super::{Ctx, Draft, Msg, Spot};
use crate::fonts;
use crate::theme::Look;
use crate::ui::{self, composer as kit};

/// A From the account does not offer, said in one line.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum Offer {
    /// Gmail sent his mail from it: "la proposer ?".
    Found(String),
    /// Unknown, or at another provider: De fell back to the default.
    FellBack { was: String },
}

fn named(name: &str) -> Option<String> {
    let name = name.trim();
    (!name.is_empty()).then(|| name.to_owned())
}

fn own(s: &AccountSettings) -> Person {
    Person {
        name: named(&s.display_name),
        address: s.address.trim().to_owned(),
    }
}

fn alias(s: &AccountSettings, a: &owl_config::SendAddress) -> Person {
    Person {
        name: named(&a.name).or_else(|| named(&s.display_name)),
        address: a.address.trim().to_owned(),
    }
}

/// What De offers: the account's own address first, then the aliases in
/// the order the background process keeps them (by use).
pub fn offered(account: Option<&AccountRights>) -> Vec<Person> {
    let Some(s) = account.and_then(|a| a.settings.as_ref()) else {
        return Vec::new();
    };
    let mut list = vec![own(s)];
    list.extend(
        s.addresses
            .iter()
            .filter(|a| a.state == AddressState::Offered)
            .map(|a| alias(s, a)),
    );
    list
}

/// A new message's From: the alias marked "par défaut", else its own.
fn default_of(s: &AccountSettings) -> Person {
    s.addresses
        .iter()
        .find(|a| a.default && a.state == AddressState::Offered)
        .map_or_else(|| own(s), |a| alias(s, a))
}

/// Whether a draft goes from `address` without a word: its own, an
/// offered alias, or one checked by the mail he sends from it.
fn sends_from(s: &AccountSettings, address: &str) -> bool {
    same_identity(address, &s.address)
        || s.addresses.iter().any(|a| {
            a.address.eq_ignore_ascii_case(address.trim())
                && matches!(a.state, AddressState::Offered | AddressState::Checking)
        })
}

impl Draft {
    /// De is a choice among the account's addresses.
    pub fn picks_address(&self) -> bool {
        self.offered.len() > 1 && !self.link.as_ref().is_some_and(|l| l.sender.picks())
    }

    /// The menu opened on the address in use, or closed.
    pub(super) fn toggle_from_menu(&mut self) -> Task<Msg> {
        self.from_menu = match self.from_menu {
            Some(_) => None,
            None => Some(
                self.offered
                    .iter()
                    .position(|p| same_identity(&p.address, &self.from.address))
                    .unwrap_or(0),
            ),
        };
        self.focused = Some(Spot::From);
        iced::advanced::widget::operate(iced::advanced::widget::operation::focusable::unfocus())
    }

    /// ↑ or ↓ in the open menu.
    pub(super) fn step_from(&mut self, down: bool) {
        let last = self.offered.len().saturating_sub(1);
        if let Some(at) = &mut self.from_menu {
            *at = if down {
                (*at + 1).min(last)
            } else {
                at.saturating_sub(1)
            };
        }
    }

    /// The address ↵ chooses in the open menu.
    pub(super) fn highlighted_address(&self) -> Option<String> {
        let at = self.from_menu?;
        self.offered.get(at).map(|p| p.address.clone())
    }

    /// De set to `address`: the background process saves the draft from
    /// it and answers its signature.
    pub(super) fn send_from(
        &mut self,
        account: &AccountId,
        address: String,
        cx: &Ctx<'_>,
    ) -> Task<Msg> {
        self.from_menu = None;
        if same_identity(&address, &self.from.address) {
            return Task::none();
        }
        let Some(client) = cx.client.clone() else {
            return Task::none();
        };
        let (account, id, lock) = (account.clone(), self.id, self.lock.clone());
        Task::perform(
            async move {
                let _held = lock.lock().await;
                client
                    .draft_from(account, id, address)
                    .await
                    .map(Box::new)
                    .map_err(crate::words::problem)
            },
            move |answer| Msg::FromChanged {
                draft: id.0,
                answer,
            },
        )
    }

    /// De's answer: its name and address, the signature swapped; the text
    /// stays the composer's.
    pub(super) fn took_from(&mut self, answer: owl_link::DraftAnswer) {
        self.from = answer.from;
        self.signed = answer.fields.signed;
        self.signature = answer.signature;
        self.unsigned_last = false;
    }

    /// Opened from an address the account does not offer: what Gmail
    /// sent from is read first, to tell "la proposer ?" from a fallback.
    pub(super) fn check_from(&self, cx: &Ctx<'_>) -> Task<Msg> {
        let Some(s) = cx.account.and_then(|a| a.settings.as_ref()) else {
            return Task::none();
        };
        if sends_from(s, &self.from.address) {
            return Task::none();
        }
        let (own, draft) = (s.address.clone(), self.id.0);
        let gmail = s.provider == owl_config::Provider::Gmail;
        let Some(store) = cx.store.filter(|_| gmail) else {
            return Task::done(Msg::Found {
                draft,
                found: Vec::new(),
            });
        };
        let store = store.clone();
        let read = async move { store.read(move |r| r.found_aliases(&own)).await };
        Task::perform(read, move |found| Msg::Found {
            draft,
            found: found
                .map_err(|e| e.to_string())
                .and_then(|read| read.map_err(|e| e.to_string()))
                .map(|list| list.into_iter().map(|f| f.address).collect())
                .unwrap_or_else(|e| {
                    tracing::warn!(error = %e, "the addresses Gmail sent from not read");
                    Vec::new()
                }),
        })
    }

    /// What was found decides: offered in one line, or De falls back.
    pub(super) fn found(
        &mut self,
        account: &AccountId,
        found: &[String],
        cx: &Ctx<'_>,
    ) -> Task<Msg> {
        let Some(s) = cx.account.and_then(|a| a.settings.as_ref()) else {
            return Task::none();
        };
        let was = self.from.address.clone();
        if found.iter().any(|f| same_identity(f, &was)) {
            self.offer = Some(Offer::Found(was));
            return Task::none();
        }
        self.offer = Some(Offer::FellBack { was });
        self.send_from(account, default_of(s).address, cx)
    }

    /// "La proposer": the address ticked in the account's settings, kept
    /// by the background process.
    pub(super) fn propose(&mut self, account: &AccountId, cx: &Ctx<'_>) -> Task<Msg> {
        let (Some(Offer::Found(address)), Some(s), Some(client)) = (
            self.offer.take(),
            cx.account.and_then(|a| a.settings.as_ref()),
            cx.client.clone(),
        ) else {
            return Task::none();
        };
        let mut addresses = s.addresses.clone();
        addresses.retain(|a| !a.address.eq_ignore_ascii_case(&address));
        addresses.push(owl_config::SendAddress {
            address,
            name: self.from.name.clone().unwrap_or_default(),
            signature: String::new(),
            default: false,
            state: AddressState::Offered,
        });
        let request = crate::sheets::set_addresses(account.clone(), addresses);
        Task::perform(async move { client.call(request).await }, |done| {
            if let Err(e) = done {
                tracing::warn!(error = %e, "an address was not offered");
            }
            Msg::Done
        })
    }

    /// The line under De, when there is one.
    pub(super) fn offer_line<'a>(&'a self, look: Look, lang: Lang) -> Option<Element<'a, Msg>> {
        let line = match self.offer.as_ref()? {
            Offer::Found(address) => row![
                text(words::propose_line(lang, address))
                    .size(12.5)
                    .font(fonts::MANROPE)
                    .color(look.t.dim),
                ui::link(look, words::PROPOSE.get(lang))
                    .size(12.5)
                    .on_press(Msg::Propose),
            ]
            .spacing(8)
            .align_y(Alignment::Center)
            .into(),
            Offer::FellBack { was } => kit::note(
                look,
                words::fell_back(
                    lang,
                    words::FellBack {
                        was,
                        now: &self.from.address,
                    },
                ),
            ),
        };
        Some(line)
    }

    /// The accessible line of `offer_line`.
    pub(super) fn offer_words(&self, lang: Lang) -> Option<String> {
        Some(match self.offer.as_ref()? {
            Offer::Found(address) => words::propose_line(lang, address),
            Offer::FellBack { was } => words::fell_back(
                lang,
                words::FellBack {
                    was,
                    now: &self.from.address,
                },
            ),
        })
    }

    /// De, a choice among the account's addresses: the name and address
    /// in use, the chevron, the menu when open.
    pub(super) fn address_choice<'a>(&'a self, cx: Cx<'a>) -> Element<'a, Msg> {
        let (look, lang) = (cx.look, cx.lang);
        let t = look.t;
        let shown = self
            .from
            .name
            .clone()
            .unwrap_or_else(|| self.from.address.clone());
        let trigger = ui::ringed(
            look,
            kit::from_choice(look, shown, self.from_menu.is_some(), Msg::FromMenu),
            self.focused() == Some(Spot::From) && self.from_menu.is_none(),
        );
        let menu = self.from_menu.map(|at| {
            let close =
                ui::hint(owl_words::composer::CLOSE.get(lang)).key(crate::shortcut::escape(lang));
            let mut menu = ui::popover(
                look,
                words::write_from_account(lang, cx.name()),
                close,
                Msg::FromMenu,
            );
            for (n, p) in self.offered.iter().enumerate() {
                let received = self
                    .received
                    .as_deref()
                    .is_some_and(|r| same_identity(r, &p.address));
                let choice = ui::popover::choice(
                    look,
                    p.name.clone().unwrap_or_else(|| p.address.clone()),
                    Msg::FromAddress(p.address.clone()),
                )
                .below(p.address.clone())
                .checked(same_identity(&p.address, &self.from.address));
                let choice = if received {
                    choice.tag(words::RECEIVED_HERE.get(lang))
                } else {
                    choice
                };
                menu = menu.push(ui::ringed(look, choice, n == at));
            }
            Element::from(menu)
        });
        row![
            ui::anchored(trigger, menu, Msg::FromMenu),
            text(self.from.address.clone())
                .size(13.0)
                .font(fonts::MANROPE)
                .color(t.dim),
            container(Space::new()).width(Length::Fill),
            text(words::only_from(lang, cx.name()))
                .size(11.5)
                .font(fonts::MANROPE)
                .color(t.faint),
        ]
        .spacing(8)
        .align_y(Alignment::Center)
        .into()
    }
}

/// De's node for screen readers: the choice, expanded with its menu's
/// addresses as radio buttons, the one in use checked.
pub(super) fn accessible(
    draft: &Draft,
    lang: Lang,
    account: &str,
    acts: &mut crate::a11y::Acts<Msg>,
) -> crate::a11y::Node {
    use crate::a11y::{Node, Role, join};
    let mut choice = Node::new(
        "composer:from",
        Role::Button,
        words::write_from_account(lang, account),
    )
    .value(join(&[
        draft.from.name.as_deref().unwrap_or_default(),
        &draft.from.address,
    ]))
    .expanded(draft.from_menu.is_some());
    if draft.from_menu.is_some() {
        let size = draft.offered.len();
        for (n, p) in draft.offered.iter().enumerate() {
            let received = draft
                .received
                .as_deref()
                .is_some_and(|r| same_identity(r, &p.address));
            let item = Node::new(
                format!("composer:from:{n}"),
                Role::RadioButton,
                join(&[
                    p.name.as_deref().unwrap_or_default(),
                    &p.address,
                    if received {
                        words::RECEIVED_HERE.get(lang)
                    } else {
                        ""
                    },
                ]),
            )
            .checked(same_identity(&p.address, &draft.from.address))
            .selected(draft.from_menu == Some(n))
            .set(n + 1, size);
            choice = choice.child(acts.click(item, Msg::FromAddress(p.address.clone())));
        }
    }
    let choice = acts.click(choice, Msg::FromMenu);
    match draft.offer_words(lang) {
        Some(line) => choice.child(Node::new("composer:from:offer", Role::Label, line)),
        None => choice,
    }
}
