//! Search (window-reading.md, section 7): the header's field, run on Enter
//! (never while typing, decision 0004); Sprint 4's query language parsed
//! by `owl-query` and run by each account's store on a blocking thread
//! (the user's audience), the accounts merged newest first; the head's
//! counts, a chip a part whose ✕ runs the query without it, the scope;
//! the results unfolded, by day this year and by year before, each year
//! counted; an error with its span; the operators' list under an error or
//! no result. Like the list, it is virtualised: the entries first, the
//! rows on screen a page at a time. The window only reads: a search asks
//! nothing of the background process, so it works the same offline.

mod chips;
mod described;
pub mod excerpt;
mod view;

pub use chips::{Chip, Piece, chip, pieces};
pub use owl_query::without;
pub use view::Context;

use std::collections::{BTreeMap, HashMap, HashSet};
use std::ops::Range;
use std::sync::Arc;

use iced::widget::Id;
use iced::widget::scrollable::AbsoluteOffset;
use iced::{Size, Task};
use owl_config::Colour;
use owl_query::Query;
use owl_store::{AgentsApart, ConversationId, EntryKind, FoundIn, RowRead, Searched};
use owl_types::{AccountId, LocalId};
use owl_words::when::Day;

use crate::clock::Clock;
use crate::list::{Days, Opened};
use crate::stores::Store;
use crate::triage::{Act, Checks, MOST};
use crate::ui::{Heights, day_header, row};

/// Rows read from a store at once.
pub const PAGE: usize = 100;
/// The results' height before iced says it.
const FIRST_HEIGHT: f32 = 600.0;

/// The header's field: `/` focuses it.
pub fn field_id() -> Id {
    Id::new("search-field")
}

/// The results' scrollable.
pub fn scrollable_id() -> Id {
    Id::new("search")
}

/// Where a search looks.
#[derive(Debug, Clone, PartialEq, Eq, Hash)]
pub enum Scope {
    Account(AccountId),
    /// "Tous les comptes": each account's results, merged.
    All,
}

/// An account a search may look in, as the window knows it.
#[derive(Debug, Clone)]
pub struct Target {
    pub id: AccountId,
    pub name: String,
    pub colour: Colour,
    /// A Gmail account: "plus sur Gmail", else "plus sur le serveur".
    pub gmail: bool,
    /// A kept copy: searched only when it is the account shown.
    pub kept: bool,
    /// Its store, once open.
    pub store: Option<Store>,
    /// What agents do not read of it: the rows' chip.
    pub apart: Option<AgentsApart>,
    /// What its server lets the window offer.
    pub offers: crate::triage::Offers,
}

/// What the window gives a search: its accounts in the sidebar's order,
/// and the one shown.
#[derive(Debug, Clone, Default)]
pub struct Ctx {
    pub targets: Vec<Target>,
    pub current: Option<AccountId>,
}

/// A conversation found, by the account searched (its place in
/// [`Shown::accounts`]) and its newest matching message.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct Hit {
    pub account: usize,
    pub date: i64,
    pub conversation: ConversationId,
    pub newest: LocalId,
    /// A third line shows: set apart, gone, or found in an attachment.
    pub chips: bool,
}

/// What stays the same of a hit when the results are merged again.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub struct HitId {
    pub account: usize,
    pub conversation: ConversationId,
}

impl Hit {
    pub fn id(&self) -> HitId {
        HitId {
            account: self.account,
            conversation: self.conversation,
        }
    }
}

/// A header's group: by day this year, by year before (S22).
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Group {
    Days(Days),
    Year(i32),
}

/// An item of the results.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Item {
    Group(Group),
    /// `hits[n]`.
    Row(usize),
}

/// The keys a search's results take (section 12).
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Key {
    /// `j`.
    Next,
    /// `k`.
    Previous,
    /// Enter, `o`.
    Open,
    /// `u`: back to the results.
    Back,
    /// Escape: back to the results, else to the inbox.
    Escape,
    /// `x`: the cursor's result checked, or not.
    Check,
}

