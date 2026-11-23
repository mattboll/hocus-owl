//! The sidebar (window-reading.md, section 4): the accounts in their three
//! groups ("Comptes", "À la demande", "Copies gardées"), each a room with
//! its line and right side; "Régler <compte>"; the account's places with
//! their counts; at its foot the copy panel while the copy runs, and
//! "Ouvrir <compte> dans Gmail" for a Gmail account. Its counts are read
//! from the stores on blocking threads, again after each `changed`, one
//! read at a time an account.

use std::collections::HashMap;
use std::time::Instant;

use iced::widget::{Space, column, container, row, scrollable, text};
use iced::{Alignment, Element, Length, Padding, Task};
use owl_config::{Presence, Provider};
use owl_link::{AccountRights, CopyAction, Phase, SyncStatus};
use owl_store::{AgentsApart, Places};
use owl_types::{AccountId, AgentsRead};
use owl_words::number::{duration, grouped, size};
use owl_words::{Lang, a11y, copy_panel as panel, sidebar as words, state};

use crate::a11y::{Acts, Node, Role, join};
use crate::clock::Clock;
use crate::fonts;
use crate::list::Place;
use crate::states::{self, AccountState, LineTone, Said, Side};
use crate::stores::Store;
use crate::theme::{Accent, Look};
use crate::ui::{self, Icon, copy_panel, place, room};

/// The sidebar's width (section 4).
pub const WIDTH: f32 = 232.0;

#[derive(Debug, Clone)]
pub enum Message {
    Counted(AccountId, Result<Places, String>),
    /// A room pressed.
    Room(AccountId),
    Place(Place),
    /// "Régler <compte>".
    Settings(AccountId),
    /// "+": a new account.
    AddAccount,
    OpenInGmail(AccountId),
    /// The copy panel's Pause or Reprendre.
    Copy(AccountId, CopyAction),
    /// A frame, while a spinner turns.
    Frame(Instant),
}

/// The sidebar's own state: what it counted of each account.
pub struct Sidebar {
    clock: Clock,
    counts: HashMap<AccountId, Places>,
    /// Counts being read, with what to read them from again when a change
    /// came meanwhile.
    reading: HashMap<AccountId, Option<(Store, Option<AgentsApart>)>>,
    /// When the spinner started turning, and its turn now.
    spun_from: Option<Instant>,
    turn: f32,
}

/// Which group a room is in.
#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord)]
pub enum Group {
    /// "Comptes": the accounts that tell, or show in the window.
    Accounts,
    OnDemand,
    Kept,
}

/// An account's group, by its settings.
pub fn group_of(account: &AccountRights) -> Group {
    match &account.settings {
        Some(s) if s.kept => Group::Kept,
        Some(s) if s.presence == Presence::OnDemand => Group::OnDemand,
        _ => Group::Accounts,
    }
}

/// The accounts as the sidebar lists them, group by group, each in the
/// configuration's order: what Alt+1…9 count.
pub fn in_order(accounts: &[AccountRights]) -> Vec<&AccountRights> {
    let mut ordered: Vec<&AccountRights> = accounts.iter().collect();
    ordered.sort_by_key(|a| group_of(a));
    ordered
}

/// Whether `account` is caught up when it is opened: on demand, not kept.
pub fn on_demand(account: &AccountRights) -> bool {
    group_of(account) == Group::OnDemand
}

/// A Gmail account: "Gmail" is said of it, never of another.
pub fn gmail(account: &AccountRights) -> bool {
    account
        .settings
        .as_ref()
        .is_none_or(|s| s.provider == Provider::Gmail)
}

/// The words a state is said with, for `account`.
pub fn said(lang: Lang, account: &AccountRights) -> Said<'_> {
    let settings = account.settings.as_ref();
    Said {
        lang,
        name: account.name.as_str(),
        address: settings.map_or("", |s| s.address.as_str()),
        gmail: gmail(account),
        host: settings.and_then(|s| s.server.as_deref()),
        goa: settings.is_some_and(|s| s.sign_in == owl_config::SignInMethod::Goa),
    }
}

