//! The list (window-reading.md, section 5): an account's inbox (folded),
//! Envoyés, Tout le courrier or "Pas pour les agents", newest first under
//! day headers, virtualised. Its entries come from the store in one read,
//! the rows on screen (a screen above and below) in pages of 100; a reload
//! on `changed` keeps the first row on screen where it was. `j` `k` walk
//! rows, folds and a fold's mails; selecting a conversation opens it in the
//! reader. Opening never marks it read (Sprint 6).

mod described;
mod view;

pub(crate) use described::row_words;
pub(crate) use view::reason;
pub use view::{Context, WIDTH};
pub(crate) use view::{Shown, conversation_row};

use std::collections::{HashMap, HashSet};
use std::sync::Arc;

use iced::widget::Id;
use iced::widget::scrollable::AbsoluteOffset;
use iced::{Size, Task};
use owl_store::{AgentsApart, ConversationId, EntryKind, Listing, RowRead};
use owl_types::{AccountId, LocalId};
use owl_words::when::Day;

use crate::clock::Clock;
use crate::stores::Store;
use crate::ui::{Heights, day_header, fold, row};

/// Rows read from the store at once.
pub const PAGE: usize = 100;
/// The list's height before iced says it.
const FIRST_HEIGHT: f32 = 1000.0;

/// Which list.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, Default)]
pub enum Place {
    #[default]
    Inbox,
    Sent,
    AllMail,
    SetApart,
}

impl Place {
    fn list(self) -> owl_store::List {
        match self {
            Place::Inbox => owl_store::List::Inbox,
            Place::Sent => owl_store::List::Sent,
            Place::AllMail => owl_store::List::AllMail,
            Place::SetApart => owl_store::List::SetApart,
        }
    }
}

/// Where the keys are: a conversation's row, a fold by its source, a
/// fold's mail. What stays the same across a reload.
#[derive(Debug, Clone, PartialEq, Eq, Hash)]
pub enum Spot {
    Conversation(ConversationId),
    Fold(String),
    Mail(LocalId),
}

/// What the reader shows: a conversation, by the message chosen in it.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct Opened {
    pub conversation: ConversationId,
    pub message: LocalId,
}

/// A day header's group.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Days {
    Today,
    Yesterday,
    ThisWeek,
    Earlier,
}

impl Days {
    pub(crate) fn of(day: Day, today: Day) -> Days {
        match today.to_days() - day.to_days() {
            ..=0 => Days::Today,
            1 => Days::Yesterday,
            2..7 => Days::ThisWeek,
            _ => Days::Earlier,
        }
    }
}

/// An item of the virtual list, by its place in the listing.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Item {
    Day(Days),
    /// `listing.entries[n]`, a conversation.
    Row(usize),
    /// `listing.folds[n]`'s head.
    Head(usize),
    /// A fold's mail, opened: `folds[n].mails[m]`.
    Mail(usize, usize),
    /// An open fold's card, closed under its mails.
    End(usize),
}

/// A page of rows to read: of the entries, or of a fold's mails.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub enum Page {
    Entries(usize),
    Mails(usize, usize),
}

/// The keys the list takes (section 12).
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Key {
    /// `j`.
    Next,
    /// `k`.
    Previous,
    /// Enter, `o`.
    Open,
    /// →.
    Expand,
    /// ←.
    Collapse,
    /// `u`, Escape: back to the list.
    Back,
}

#[derive(Debug, Clone)]
pub enum Message {
    Loaded {
        generation: u64,
        listing: Result<Arc<Listing>, String>,
    },
    Rows {
        generation: u64,
        rows: Result<Vec<RowRead>, String>,
    },
    /// Scrolled to `offset`, `height` of it on screen.
    Scrolled {
        offset: f32,
        height: f32,
    },
    Resized(Size),
    Press(Spot),
    Key(Key),
}

/// The list's scrollable, for the keys to scroll it.
pub fn scrollable_id() -> Id {
    Id::new("list")
}