#[derive(Debug, Clone)]
pub enum Msg {
    /// The field's words, as typed.
    Input(String),
    /// `/`: the field focused, its words selected.
    Focus,
    /// Enter in the field.
    Run,
    /// A chip's ✕: the query without its span.
    Remove(Range<usize>),
    Scope(Scope),
    /// "Effacer", Escape: back to the inbox.
    Clear,
    Found {
        generation: u64,
        account: usize,
        searched: Result<Arc<Searched>, String>,
    },
    Rows {
        generation: u64,
        account: usize,
        rows: Result<(Vec<RowRead>, Vec<FoundIn>), String>,
    },
    Scrolled {
        offset: f32,
        height: f32,
    },
    Resized(Size),
    Press(HitId),
    Key(Key),
    /// A result's box; with Shift, the results from the last one checked.
    Check {
        hit: HitId,
        range: bool,
    },
    /// "Tout cocher": every result of every page; "Tout décocher".
    CheckAll,
    /// "Décocher", `* n`.
    Uncheck,
    /// A gesture on a result (its hover's), or on the checked ones (the
    /// batch bar's): the window sends it.
    Act(Act, Option<HitId>),
    /// The Plus tard picker: the window keeps it.
    Later(crate::later::Msg),
    /// The batch bar's "Corbeille": the window asks first.
    Trash,
}

/// An account searched, and what it found.
#[derive(Debug, Clone)]
pub struct Searching {
    pub target: Target,
    /// `None` while its store reads.
    pub searched: Option<Result<Arc<Searched>, String>>,
}

/// A search shown in the list's place.
#[derive(Debug, Clone)]
pub struct Shown {
    /// The query as it ran.
    pub text: String,
    pub query: Result<Query, owl_query::Error>,
    pub scope: Scope,
    /// The scope's choices, the account shown first.
    pub options: Vec<(AccountId, String)>,
    pub accounts: Vec<Searching>,
    hits: Vec<Hit>,
    messages: u64,
    years: BTreeMap<i32, u64>,
    items: Vec<Item>,
    heights: Heights,
    /// The groups' items, in order: the sticky header's.
    groups: Vec<usize>,
    rows: HashMap<(usize, LocalId), RowRead>,
    found: HashMap<(usize, LocalId), FoundIn>,
    /// Pages of hits asked for since they were merged.
    asked: HashSet<usize>,
    cursor: Option<HitId>,
    at: Option<usize>,
    opened: Option<(AccountId, Opened)>,
    offset: f32,
    height: f32,
    checked: Checks<HitId>,
    /// A gesture of this window takes these out of the results: when the
    /// open one is among them, the next one down opens, at this item.
    leaving: Option<(HashSet<HitId>, usize)>,
    /// The result the search opened by itself, the open one gone by a
    /// gesture: not his until he acts in it or stays on it (triage.md,
    /// section 2).
    unasked: Option<HitId>,
}

impl Shown {
    /// The results checked, newest first, at most [`MOST`].
    pub fn checked(&self) -> Vec<Hit> {
        self.checked.picked(self.hits.iter().copied(), Hit::id)
    }

    pub fn is_checked(&self, hit: HitId) -> bool {
        self.checked.contains(hit)
    }

    /// Every result "Tout cocher" takes is checked.
    pub fn all_checked(&self) -> bool {
        self.checked.all(self.hits.iter().map(Hit::id))
    }

    /// More results than a gesture takes: "les 10 000 plus récentes".
    pub fn over_most(&self) -> bool {
        self.hits.len() > MOST
    }

    /// A result by its id.
    pub fn hit(&self, id: HitId) -> Option<&Hit> {
        self.hits.iter().find(|h| h.id() == id)
    }

    fn check(&mut self, hit: HitId, range: bool) {
        let order: Vec<HitId> = self.hits.iter().map(Hit::id).collect();
        self.checked.check(hit, range, &order);
    }

    pub(crate) fn uncheck(&mut self) {
        self.checked.clear();
    }

    /// The batch bar while results are checked, for the view and for
    /// screen readers.
    pub(crate) fn batch(&self) -> Option<crate::list::Batch<Msg>> {
        let checked = self.checked();
        if checked.is_empty() {
            return None;
        }
        let rows: Vec<&owl_store::RowRead> = checked.iter().filter_map(|h| self.row(h)).collect();
        Some(crate::list::Batch::new(
            checked.len(),
            &rows,
            self.offers_checked(),
            |act| Msg::Act(act, None),
            [
                Msg::Later(crate::later::Msg::Open(crate::later::From::Batch)),
                Msg::Trash,
                Msg::Uncheck,
                Msg::Later(crate::later::Msg::Close),
            ],
        ))
    }