/// What the sidebar reads besides itself.
#[derive(Clone, Copy)]
pub struct Context<'a> {
    pub look: Look,
    pub lang: Lang,
    pub accounts: &'a [AccountRights],
    pub states: &'a HashMap<AccountId, SyncStatus>,
    pub current: Option<&'a AccountId>,
    pub place: Place,
}

impl Sidebar {
    pub fn new(clock: Clock) -> Sidebar {
        Sidebar {
            clock,
            counts: HashMap::new(),
            reading: HashMap::new(),
            spun_from: None,
            turn: 0.0,
        }
    }

    /// What was counted of `account`.
    pub fn counts(&self, account: &AccountId) -> Option<&Places> {
        self.counts.get(account)
    }

    /// `account`'s counts read again from `store`; after the read under
    /// way, when there is one.
    pub fn count(
        &mut self,
        account: AccountId,
        store: Store,
        apart: Option<AgentsApart>,
    ) -> Task<Message> {
        if let Some(again) = self.reading.get_mut(&account) {
            *again = Some((store, apart));
            return Task::none();
        }
        self.reading.insert(account.clone(), None);
        Task::perform(
            async move {
                let counted = match store.read(move |r| r.places(apart.as_ref())).await {
                    Ok(Ok(places)) => Ok(places),
                    Ok(Err(e)) => Err(e.to_string()),
                    Err(e) => Err(e.to_string()),
                };
                (account, counted)
            },
            |(account, counted)| Message::Counted(account, counted),
        )
    }

    /// The accounts gone: their counts forgotten.
    pub fn keep_only(&mut self, known: &[AccountId]) {
        self.counts.retain(|id, _| known.contains(id));
    }

    /// The sidebar's own messages; the others are the window's.
    pub fn update(&mut self, message: Message) -> Task<Message> {
        match message {
            Message::Counted(account, counted) => {
                match counted {
                    Ok(places) => {
                        self.counts.insert(account.clone(), places);
                    }
                    Err(e) => tracing::error!(%account, error = %e, "counting the places"),
                }
                match self.reading.remove(&account).flatten() {
                    Some((store, apart)) => self.count(account, store, apart),
                    None => Task::none(),
                }
            }
            Message::Frame(at) => {
                let from = *self.spun_from.get_or_insert(at);
                self.turn = ui::spinner::phase(at.duration_since(from).as_millis());
                Task::none()
            }
            _ => Task::none(),
        }
    }

    /// Whether a room's spinner turns: the window then asks for frames.
    pub fn spinning(&self, cx: &Context<'_>) -> bool {
        cx.accounts.iter().any(|a| {
            group_of(a) != Group::Kept
                && cx
                    .states
                    .get(&a.id)
                    .is_some_and(|s| AccountState::of(s, &self.clock).side() == Side::Spinner)
        })
    }