pub struct List {
    clock: Clock,
    account: Option<AccountId>,
    place: Place,
    store: Option<Store>,
    apart: Option<AgentsApart>,
    listing: Arc<Listing>,
    /// Bumped by each read of the entries: answers of another are
    /// dropped.
    generation: u64,
    loading: bool,
    /// A `changed` came while reading: read again after.
    again: bool,
    today: Day,
    items: Vec<Item>,
    heights: Heights,
    /// The day headers' items, in order: the sticky header's.
    days: Vec<usize>,
    open_folds: HashSet<String>,
    /// Rows read, by the message they show.
    rows: HashMap<LocalId, RowRead>,
    /// Pages asked for since the entries were read.
    asked: HashSet<Page>,
    cursor: Option<Spot>,
    /// The cursor's item.
    at: Option<usize>,
    opened: Option<Opened>,
    offset: f32,
    height: f32,
}

impl List {
    pub fn new(clock: Clock) -> List {
        List {
            clock,
            account: None,
            place: Place::Inbox,
            store: None,
            apart: None,
            listing: Arc::default(),
            generation: 0,
            loading: false,
            again: false,
            today: clock.today(),
            items: Vec::new(),
            heights: Heights::default(),
            days: Vec::new(),
            open_folds: HashSet::new(),
            rows: HashMap::new(),
            asked: HashSet::new(),
            cursor: None,
            at: None,
            opened: None,
            offset: 0.0,
            height: FIRST_HEIGHT,
        }
    }

    pub fn place(&self) -> Place {
        self.place
    }

    /// What the reader shows.
    pub fn opened(&self) -> Option<Opened> {
        self.opened
    }

    pub fn cursor(&self) -> Option<&Spot> {
        self.cursor.as_ref()
    }

    pub fn listing(&self) -> &Listing {
        &self.listing
    }

    pub fn items(&self) -> &[Item] {
        &self.items
    }

    pub fn heights(&self) -> &Heights {
        &self.heights
    }

    /// Where the list is scrolled to.
    pub fn offset(&self) -> f32 {
        self.offset
    }

    /// The first item on screen, with what it is.
    pub fn first_visible(&self) -> Option<Spot> {
        self.anchor().map(|(spot, _)| spot)
    }

    /// `account`'s `place`, from `store`: read now. Another account or list
    /// starts at its top, with nothing selected; the same one keeps them.
    pub fn show(
        &mut self,
        account: AccountId,
        store: Store,
        apart: Option<AgentsApart>,
        place: Place,
    ) -> Task<Message> {
        let same = self.account.as_ref() == Some(&account) && self.place == place;
        if !same {
            self.account = Some(account);
            self.place = place;
            self.listing = Arc::default();
            self.rows.clear();
            self.open_folds.clear();
            self.cursor = None;
            self.opened = None;
            self.offset = 0.0;
            self.rebuild();
        }
        self.store = Some(store);
        self.apart = apart;
        self.loading = false;
        let read = self.read();
        if same {
            read
        } else {
            Task::batch([read, self.scroll_to(0.0)])
        }
    }

    /// The account's store changed: read again, once at a time.
    pub fn changed(&mut self) -> Task<Message> {
        if self.loading {
            self.again = true;
            return Task::none();
        }
        self.read()
    }

    /// No account to show.
    pub fn clear(&mut self) {
        *self = List::new(self.clock);
    }

    /// A minute went by: past midnight, the day headers and times move.
    pub fn tick(&mut self) {
        let today = self.clock.today();
        if today != self.today {
            self.today = today;
            self.rebuild();
        }
    }

    fn read(&mut self) -> Task<Message> {
        let Some(store) = self.store.clone() else {
            return Task::none();
        };
        self.generation += 1;
        self.loading = true;
        self.again = false;
        let generation = self.generation;
        let list = self.place.list();
        let apart = self.apart.clone();
        Task::perform(
            async move {
                match store.read(move |r| r.list(list, apart.as_ref())).await {
                    Ok(Ok(listing)) => Ok(Arc::new(listing)),
                    Ok(Err(e)) => Err(e.to_string()),
                    Err(e) => Err(e.to_string()),
                }
            },
            move |listing| Message::Loaded {
                generation,
                listing,
            },
        )
    }