    /// What every account of the results checked lets the window offer.
    pub(crate) fn offers_checked(&self) -> crate::triage::Offers {
        self.checked()
            .iter()
            .filter_map(|hit| self.account(hit))
            .fold(crate::triage::Offers::ALL, |offers, target| {
                offers.and(target.offers)
            })
    }

    /// A gesture took `hits` out of the results: once they are read
    /// again without the open one, the next one down opens.
    pub(crate) fn leave(&mut self, hits: &[HitId]) {
        let open = self.opened.as_ref().and_then(|(account, opened)| {
            let index = self.accounts.iter().position(|a| &a.target.id == account)?;
            Some(HitId {
                account: index,
                conversation: opened.conversation,
            })
        });
        if let (Some(open), Some(at)) = (open, self.at)
            && hits.contains(&open)
        {
            self.leaving = Some((hits.iter().copied().collect(), at));
        }
    }

    /// The open result left the results through this window's gesture:
    /// the result now where it was opens, else the one before.
    fn next_after_leaving(&mut self) {
        let Some((gone, at)) = self.leaving.take() else {
            return;
        };
        if self.at.is_some() || !self.cursor.is_some_and(|c| gone.contains(&c)) {
            return;
        }
        let row = |i: &usize| matches!(self.items.get(*i), Some(Item::Row(_)));
        let next = (at..self.items.len())
            .find(row)
            .or_else(|| (0..at.min(self.items.len())).rev().find(row));
        self.at = next;
        self.cursor = next.and_then(|i| match self.items[i] {
            Item::Row(n) => self.hits.get(n).map(Hit::id),
            Item::Group(_) => None,
        });
        open_cursor(self);
        self.unasked = self.cursor.filter(|_| self.opened.is_some());
    }
    /// Every account searched has answered.
    pub fn done(&self) -> bool {
        self.accounts.iter().all(|a| a.searched.is_some())
    }

    /// The conversations found so far, newest first.
    pub fn hits(&self) -> &[Hit] {
        &self.hits
    }

    /// The matching messages.
    pub fn messages(&self) -> u64 {
        self.messages
    }

    /// The conversations found by local year.
    pub fn years(&self) -> &BTreeMap<i32, u64> {
        &self.years
    }

    pub fn items(&self) -> &[Item] {
        &self.items
    }

    /// The row read of a hit, once its page is.
    pub fn row(&self, hit: &Hit) -> Option<&RowRead> {
        self.rows.get(&(hit.account, hit.newest))
    }

    /// Where a hit's words were found, when only an attachment's text
    /// holds them: the row's line, and the reader's excerpt.
    pub fn found(&self, hit: &Hit) -> Option<&FoundIn> {
        self.found.get(&(hit.account, hit.newest))
    }

    pub fn cursor(&self) -> Option<HitId> {
        self.cursor
    }

    /// The account a hit was found in.
    pub fn account(&self, hit: &Hit) -> Option<&Target> {
        self.accounts.get(hit.account).map(|a| &a.target)
    }
}

pub struct Search {
    clock: Clock,
    draft: String,
    shown: Option<Shown>,
    /// Bumped by each run: answers of another are dropped.
    generation: u64,
}

impl Search {
    pub fn new(clock: Clock) -> Search {
        Search {
            clock,
            draft: String::new(),
            shown: None,
            generation: 0,
        }
    }

    /// What the field holds.
    pub fn draft(&self) -> &str {
        &self.draft
    }

    /// The search in the list's place, if one is.
    pub fn shown(&self) -> Option<&Shown> {
        self.shown.as_ref()
    }

    pub fn is_shown(&self) -> bool {
        self.shown.is_some()
    }

    /// What the reader shows of a result: its account and conversation.
    pub fn opened(&self) -> Option<&(AccountId, Opened)> {
        self.shown.as_ref().and_then(|s| s.opened.as_ref())
    }