    pub fn view<'a>(&'a self, cx: Context<'a>) -> Element<'a, Message> {
        let look = cx.look;
        let t = look.t;
        let lang = cx.lang;
        let mut top = column![].spacing(2);
        let groups = in_order(cx.accounts);
        top = top.push(section(
            look,
            words::ACCOUNTS.get(lang),
            Some(ui::tool(look, Icon::Plus, 22.0, Message::AddAccount)),
        ));
        if cx.accounts.is_empty() {
            top = top.push(
                place(look, Icon::Plus, words::ADD_ACCOUNT.get(lang))
                    .action()
                    .on_press(Message::AddAccount),
            );
        }
        let mut shown = Group::Accounts;
        for account in groups {
            let group = group_of(account);
            if group != shown {
                shown = group;
                let title = match group {
                    Group::Accounts => words::ACCOUNTS,
                    Group::OnDemand => words::ON_DEMAND,
                    Group::Kept => words::KEPT,
                };
                top = top.push(section(look, title.get(lang), None));
            }
            top = top.push(self.room(cx, account));
        }
        let current = cx
            .current
            .and_then(|id| cx.accounts.iter().find(|a| &a.id == id));
        let mut foot = column![].spacing(8);
        if let Some(account) = current {
            top = top.push(
                place(
                    look,
                    Icon::Gear,
                    words::settings(lang, account.name.as_str()),
                )
                .action()
                .on_press(Message::Settings(account.id.clone())),
            );
            top = top.push(container(ui::banner::rule(t.div)).padding(Padding::from([8.0, 6.0])));
            top = self.places(cx, account, top);
            if let Some(panel) = self.copy_panel(cx, account) {
                foot = foot.push(panel);
            }
            if gmail(account) {
                foot = foot.push(
                    ui::button(look, words::open_in_gmail(lang, account.name.as_str()))
                        .ghost()
                        .small()
                        .icon(Icon::External)
                        .on_press(Message::OpenInGmail(account.id.clone())),
                );
            }
        }
        let scrolled = scrollable(container(top).padding([12, 10]))
            .height(Length::Fill)
            .width(Length::Fill);
        let mut side = column![scrolled];
        if current.is_some() {
            side = side.push(ui::banner::rule(t.div));
            side = side.push(container(foot).padding(10).width(Length::Fill));
        }
        let (background, div) = (t.side, t.div);
        row![
            container(side)
                .width(WIDTH - 1.0)
                .height(Length::Fill)
                .style(move |_| container::Style {
                    background: Some(background.into()),
                    ..container::Style::default()
                }),
            container(Space::new().width(1).height(Length::Fill)).style(move |_| {
                container::Style {
                    background: Some(div.into()),
                    ..container::Style::default()
                }
            }),
        ]
        .into()
    }