    pub fn update(&mut self, message: Message) -> Task<Message> {
        match message {
            Message::Loaded {
                generation,
                listing,
            } => {
                if generation != self.generation {
                    return Task::none();
                }
                self.loading = false;
                let mut tasks = Vec::new();
                match listing {
                    Ok(listing) => tasks.push(self.loaded(listing)),
                    Err(e) => tracing::error!(error = %e, "a list does not read"),
                }
                if self.again {
                    tasks.push(self.read());
                }
                Task::batch(tasks)
            }
            Message::Rows { generation, rows } => {
                if generation != self.generation {
                    return Task::none();
                }
                match rows {
                    Ok(rows) => {
                        for row in rows {
                            self.rows.insert(row.message, row);
                        }
                    }
                    Err(e) => tracing::error!(error = %e, "a list's rows do not read"),
                }
                Task::none()
            }
            Message::Scrolled { offset, height } => {
                self.offset = offset;
                self.height = height;
                self.fill()
            }
            Message::Resized(size) => {
                self.height = size.height;
                self.fill()
            }
            Message::Press(spot) => {
                let at = self.find(&spot);
                self.cursor = Some(spot.clone());
                self.at = at;
                match spot {
                    Spot::Fold(source) => self.toggle(&source),
                    _ => {
                        self.open_cursor();
                        Task::none()
                    }
                }
            }
            Message::Key(key) => self.key(key),
        }
    }

    /// New entries: the items again, the first row on screen kept where
    /// it was.
    fn loaded(&mut self, listing: Arc<Listing>) -> Task<Message> {
        let anchor = self.anchor();
        self.listing = listing;
        self.asked.clear();
        self.open_folds
            .retain(|source| self.listing.folds.iter().any(|f| &f.source == source));
        self.rebuild();
        let mut tasks = Vec::new();
        if let Some((spot, delta)) = anchor
            && let Some(at) = self.find(&spot)
        {
            let offset = self.clamp(self.heights.top(at) - delta);
            if (offset - self.offset).abs() > 0.5 {
                self.offset = offset;
                tasks.push(self.scroll_to(offset));
            }
        } else {
            self.offset = self.clamp(self.offset);
        }
        tasks.push(self.fill());
        Task::batch(tasks)
    }

    /// The first item on screen that is a row, a fold or a mail, and how
    /// far below the top it is.
    fn anchor(&self) -> Option<(Spot, f32)> {
        let first = self.heights.at(self.offset);
        (first..self.items.len()).find_map(|i| {
            self.spot_of(i)
                .map(|spot| (spot, self.heights.top(i) - self.offset))
        })
    }

    fn clamp(&self, offset: f32) -> f32 {
        offset.min(self.heights.total() - self.height).max(0.0)
    }

    fn spot_of(&self, item: usize) -> Option<Spot> {
        match *self.items.get(item)? {
            Item::Row(n) => match self.listing.entries.get(n)?.kind {
                EntryKind::Conversation { id, .. } => Some(Spot::Conversation(id)),
                EntryKind::Fold(_) => None,
            },
            Item::Head(f) => Some(Spot::Fold(self.listing.folds.get(f)?.source.clone())),
            Item::Mail(f, m) => Some(Spot::Mail(self.listing.folds.get(f)?.mails.get(m)?.message)),
            Item::Day(_) | Item::End(_) => None,
        }
    }

    fn find(&self, spot: &Spot) -> Option<usize> {
        (0..self.items.len()).find(|i| self.spot_of(*i).as_ref() == Some(spot))
    }