    /// The result open, when the search opened it by itself after a
    /// gesture and it is not his yet.
    pub fn unasked(&self) -> Option<&(AccountId, Opened)> {
        let shown = self.shown.as_ref()?;
        let unasked = shown.unasked?;
        shown
            .opened
            .as_ref()
            .filter(|(_, o)| o.conversation == unasked.conversation)
    }

    /// He acted in the result open, or stayed on it.
    pub fn his(&mut self) {
        if let Some(shown) = &mut self.shown {
            shown.unasked = None;
        }
    }

    /// The query whose hit is open in the reader.
    pub fn opened_query(&self) -> Option<&Query> {
        let shown = self.shown.as_ref()?;
        shown.opened.as_ref()?;
        shown.query.as_ref().ok()
    }

    /// Where the hit open in the reader found its words, when only an
    /// attachment's text holds them: the reader's excerpt (its text asked
    /// of the background process, [`excerpt::excerpt`] marking it).
    pub fn opened_found(&self) -> Option<(&Query, &FoundIn)> {
        let shown = self.shown.as_ref()?;
        let (account, opened) = shown.opened.as_ref()?;
        let index = shown
            .accounts
            .iter()
            .position(|a| &a.target.id == account)?;
        let found = shown.found.get(&(index, opened.message))?;
        Some((shown.query.as_ref().ok()?, found))
    }

    /// The account shown changed: a search in one account follows it.
    pub fn follow(&mut self, ctx: &Ctx) -> Task<Msg> {
        let Some(shown) = &self.shown else {
            return Task::none();
        };
        match (&shown.scope, &ctx.current) {
            (Scope::Account(searched), Some(current)) if searched != current => {
                let text = shown.text.clone();
                self.run(text, Scope::Account(current.clone()), ctx)
            }
            _ => Task::none(),
        }
    }

    /// `account`'s store changed: its results read again, the rest kept.
    pub fn changed(&mut self, account: &AccountId) -> Task<Msg> {
        let generation = self.generation;
        let Some(shown) = self.shown.as_mut() else {
            return Task::none();
        };
        let Ok(query) = shown.query.clone() else {
            return Task::none();
        };
        let Some(index) = shown.accounts.iter().position(|a| &a.target.id == account) else {
            return Task::none();
        };
        shown.asked.clear();
        read(generation, index, &shown.accounts[index].target, query)
    }

    pub fn update(&mut self, msg: Msg, ctx: &Ctx) -> Task<Msg> {
        match msg {
            Msg::Input(words) => {
                self.draft = words;
                Task::none()
            }
            Msg::Focus => Task::batch([
                iced::widget::operation::focus(field_id()),
                iced::widget::operation::select_all(field_id()),
            ]),
            Msg::Run => {
                let scope = match (&self.shown, &ctx.current) {
                    (Some(shown), _) => shown.scope.clone(),
                    (None, Some(current)) => Scope::Account(current.clone()),
                    (None, None) => return Task::none(),
                };
                let ran = self.run(self.draft.clone(), scope, ctx);
                // The keys go back to the results.
                let unfocus = iced::advanced::widget::operate(
                    iced::advanced::widget::operation::focusable::unfocus(),
                );
                Task::batch([ran, unfocus])
            }
            Msg::Remove(span) => {
                let Some(shown) = &self.shown else {
                    return Task::none();
                };
                let text = without(&shown.text, &span);
                let scope = shown.scope.clone();
                self.run(text, scope, ctx)
            }
            Msg::Scope(scope) => match &self.shown {
                Some(shown) if shown.scope != scope => {
                    let text = shown.text.clone();
                    self.run(text, scope, ctx)
                }
                _ => Task::none(),
            },
            Msg::Clear => {
                self.clear();
                Task::none()
            }
            Msg::Found {
                generation,
                account,
                searched,
            } => {
                if generation != self.generation {
                    return Task::none();
                }
                let Some(shown) = self.shown.as_mut() else {
                    return Task::none();
                };
                if let Err(e) = &searched {
                    tracing::error!(error = %e, "a search does not run");
                }
                let Some(searching) = shown.accounts.get_mut(account) else {
                    return Task::none();
                };
                searching.searched = Some(searched);
                self.merge();
                self.fill()
            }
            Msg::Rows {
                generation,
                account,
                rows,
            } => {
                if generation != self.generation {
                    return Task::none();
                }
                let Some(shown) = self.shown.as_mut() else {
                    return Task::none();
                };
                match rows {
                    Ok((rows, found)) => {
                        for row in rows {
                            shown.rows.insert((account, row.message), row);
                        }
                        for f in found {
                            shown.found.insert((account, f.message), f);
                        }
                    }
                    Err(e) => tracing::error!(error = %e, "a search's rows do not read"),
                }
                Task::none()
            }
            Msg::Scrolled { offset, height } => {
                if let Some(shown) = self.shown.as_mut() {
                    shown.offset = offset;
                    shown.height = height;
                }
                self.fill()
            }
            Msg::Resized(size) => {
                if let Some(shown) = self.shown.as_mut() {
                    shown.height = size.height;
                }
                self.fill()
            }
            Msg::Press(id) => {
                if let Some(shown) = self.shown.as_mut() {
                    shown.cursor = Some(id);
                    shown.at = find(&shown.items, &shown.hits, id);
                    open_cursor(shown);
                }
                Task::none()
            }
            Msg::Key(key) => self.key(key),
            Msg::Check { hit, range } => {
                if let Some(shown) = self.shown.as_mut() {
                    shown.check(hit, range);
                }
                Task::none()
            }
            Msg::CheckAll => {
                if let Some(shown) = self.shown.as_mut() {
                    let order: Vec<HitId> = shown.hits.iter().take(MOST).map(Hit::id).collect();
                    shown.checked.toggle_all(&order);
                }
                Task::none()
            }
            Msg::Uncheck => {
                if let Some(shown) = self.shown.as_mut() {
                    shown.uncheck();
                }
                Task::none()
            }
            // The window sends it.
            Msg::Act(..) | Msg::Later(_) | Msg::Trash => Task::none(),
        }
    }