    fn room<'a>(&'a self, cx: Context<'a>, account: &'a AccountRights) -> Element<'a, Message> {
        let look = cx.look;
        let colour = account.settings.as_ref().map_or_else(
            || Accent::none(look.scheme).acc,
            |s| Accent::of_colour(&s.colour, look.scheme).acc,
        );
        let group = group_of(account);
        let shown = self.shown_state(cx, account);
        let (line, tone) = self.room_line(cx, account);
        let side = match shown.map(|(_, state)| state.side()) {
            Some(Side::Warning) => room::Side::Warning,
            Some(Side::Ring(percent)) => room::Side::Ring(percent),
            Some(Side::Pause) => room::Side::Pause,
            Some(Side::Offline) => room::Side::Offline,
            Some(Side::Spinner) => room::Side::Spinner(self.turn),
            Some(Side::Counts) | None => self.counted_side(account),
        };
        room(look, colour, account.name.as_str(), line)
            .tone(tone)
            .side(side)
            .quiet(group != Group::Accounts)
            .current(cx.current == Some(&account.id))
            .on_press(Message::Room(account.id.clone()))
            .into()
    }

    /// An account's state, when the background process says it (never a
    /// kept copy's).
    fn shown_state<'a>(
        &self,
        cx: Context<'a>,
        account: &AccountRights,
    ) -> Option<(&'a SyncStatus, AccountState)> {
        match group_of(account) {
            Group::Kept => None,
            _ => cx
                .states
                .get(&account.id)
                .map(|sync| (sync, AccountState::of(sync, &self.clock))),
        }
    }

    /// A room's line: its state, when there is one to say; else when it
    /// was last checked (on demand), or its address.
    fn room_line(&self, cx: Context<'_>, account: &AccountRights) -> (String, room::Tone) {
        let lang = cx.lang;
        let s = said(lang, account);
        let group = group_of(account);
        let shown = self.shown_state(cx, account);
        match (group, shown.and_then(|(_, state)| state.line(&s))) {
            (Group::Kept, _) => (words::READ_ONLY.get(lang).to_owned(), room::Tone::Plain),
            (_, Some((line, tone))) => (
                line,
                match tone {
                    LineTone::Plain => room::Tone::Plain,
                    LineTone::Going => room::Tone::Going,
                    LineTone::Warning => room::Tone::Warning,
                },
            ),
            (Group::OnDemand, None) => {
                let checked = shown
                    .and_then(|(sync, _)| sync.checked_at.as_deref())
                    .and_then(|at| self.clock.parse(at));
                match checked {
                    Some(at) => (
                        words::checked_at(lang, owl_words::when::time(lang, at)),
                        room::Tone::Plain,
                    ),
                    None => (s.address.to_owned(), room::Tone::Plain),
                }
            }
            (Group::Accounts, None) => (s.address.to_owned(), room::Tone::Plain),
        }
    }

    /// A room's right side from what it counts: bell-off (on demand, kept),
    /// the red count of unread important mail or a blue dot (tells), the
    /// unread count (window only).
    fn counted_side(&self, account: &AccountRights) -> room::Side {
        let inbox = self
            .counts
            .get(&account.id)
            .map(|c| c.inbox)
            .unwrap_or_default();
        let presence = account.settings.as_ref().map(|s| s.presence);
        match (group_of(account), presence) {
            (Group::OnDemand | Group::Kept, _) => room::Side::BellOff,
            (_, Some(Presence::Window)) if inbox.unread > 0 => room::Side::Quiet(inbox.unread),
            (_, Some(Presence::Window)) => room::Side::None,
            _ if inbox.important > 0 => room::Side::Important(inbox.important),
            _ if inbox.unread > 0 => room::Side::Unread,
            _ => room::Side::None,
        }
    }

    /// The account's places: the inbox (its unread, red when an important
    /// one is), Envoyés, Tout le courrier (its count), "Pas pour les
    /// agents" when agents read all but that and something is.
    fn places<'a>(
        &'a self,
        cx: Context<'a>,
        account: &'a AccountRights,
        mut column: iced::widget::Column<'a, Message>,
    ) -> iced::widget::Column<'a, Message> {
        let (look, lang) = (cx.look, cx.lang);
        let counts = self.counts.get(&account.id).copied().unwrap_or_default();
        let entry = |at: Place, icon: Icon| {
            place(look, icon, at.title(lang))
                .current(cx.place == at)
                .on_press(Message::Place(at))
        };
        let mut inbox = entry(Place::Inbox, Icon::Inbox);
        if counts.inbox.unread > 0 {
            let tone = if counts.inbox.important > 0 {
                ui::place::Count::Important
            } else {
                ui::place::Count::Plain
            };
            inbox = inbox.count(grouped(lang, counts.inbox.unread), tone);
        }
        column = column.push(inbox).push(entry(Place::Sent, Icon::Sent));
        let mut all = entry(Place::AllMail, Icon::Stack);
        if counts.all_mail > 0 {
            all = all.count(grouped(lang, counts.all_mail), ui::place::Count::Plain);
        }
        column = column.push(all);
        if account.agents_read == AgentsRead::AllButSetApart && counts.set_apart > 0 {
            column = column.push(
                entry(Place::SetApart, Icon::Shield)
                    .count(grouped(lang, counts.set_apart), ui::place::Count::Plain),
            );
        }
        column
    }

    /// The copy panel of the account shown, while its copy runs.
    fn copy_panel<'a>(
        &'a self,
        cx: Context<'a>,
        account: &'a AccountRights,
    ) -> Option<Element<'a, Message>> {
        if group_of(account) == Group::Kept {
            return None;
        }
        let sync = cx.states.get(&account.id)?;
        let copy = &sync.copy;
        let at_step = match copy.phase {
            Phase::Headers => 0,
            Phase::Recent => 1,
            Phase::Rest => 2,
            Phase::NotStarted | Phase::Done => return None,
        };
        let (look, lang) = (cx.look, cx.lang);
        let s = said(lang, account);
        let state = AccountState::of(sync, &self.clock);
        let mails = |n: u64| {
            panel::mails(
                lang,
                panel::Mails {
                    n,
                    count: grouped(lang, n),
                },
            )
        };
        let of = |[done, of]: [u64; 2]| {
            panel::of(
                lang,
                panel::Of {
                    done: grouped(lang, done),
                    of: grouped(lang, of),
                },
            )
        };
        let share = |[done, of]: [u64; 2]| {
            if of == 0 {
                0.0
            } else {
                done as f32 / of as f32
            }
        };
        let left = copy.seconds_left.map(|seconds| duration(lang, seconds));
        let steps = [
            (
                panel::HEADERS.get(lang),
                copy.headers,
                mails(copy.headers[1]),
                of(copy.headers),
            ),
            (
                panel::RECENT.get(lang),
                copy.recent,
                mails(copy.recent[1]),
                of(copy.recent),
            ),
            (
                panel::REST.get(lang),
                copy.rest,
                left.clone().unwrap_or_else(|| mails(copy.rest[1])),
                match &left {
                    Some(left) => panel::left(lang, left),
                    None => of(copy.rest),
                },
            ),
        ];
        let mut built = copy_panel(
            look,
            panel::title(lang, account.name.as_str()),
            panel::percent(lang, states::copied_percent(sync)),
        );
        for (n, (name, counts, line, now)) in steps.into_iter().enumerate() {
            built = match n.cmp(&at_step) {
                std::cmp::Ordering::Less => {
                    built.step(ui::copy_panel::Step::Done, name, mails(counts[1]))
                }
                std::cmp::Ordering::Equal => {
                    built.step(ui::copy_panel::Step::Now(share(counts)), name, now)
                }
                std::cmp::Ordering::Greater => built.step(ui::copy_panel::Step::ToCome, name, line),
            };
        }
        if let AccountState::Budget { resumes } = state {
            let at = resumes.map_or_else(|| "…".to_owned(), |m| owl_words::when::time(lang, m));
            built = built.note(
                panel::budget_spent(
                    lang,
                    panel::BudgetSpent {
                        budget: size(lang, sync.budget.of),
                        at,
                    },
                ),
                true,
            );
        } else if state.stops_copy() {
            let pill = states::lowercase_first(&state.pill(&s).1);
            built = built.note(state::stopped(lang, pill), true);
        }
        built = built.budget(panel::budget(
            lang,
            panel::Budget {
                used: in_unit_of(lang, sync.budget.used, sync.budget.of),
                of: size(lang, sync.budget.of),
            },
        ));
        if state.pausable() {
            let (words, icon, action) = if state == AccountState::Paused {
                (panel::RESUME, Icon::Play, CopyAction::Resume)
            } else {
                (panel::PAUSE, Icon::Pause, CopyAction::Pause)
            };
            built = built.action(
                ui::button(look, words.get(lang))
                    .small()
                    .icon(icon)
                    .on_press(Message::Copy(account.id.clone(), action)),
            );
        }
        Some(built.into())
    }
}