    /// The items from the entries, the open folds' mails among them, and
    /// their heights.
    fn rebuild(&mut self) {
        let listing = Arc::clone(&self.listing);
        self.items.clear();
        self.days.clear();
        let mut group = None;
        for (n, entry) in listing.entries.iter().enumerate() {
            let days = Days::of(self.clock.local(entry.date).day, self.today);
            if group != Some(days) {
                group = Some(days);
                self.days.push(self.items.len());
                self.items.push(Item::Day(days));
            }
            match entry.kind {
                EntryKind::Conversation { .. } => self.items.push(Item::Row(n)),
                EntryKind::Fold(f) => {
                    self.items.push(Item::Head(f));
                    let Some(fold) = listing.folds.get(f) else {
                        continue;
                    };
                    if self.open_folds.contains(&fold.source) {
                        self.items
                            .extend((0..fold.mails.len()).map(|m| Item::Mail(f, m)));
                        self.items.push(Item::End(f));
                    }
                }
            }
        }
        self.heights = Heights::new(self.items.iter().map(|item| self.height_of(*item)));
        self.at = self.cursor.as_ref().and_then(|spot| self.find(spot));
    }

    fn height_of(&self, item: Item) -> f32 {
        match item {
            Item::Day(_) => day_header::HEIGHT,
            Item::Row(n) => match self.listing.entries.get(n).map(|e| e.kind) {
                Some(EntryKind::Conversation { chips: true, .. }) => row::HEIGHT_CHIPS,
                _ => row::HEIGHT,
            },
            Item::Head(f) => {
                let open = self
                    .listing
                    .folds
                    .get(f)
                    .is_some_and(|fold| self.open_folds.contains(&fold.source));
                if open {
                    fold::HEAD_OPEN
                } else {
                    fold::HEAD_CLOSED
                }
            }
            Item::Mail(..) => fold::MAIL,
            Item::End(_) => fold::END,
        }
    }

    /// The items built: those on screen and a row's height around, for a
    /// wheel's step (a screen above and below is read, not built).
    fn on_screen(&self) -> std::ops::Range<usize> {
        self.heights
            .range(self.offset - row::HEIGHT, self.height + 2.0 * row::HEIGHT)
    }

    /// The pages of the rows on screen, and a screen above and below, not
    /// asked for yet: read.
    fn fill(&mut self) -> Task<Message> {
        let range = self
            .heights
            .range(self.offset - self.height, self.height * 3.0);
        let mut pages = Vec::new();
        for item in &self.items[range] {
            let page = match *item {
                Item::Row(n) => Page::Entries(n / PAGE),
                Item::Mail(f, m) => Page::Mails(f, m / PAGE),
                _ => continue,
            };
            if self.asked.insert(page) {
                pages.push(page);
            }
        }
        let Some(store) = self.store.clone() else {
            return Task::none();
        };
        Task::batch(
            pages
                .into_iter()
                .map(|page| self.read_page(store.clone(), page)),
        )
    }

    fn read_page(&self, store: Store, page: Page) -> Task<Message> {
        let asked: Vec<(ConversationId, LocalId)> = match page {
            Page::Entries(p) => self
                .listing
                .entries
                .iter()
                .skip(p * PAGE)
                .take(PAGE)
                .filter_map(|e| match e.kind {
                    EntryKind::Conversation { id, newest, .. } => Some((id, newest)),
                    EntryKind::Fold(_) => None,
                })
                .collect(),
            Page::Mails(f, p) => self
                .listing
                .folds
                .get(f)
                .map(|fold| {
                    fold.mails
                        .iter()
                        .skip(p * PAGE)
                        .take(PAGE)
                        .map(|m| (m.conversation, m.message))
                        .collect()
                })
                .unwrap_or_default(),
        };
        let apart = self.apart.clone();
        let generation = self.generation;
        Task::perform(
            async move {
                match store.read(move |r| r.rows(&asked, apart.as_ref())).await {
                    Ok(Ok(rows)) => Ok(rows),
                    Ok(Err(e)) => Err(e.to_string()),
                    Err(e) => Err(e.to_string()),
                }
            },
            move |rows| Message::Rows { generation, rows },
        )
    }

    fn scroll_to(&self, offset: f32) -> Task<Message> {
        iced::widget::operation::scroll_to(
            scrollable_id(),
            AbsoluteOffset {
                x: None,
                y: Some(offset),
            },
        )
    }