    /// The search shown, to act on: its checks, what leaves.
    pub fn shown_mut(&mut self) -> Option<&mut Shown> {
        self.shown.as_mut()
    }

    /// Back to the list: nothing searched, the field emptied.
    pub fn clear(&mut self) {
        self.shown = None;
        self.draft.clear();
        self.generation += 1;
    }

    /// `text` run in `scope`: parsed here, each account's store read on a
    /// blocking thread.
    fn run(&mut self, text: String, scope: Scope, ctx: &Ctx) -> Task<Msg> {
        let text = text.trim().to_owned();
        if text.is_empty() {
            self.clear();
            return Task::none();
        }
        self.generation += 1;
        self.draft = text.clone();
        let query = owl_query::parse(&text, owl_query::Clock::new(self.clock.today()));
        // The account shown first, then the others but kept copies.
        let mut options: Vec<&Target> = Vec::new();
        if let Some(current) = ctx
            .targets
            .iter()
            .find(|t| Some(&t.id) == ctx.current.as_ref())
        {
            options.push(current);
        }
        options.extend(
            ctx.targets
                .iter()
                .filter(|t| !t.kept && Some(&t.id) != ctx.current.as_ref()),
        );
        let searched: Vec<&Target> = match &scope {
            Scope::All => options.clone(),
            Scope::Account(id) => ctx.targets.iter().filter(|t| &t.id == id).collect(),
        };
        let accounts: Vec<Searching> = match &query {
            Ok(_) => searched
                .into_iter()
                .map(|target| Searching {
                    target: target.clone(),
                    searched: None,
                })
                .collect(),
            Err(_) => Vec::new(),
        };
        let generation = self.generation;
        let tasks: Vec<Task<Msg>> = match &query {
            Ok(query) => accounts
                .iter()
                .enumerate()
                .map(|(i, a)| read(generation, i, &a.target, query.clone()))
                .collect(),
            Err(_) => Vec::new(),
        };
        self.shown = Some(Shown {
            text,
            query,
            scope,
            options: options
                .iter()
                .map(|t| (t.id.clone(), t.name.clone()))
                .collect(),
            accounts,
            hits: Vec::new(),
            messages: 0,
            years: BTreeMap::new(),
            items: Vec::new(),
            heights: Heights::default(),
            groups: Vec::new(),
            rows: HashMap::new(),
            found: HashMap::new(),
            asked: HashSet::new(),
            cursor: None,
            at: None,
            opened: None,
            offset: 0.0,
            height: FIRST_HEIGHT,
            checked: Checks::default(),
            leaving: None,
            unasked: None,
        });
        let top = iced::widget::operation::scroll_to(
            scrollable_id(),
            AbsoluteOffset {
                x: None,
                y: Some(0.0),
            },
        );
        Task::batch(tasks.into_iter().chain([top]))
    }