impl Sidebar {
    /// The sidebar for screen readers (section 13): its rooms as buttons
    /// (name, state, counts), "Régler", the account's places with their
    /// counts, the copy panel a polite live region, "Ouvrir dans Gmail".
    pub fn accessible(&self, cx: Context<'_>, acts: &mut Acts<Message>) -> Node {
        let lang = cx.lang;
        let mut side = Node::new("sidebar", Role::Group, words::ACCOUNTS.get(lang));
        let add = Node::new("add-account", Role::Button, words::ADD_ACCOUNT.get(lang));
        side = side.child(acts.click(add, Message::AddAccount));
        let accounts = in_order(cx.accounts);
        let count = accounts.len();
        for (n, account) in accounts.into_iter().enumerate() {
            let (line, _) = self.room_line(cx, account);
            let inbox = self
                .counts
                .get(&account.id)
                .map(|c| c.inbox)
                .unwrap_or_default();
            let unread = if inbox.unread > 0 {
                a11y::unread_n(lang, inbox.unread)
            } else {
                String::new()
            };
            let important = if inbox.important > 0 {
                a11y::important_n(lang, inbox.important)
            } else {
                String::new()
            };
            let name = join(&[account.name.as_str(), &line, &unread, &important]);
            let room = Node::new(format!("room:{}", account.id), Role::Button, name)
                .selected(cx.current == Some(&account.id))
                .set(n + 1, count);
            side = side.child(acts.click(room, Message::Room(account.id.clone())));
        }
        let Some(account) = cx
            .current
            .and_then(|id| cx.accounts.iter().find(|a| &a.id == id))
        else {
            return side;
        };
        let settings = Node::new(
            "settings",
            Role::Button,
            words::settings(lang, account.name.as_str()),
        );
        side = side.child(acts.click(settings, Message::Settings(account.id.clone())));
        let counts = self.counts.get(&account.id).copied().unwrap_or_default();
        let mut places = vec![
            (Place::Inbox, counts.inbox.unread, true),
            (Place::Sent, 0, false),
            (Place::AllMail, counts.all_mail, false),
        ];
        if account.agents_read == AgentsRead::AllButSetApart && counts.set_apart > 0 {
            places.push((Place::SetApart, counts.set_apart, false));
        }
        for (place, n, unread) in places {
            let count = match (n, unread) {
                (0, _) => String::new(),
                (n, true) => a11y::unread_n(lang, n),
                (n, false) => grouped(lang, n),
            };
            let node = Node::new(
                format!("place:{place:?}"),
                Role::Button,
                join(&[place.title(lang), &count]),
            )
            .selected(cx.place == place);
            side = side.child(acts.click(node, Message::Place(place)));
        }
        if let Some(panel) = self.copy_described(cx, account, acts) {
            side = side.child(panel);
        }
        if gmail(account) {
            let open = Node::new(
                "open-in-gmail",
                Role::Button,
                words::open_in_gmail(lang, account.name.as_str()),
            );
            side = side.child(acts.click(open, Message::OpenInGmail(account.id.clone())));
        }
        side
    }