    fn key(&mut self, key: Key) -> Task<Message> {
        match key {
            Key::Next | Key::Previous => {
                let from = self.at;
                let next = match (key, from) {
                    (Key::Next, None) => (0..self.items.len()).find(|i| self.stop(*i)),
                    (Key::Next, Some(at)) => (at + 1..self.items.len()).find(|i| self.stop(*i)),
                    (_, None) => None,
                    (_, Some(at)) => (0..at).rev().find(|i| self.stop(*i)),
                };
                let Some(next) = next else {
                    return Task::none();
                };
                self.cursor = self.spot_of(next);
                self.at = Some(next);
                self.open_cursor();
                Task::batch([self.reveal(next), self.fill()])
            }
            Key::Open => match self.cursor.clone() {
                Some(Spot::Fold(source)) => self.toggle(&source),
                Some(_) => {
                    self.open_cursor();
                    Task::none()
                }
                None => Task::none(),
            },
            Key::Expand => match self.cursor.clone() {
                Some(Spot::Fold(source)) if !self.open_folds.contains(&source) => {
                    self.toggle(&source)
                }
                _ => Task::none(),
            },
            Key::Collapse => {
                let source = match (&self.cursor, self.at.and_then(|at| self.items.get(at))) {
                    (Some(Spot::Fold(source)), _) => Some(source.clone()),
                    (_, Some(Item::Mail(f, _))) => {
                        self.listing.folds.get(*f).map(|fold| fold.source.clone())
                    }
                    _ => None,
                };
                match source {
                    Some(source) if self.open_folds.contains(&source) => {
                        self.cursor = Some(Spot::Fold(source.clone()));
                        self.toggle(&source)
                    }
                    _ => Task::none(),
                }
            }
            Key::Back => {
                self.opened = None;
                Task::none()
            }
        }
    }

    /// What `j` and `k` stop at: rows, folds, a fold's mails.
    fn stop(&self, item: usize) -> bool {
        matches!(
            self.items.get(item),
            Some(Item::Row(_) | Item::Head(_) | Item::Mail(..))
        )
    }

    /// The cursor's conversation in the reader; a fold opens no
    /// conversation.
    fn open_cursor(&mut self) {
        self.opened = match (
            self.cursor.as_ref(),
            self.at.and_then(|at| self.items.get(at)),
        ) {
            (Some(Spot::Conversation(id)), Some(Item::Row(n))) => {
                match self.listing.entries.get(*n).map(|e| e.kind) {
                    Some(EntryKind::Conversation { newest, .. }) => Some(Opened {
                        conversation: *id,
                        message: newest,
                    }),
                    _ => None,
                }
            }
            (Some(Spot::Mail(message)), Some(Item::Mail(f, m))) => self
                .listing
                .folds
                .get(*f)
                .and_then(|fold| fold.mails.get(*m))
                .map(|mail| Opened {
                    conversation: mail.conversation,
                    message: *message,
                }),
            _ => None,
        };
    }

    /// A fold opened or closed, the cursor kept in view.
    fn toggle(&mut self, source: &str) -> Task<Message> {
        if !self.open_folds.remove(source) {
            self.open_folds.insert(source.to_owned());
        }
        self.opened = None;
        self.rebuild();
        self.offset = self.clamp(self.offset);
        let reveal = match self.at {
            Some(at) => self.reveal(at),
            None => Task::none(),
        };
        Task::batch([reveal, self.fill()])
    }

    /// Scrolls so that item `at` shows whole, below the sticky header.
    fn reveal(&mut self, at: usize) -> Task<Message> {
        let top = self.heights.top(at);
        let bottom = top + self.heights.height(at);
        let offset = if top - day_header::HEIGHT < self.offset {
            (top - day_header::HEIGHT).max(0.0)
        } else if bottom > self.offset + self.height {
            bottom - self.height
        } else {
            return Task::none();
        };
        self.offset = self.clamp(offset);
        self.scroll_to(self.offset)
    }
}