    /// The accounts' results merged, newest first, and the items again:
    /// the cursor and the first row on screen kept.
    fn merge(&mut self) {
        let today = self.clock.today();
        let clock = self.clock;
        let Some(shown) = self.shown.as_mut() else {
            return;
        };
        let mut hits = Vec::new();
        let mut messages = 0;
        for (account, searching) in shown.accounts.iter().enumerate() {
            let Some(Ok(searched)) = &searching.searched else {
                continue;
            };
            messages += searched.messages;
            hits.extend(searched.entries.iter().filter_map(|e| match e.kind {
                EntryKind::Conversation {
                    id, newest, chips, ..
                } => Some(Hit {
                    account,
                    date: e.date,
                    conversation: id,
                    newest,
                    chips,
                }),
                EntryKind::Fold(_) => None,
            }));
        }
        hits.sort_by(|a, b| {
            b.date
                .cmp(&a.date)
                .then(a.account.cmp(&b.account))
                .then(b.conversation.cmp(&a.conversation))
        });
        let present: HashSet<HitId> = hits.iter().map(Hit::id).collect();
        shown.checked.keep(&present);
        shown.hits = hits;
        shown.messages = messages;
        shown.asked.clear();
        rebuild(shown, &clock, today);
        shown.next_after_leaving();
    }

    /// The pages of the rows on screen, and a screen above and below, not
    /// asked for yet: read, each account's from its store.
    fn fill(&mut self) -> Task<Msg> {
        let generation = self.generation;
        let Some(shown) = self.shown.as_mut() else {
            return Task::none();
        };
        let Ok(query) = &shown.query else {
            return Task::none();
        };
        let range = shown
            .heights
            .range(shown.offset - shown.height, shown.height * 3.0);
        let mut pages = Vec::new();
        for item in &shown.items[range] {
            if let Item::Row(n) = *item
                && shown.asked.insert(n / PAGE)
            {
                pages.push(n / PAGE);
            }
        }
        let mut tasks = Vec::new();
        for page in pages {
            let mut by_account: BTreeMap<usize, Vec<&Hit>> = BTreeMap::new();
            for hit in shown.hits.iter().skip(page * PAGE).take(PAGE) {
                by_account.entry(hit.account).or_default().push(hit);
            }
            for (account, hits) in by_account {
                let Some(target) = shown.accounts.get(account).map(|a| &a.target) else {
                    continue;
                };
                tasks.push(read_rows(generation, account, target, query.clone(), &hits));
            }
        }
        Task::batch(tasks)
    }

    fn key(&mut self, key: Key) -> Task<Msg> {
        let Some(shown) = self.shown.as_mut() else {
            return Task::none();
        };
        match key {
            Key::Next | Key::Previous => {
                let rows = |i: &usize| matches!(shown.items.get(*i), Some(Item::Row(_)));
                let next = match (key, shown.at) {
                    (Key::Next, None) => (0..shown.items.len()).find(rows),
                    (Key::Next, Some(at)) => (at + 1..shown.items.len()).find(rows),
                    (_, None) => None,
                    (_, Some(at)) => (0..at).rev().find(rows),
                };
                let Some(next) = next else {
                    return Task::none();
                };
                shown.at = Some(next);
                shown.cursor = match shown.items[next] {
                    Item::Row(n) => shown.hits.get(n).map(Hit::id),
                    Item::Group(_) => None,
                };
                open_cursor(shown);
                let reveal = reveal(shown, next);
                Task::batch([reveal, self.fill()])
            }
            Key::Open => {
                open_cursor(shown);
                Task::none()
            }
            Key::Back => {
                shown.opened = None;
                Task::none()
            }
            Key::Escape => {
                if shown.opened.take().is_none() {
                    self.clear();
                }
                Task::none()
            }
            Key::Check => {
                if let Some(cursor) = shown.cursor {
                    shown.check(cursor, false);
                }
                Task::none()
            }
        }
    }
}