    /// The copy panel, while the copy runs: what it says, politely, and
    /// Pause or Reprendre.
    fn copy_described(
        &self,
        cx: Context<'_>,
        account: &AccountRights,
        acts: &mut Acts<Message>,
    ) -> Option<Node> {
        if group_of(account) == Group::Kept {
            return None;
        }
        let sync = cx.states.get(&account.id)?;
        if matches!(sync.copy.phase, Phase::NotStarted | Phase::Done) {
            return None;
        }
        let lang = cx.lang;
        let state = AccountState::of(sync, &self.clock);
        let (_, pill) = state.pill(&said(lang, account));
        let name = join(&[
            &panel::title(lang, account.name.as_str()),
            &panel::percent(lang, states::copied_percent(sync)),
            &pill,
        ]);
        let mut node = Node::new("copy", Role::Status, name).polite();
        if state.pausable() {
            let (words, action) = if state == AccountState::Paused {
                (panel::RESUME, CopyAction::Resume)
            } else {
                (panel::PAUSE, CopyAction::Pause)
            };
            let button = Node::new("copy:action", Role::Button, words.get(lang));
            node = node.child(acts.click(button, Message::Copy(account.id.clone(), action)));
        }
        Some(node)
    }
}

/// `used` in the unit `of` is written in, without it: the budget's
/// "0,4 sur 2 Go" (the mockup's), short enough for the panel's line.
fn in_unit_of(lang: Lang, used: u64, of: u64) -> String {
    let mut unit = 1u64;
    while unit < u64::MAX / 1000 && of >= unit * 1000 {
        unit *= 1000;
    }
    if unit == 1 {
        return used.to_string();
    }
    let value = used as f64 / unit as f64;
    let tenths = format!("{value:.1}");
    let shown = tenths.strip_suffix(".0").unwrap_or(&tenths).to_owned();
    shown.replace('.', owl_words::units::DECIMAL.get(lang))
}

/// A group's title (the mockup's `.sh-t`), with its tool at the right.
fn section<'a>(
    look: Look,
    title: &'static str,
    tool: Option<Element<'a, Message>>,
) -> Element<'a, Message> {
    let mut line = row![
        text(title)
            .size(11.5)
            .font(fonts::MANROPE_BOLD)
            .color(look.t.faint)
            .width(Length::Fill),
    ]
    .align_y(Alignment::Center);
    if let Some(tool) = tool {
        line = line.push(tool);
    }
    container(line)
        .padding(Padding {
            top: 10.0,
            right: 8.0,
            bottom: 5.0,
            left: 8.0,
        })
        .into()
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn the_budget_is_counted_in_its_own_unit() {
        assert_eq!(in_unit_of(Lang::French, 400_000_000, 2_000_000_000), "0,4");
        assert_eq!(in_unit_of(Lang::English, 2_000_000_000, 2_000_000_000), "2");
        assert_eq!(
            in_unit_of(Lang::English, 1_250_000_000, 2_000_000_000),
            "1.2"
        );
    }
}