/// One account's results read on a blocking thread.
fn read(generation: u64, account: usize, target: &Target, query: Query) -> Task<Msg> {
    let Some(store) = target.store.clone() else {
        return Task::done(Msg::Found {
            generation,
            account,
            searched: Err("its store is not open".to_owned()),
        });
    };
    let apart = target.apart.clone();
    Task::perform(
        async move {
            store
                .try_read(move |r| r.searched(&query, apart.as_ref()))
                .await
                .map(Arc::new)
        },
        move |searched| Msg::Found {
            generation,
            account,
            searched,
        },
    )
}

/// A page's rows of one account, and where their words were found.
fn read_rows(
    generation: u64,
    account: usize,
    target: &Target,
    query: Query,
    hits: &[&Hit],
) -> Task<Msg> {
    let Some(store) = target.store.clone() else {
        return Task::none();
    };
    let asked: Vec<(ConversationId, LocalId)> =
        hits.iter().map(|h| (h.conversation, h.newest)).collect();
    // Only a row with a third line may have found its words elsewhere.
    let elsewhere: Vec<LocalId> = hits.iter().filter(|h| h.chips).map(|h| h.newest).collect();
    let apart = target.apart.clone();
    Task::perform(
        async move {
            store
                .try_read(move |r| {
                    let rows = r.rows(&asked, apart.as_ref())?;
                    let found = r.found_in(&query, &elsewhere)?;
                    Ok::<_, owl_store::StoreError>((rows, found))
                })
                .await
        },
        move |rows| Msg::Rows {
            generation,
            account,
            rows,
        },
    )
}

/// The items from the hits, under their groups, and their heights.
fn rebuild(shown: &mut Shown, clock: &Clock, today: Day) {
    shown.items.clear();
    shown.groups.clear();
    shown.years.clear();
    let mut group = None;
    for (n, hit) in shown.hits.iter().enumerate() {
        let day = clock.local(hit.date).day;
        let this = if day.year() < today.year() {
            *shown.years.entry(day.year()).or_insert(0) += 1;
            Group::Year(day.year())
        } else {
            Group::Days(Days::of(day, today))
        };
        if group != Some(this) {
            group = Some(this);
            shown.groups.push(shown.items.len());
            shown.items.push(Item::Group(this));
        }
        shown.items.push(Item::Row(n));
    }
    let hits = &shown.hits;
    shown.heights = Heights::new(shown.items.iter().map(|item| match item {
        Item::Group(_) => day_header::HEIGHT,
        Item::Row(n) if hits.get(*n).is_some_and(|h| h.chips) => row::HEIGHT_CHIPS,
        Item::Row(_) => row::HEIGHT,
    }));
    shown.at = shown
        .cursor
        .and_then(|id| find(&shown.items, &shown.hits, id));
    shown.offset = shown
        .offset
        .min(shown.heights.total() - shown.height)
        .max(0.0);
}

fn find(items: &[Item], hits: &[Hit], id: HitId) -> Option<usize> {
    items.iter().position(|item| match item {
        Item::Row(n) => hits.get(*n).is_some_and(|h| h.id() == id),
        Item::Group(_) => false,
    })
}

/// The cursor's conversation in the reader, as he opens it.
fn open_cursor(shown: &mut Shown) {
    shown.unasked = None;
    let hit = match shown.at.and_then(|at| shown.items.get(at)) {
        Some(Item::Row(n)) => shown.hits.get(*n).copied(),
        _ => None,
    };
    shown.opened = hit.and_then(|hit| {
        let account = shown.accounts.get(hit.account)?.target.id.clone();
        Some((
            account,
            Opened {
                conversation: hit.conversation,
                message: hit.newest,
                named: true,
            },
        ))
    });
}

/// Scrolls so that item `at` shows whole, below the sticky header.
fn reveal(shown: &mut Shown, at: usize) -> Task<Msg> {
    let Some(offset) = day_header::reveal(&shown.heights, at, shown.offset, shown.height) else {
        return Task::none();
    };
    shown.offset = offset.min(shown.heights.total() - shown.height).max(0.0);
    iced::widget::operation::scroll_to(
        scrollable_id(),
        AbsoluteOffset {
            x: None,
            y: Some(shown.offset),
        },
    )
}
