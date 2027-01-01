//! The list (window-reading.md, section 5): an account's inbox (folded),
//! Envoyés, Tout le courrier or "Pas pour les agents", newest first under
//! day headers, virtualised. Its entries come from the store in one read,
//! the rows on screen (a screen above and below) in pages of 100; a reload
//! on `changed` keeps the first row on screen where it was. `j` `k` walk
//! rows, folds and a fold's mails; selecting a conversation opens it in the
//! reader, which marks it read (Sprint 6). Rows are checked (a box, `x`,
//! Shift for a range, "Tout cocher"); a gesture that takes the open
//! conversation out of the list opens the next one down.

mod described;
mod moves;
mod view;

pub(crate) use described::{batch_bar as batch_described, row_tools, row_words};
pub(crate) use view::saved_when;
pub(crate) use view::{
    Batch, Shown, batch_bar, check_hint, conversation_row, refused_words, with_actions,
};
pub use view::{Context, LINE, WIDTH, left_words, pane};
pub(crate) use view::{head, reason};

use std::collections::{HashMap, HashSet};
use std::sync::Arc;

use iced::widget::Id;
use iced::widget::scrollable::AbsoluteOffset;
use iced::{Size, Task};
use owl_link::ShowPlace;
use owl_store::{AgentsApart, ConversationId, EntryKind, Listing, RowRead};
use owl_types::{AccountId, LocalId};
use owl_words::when::Day;

use crate::clock::Clock;
use crate::stores::Store;
use crate::triage::{Act, Checks, MOST};
use crate::ui::motion::{Motion, Pose, Tween};
use crate::ui::{Heights, day_header, fold, row};
pub use moves::Piece;
use moves::{Before, Gone, Key as Kept, Moves};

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
    /// "Plus tard": what is set aside, soonest first.
    Later,
    /// Brouillons: the account's drafts (writing.md, section 8), drawn by
    /// [`crate::sending`], not a list of conversations.
    Drafts,
    /// Boîte d'envoi, while something waits (section 6): the same.
    Outbox,
    /// Corbeille (triage.md, section 11), before Spam, where the server
    /// has a `\Trash` and moves: what is in the Trash, and its way back.
    Trash,
    /// Spam (spam.md, section 3), last, where the server announces
    /// `\Junk`.
    Spam,
}

impl Place {
    /// The store's list of conversations it shows; none for the places
    /// of writing.
    fn list(self) -> Option<owl_store::List> {
        Some(match self {
            Place::Inbox => owl_store::List::Inbox,
            Place::Sent => owl_store::List::Sent,
            Place::AllMail => owl_store::List::AllMail,
            Place::SetApart => owl_store::List::SetApart,
            Place::Later => owl_store::List::Later,
            Place::Trash => owl_store::List::Trash,
            Place::Spam => owl_store::List::Spam,
            Place::Drafts | Place::Outbox => return None,
        })
    }

    /// Brouillons or Boîte d'envoi: drawn by [`crate::sending`].
    pub fn writing(self) -> bool {
        self.list().is_none()
    }

    /// Every place, in the sidebar's order.
    pub const ALL: [Place; 9] = [
        Place::Inbox,
        Place::Sent,
        Place::AllMail,
        Place::SetApart,
        Place::Later,
        Place::Drafts,
        Place::Outbox,
        Place::Trash,
        Place::Spam,
    ];

    /// Its name on the window's command line (`--place`, daily-use.md
    /// section 3.6): the link's.
    pub fn name(self) -> &'static str {
        ShowPlace::from(self).name()
    }

    /// The place `name` names.
    pub fn named(name: &str) -> Option<Place> {
        ShowPlace::named(name).map(Place::from)
    }
}

/// The place `show` names, as the window shows it.
impl From<ShowPlace> for Place {
    fn from(place: ShowPlace) -> Place {
        match place {
            ShowPlace::Inbox => Place::Inbox,
            ShowPlace::Sent => Place::Sent,
            ShowPlace::All => Place::AllMail,
            ShowPlace::SetApart => Place::SetApart,
            ShowPlace::Later => Place::Later,
            ShowPlace::Drafts => Place::Drafts,
            ShowPlace::Outbox => Place::Outbox,
            ShowPlace::Trash => Place::Trash,
            ShowPlace::Spam => Place::Spam,
        }
    }
}

impl From<Place> for ShowPlace {
    fn from(place: Place) -> ShowPlace {
        match place {
            Place::Inbox => ShowPlace::Inbox,
            Place::Sent => ShowPlace::Sent,
            Place::AllMail => ShowPlace::All,
            Place::SetApart => ShowPlace::SetApart,
            Place::Later => ShowPlace::Later,
            Place::Drafts => ShowPlace::Drafts,
            Place::Outbox => ShowPlace::Outbox,
            Place::Trash => ShowPlace::Trash,
            Place::Spam => ShowPlace::Spam,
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
    /// `message` was named (a search hit, a notification, a mail of a
    /// fold): the page opens on it (smoothness.md, section 5.2).
    pub named: bool,
}

/// A day header's group.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Days {
    Today,
    Yesterday,
    ThisWeek,
    Earlier,
    /// Plus tard's one header: what hocus-owl set aside, and its label.
    Later,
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
    /// A piece of what the store no longer lists, while it leaves (opening.md
    /// section 6.1): `moves.ghosts[n]`'s.
    Gone(usize, Piece),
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
    /// `x`: the cursor's conversation checked, or not.
    Check,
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
    /// A row's box: checked or not; with Shift, the rows from the last
    /// one checked.
    Check {
        conversation: ConversationId,
        range: bool,
    },
    /// "Tout cocher", or "Tout décocher" once all are.
    CheckAll,
    /// "Décocher", `* n`.
    Uncheck,
    /// A gesture on a row (its hover's), or on the checked ones (the
    /// batch bar's): the window sends it.
    Act(Act, Option<ConversationId>),
    /// A fold's "Ranger", by its source: the window sends its
    /// conversations as the list shows them.
    ArchiveFold(String),
    /// "Se désabonner" on a fold (its newest mail) or a row: the window
    /// asks the background process, or opens the sender's page.
    Unsubscribe(owl_types::LocalId, owl_facts::Unsubscribe),
    /// The pointer came over a fold's head, by its source, or left it.
    Hover(Option<String>),
    /// The Plus tard picker: the window keeps it.
    Later(crate::later::Msg),
    /// The batch bar's "Corbeille": the window asks first.
    Trash,
    /// A row's "brouillon en cours": the window opens the draft, under its
    /// conversation.
    OpenDraft {
        draft: owl_types::DraftId,
        conversation: ConversationId,
    },
}

/// The list's scrollable, for the keys to scroll it.
pub fn scrollable_id() -> Id {
    Id::new("list")
}

/// The empty inbox's drawing (smoothness.md, section 3.2): still, or
/// settling for [`SETTLE`](crate::ui::asleep::SETTLE) when the inbox
/// emptied while shown.
#[derive(Debug, Clone, Default)]
enum Asleep {
    #[default]
    Still,
    /// The inbox emptied: it settles once the rows that left are gone.
    Due,
    Settling(Tween),
}

/// Where the read of the list's entries stands.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum Read {
    Idle,
    Running,
    /// A `changed` came while it ran: read again after.
    Again,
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
    reading: Read,
    today: Day,
    items: Vec<Item>,
    heights: Heights,
    /// The day headers' items, in order: the sticky header's.
    days: Vec<usize>,
    open_folds: HashSet<String>,
    /// The fold under the pointer: its head shows "Se désabonner".
    hovered: Option<String>,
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
    /// Its width, once iced says it: the empty inbox's drawing's room.
    width: f32,
    checked: Checks<ConversationId>,
    /// A gesture of this window takes these out of the list: when the
    /// open one is among them, the next one down opens, at this item.
    leaving: Option<(HashSet<ConversationId>, usize)>,
    /// The conversation the list opened by itself, the open one gone by
    /// a gesture: not his until he acts in it or stays on it (triage.md,
    /// section 2).
    unasked: Option<ConversationId>,
    motion: Motion,
    moves: Moves,
    /// The listing shown is this list's, read since it was shown: a new
    /// one moves from it.
    read_once: bool,
    asleep: Asleep,
    /// The account's copy is listing headers: the rows it brings appear
    /// still (smoothness.md, section 1.3).
    copy_lists: bool,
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
            reading: Read::Idle,
            today: clock.today(),
            items: Vec::new(),
            heights: Heights::default(),
            hovered: None,
            days: Vec::new(),
            open_folds: HashSet::new(),
            rows: HashMap::new(),
            asked: HashSet::new(),
            cursor: None,
            at: None,
            opened: None,
            offset: 0.0,
            height: FIRST_HEIGHT,
            width: view::WIDTH,
            checked: Checks::default(),
            leaving: None,
            unasked: None,
            motion: Motion::default(),
            moves: Moves::default(),
            read_once: false,
            asleep: Asleep::Still,
            copy_lists: false,
        }
    }

    /// Whether the account's copy is listing headers: a frame for each of
    /// the rows it brings, 300 a second, would be a copy's frames.
    pub fn copy_lists(&mut self, lists: bool) {
        self.copy_lists = lists;
    }

    /// Whether movements start, and the clock they run on: what left
    /// moving is ended when they no longer do.
    pub fn set_motion(&mut self, motion: Motion) {
        if !motion.moves && self.moves.moving() {
            self.moves.still();
            self.rebuild();
            self.offset = self.clamp(self.offset);
        }
        if !motion.moves {
            self.asleep = Asleep::Still;
        }
        self.motion = motion;
    }

    /// Something moves: frames are drawn.
    pub fn moving(&self) -> bool {
        self.moves.moving()
            || match &self.asleep {
                Asleep::Still => false,
                Asleep::Due => true,
                Asleep::Settling(tween) => tween.moving(self.motion.now()),
            }
    }

    /// The inbox, read and holding nothing, what left gone: its drawing
    /// shows in the list's place, unless the account's copy is still
    /// listing its mail (`filling`: the copy panel says so).
    pub fn asleep(&self, filling: bool) -> bool {
        self.place == Place::Inbox
            && self.read_once
            && !filling
            && self.listing.entries.is_empty()
            && self.items.is_empty()
    }

    /// How far the drawing has settled, from 0 to 1; `None` at rest.
    fn settling(&self) -> Option<f32> {
        match &self.asleep {
            Asleep::Still => None,
            Asleep::Due => Some(0.0),
            Asleep::Settling(tween) => Some(tween.at(self.motion.now())),
        }
    }

    /// A frame: what is done moving is dropped, the heights follow what
    /// closes or opens.
    pub fn frame(&mut self) {
        let now = self.motion.now();
        let heights = self.moves.heights_move(now);
        if self.moves.frame(now) {
            self.rebuild();
        } else if heights {
            self.heights = self.measure();
        }
        self.offset = self.clamp(self.offset);
        self.asleep = match std::mem::take(&mut self.asleep) {
            Asleep::Due if self.items.is_empty() => self
                .motion
                .start(crate::ui::asleep::SETTLE)
                .map_or(Asleep::Still, Asleep::Settling),
            Asleep::Settling(tween) if !tween.moving(now) => Asleep::Still,
            asleep => asleep,
        };
    }

    /// An undo was asked: what it brings back returns from where it went.
    pub fn undoing(&mut self) {
        self.moves.undoing(self.motion.now());
    }

    /// What moves, for the view.
    pub(crate) fn moves(&self) -> &Moves {
        &self.moves
    }

    /// Now, on the clock motion runs on.
    pub(crate) fn motion_now(&self) -> std::time::Instant {
        self.motion.now()
    }

    /// Where item `i` is now, and how much of it shows, as it moves
    /// (opening.md, section 6.1).
    pub fn pose(&self, i: usize) -> Pose {
        let Some(item) = self.items.get(i).copied() else {
            return Pose::REST;
        };
        let now = self.motion.now();
        match item {
            Item::Gone(g, piece) => self.moves.ghost(g, piece, now),
            _ => self
                .entering_key(item)
                .and_then(|key| self.moves.entering(&key, piece_of(item), now))
                .map_or(Pose::REST, |posed| posed.pose),
        }
    }

    pub fn place(&self) -> Place {
        self.place
    }

    /// What the reader shows.
    pub fn opened(&self) -> Option<Opened> {
        self.opened
    }

    /// The conversation open, when the list opened it by itself after a
    /// gesture and it is not his yet.
    pub fn unasked(&self) -> Option<ConversationId> {
        self.opened
            .map(|o| o.conversation)
            .filter(|c| self.unasked == Some(*c))
    }

    /// He acted in the conversation open, or stayed on it.
    pub fn his(&mut self) {
        self.unasked = None;
    }

    pub fn cursor(&self) -> Option<&Spot> {
        self.cursor.as_ref()
    }

    /// The account shown.
    pub fn account(&self) -> Option<&AccountId> {
        self.account.as_ref()
    }

    /// The conversations checked, newest first, at most [`MOST`].
    pub fn checked(&self) -> Vec<ConversationId> {
        self.checked.picked(self.conversations(), |id| *id)
    }

    pub fn is_checked(&self, conversation: ConversationId) -> bool {
        self.checked.contains(conversation)
    }

    /// The list's conversations, newest first, folds left out.
    fn conversations(&self) -> impl Iterator<Item = ConversationId> + '_ {
        self.listing.entries.iter().filter_map(|e| match e.kind {
            EntryKind::Conversation { id, .. } => Some(id),
            EntryKind::Fold(_) => None,
        })
    }

    /// Every conversation "Tout cocher" takes is checked: it says "Tout
    /// décocher".
    pub fn all_checked(&self) -> bool {
        self.checked.all(self.conversations())
    }

    /// The list holds more than a gesture takes: "les 10 000 plus récentes".
    pub fn over_most(&self) -> bool {
        self.conversations().nth(MOST).is_some()
    }

    /// A conversation's row, once read.
    pub fn row_of(&self, conversation: ConversationId) -> Option<&RowRead> {
        self.listing.entries.iter().find_map(|e| match e.kind {
            EntryKind::Conversation { id, newest, .. } if id == conversation => {
                self.rows.get(&newest)
            }
            _ => None,
        })
    }

    /// The conversations a fold lists as shown, newest first: what its
    /// "Ranger" takes, never mail come since.
    pub fn fold_conversations(&self, source: &str) -> Vec<ConversationId> {
        let Some(fold) = self.listing.folds.iter().find(|f| f.source == source) else {
            return Vec::new();
        };
        let mut seen = HashSet::new();
        fold.mails
            .iter()
            .map(|m| m.conversation)
            .filter(|c| seen.insert(*c))
            .collect()
    }

    /// A conversation opened from elsewhere than the list's rows (a reply's
    /// draft in Brouillons): the reader shows it, the cursor stays.
    pub fn open_elsewhere(&mut self, opened: Opened) {
        self.unasked = None;
        self.opened = Some(opened);
    }

    /// A conversation opened from outside the window (a notification's
    /// click): the reader shows it, and the cursor goes to its row when the
    /// list shows one.
    pub fn open_from_outside(&mut self, opened: Opened) -> Task<Message> {
        self.unasked = None;
        self.opened = Some(opened);
        let row = self.items.iter().position(|item| {
            match item {
            Item::Row(n) => self.listing.entries.get(*n).is_some_and(|e| {
                matches!(e.kind, EntryKind::Conversation { id, .. } if id == opened.conversation)
            }),
            _ => false,
        }
        });
        match row {
            Some(at) => {
                self.cursor = Some(Spot::Conversation(opened.conversation));
                self.at = Some(at);
                self.reveal(at)
            }
            None => Task::none(),
        }
    }

    /// A gesture took `conversations` out of the list: once it is read
    /// again without the open one, the next one down opens (the previous
    /// at its end), as the mockup does.
    pub fn leave(&mut self, conversations: &[ConversationId]) {
        if let (Some(opened), Some(at)) = (self.opened, self.at)
            && conversations.contains(&opened.conversation)
        {
            self.leaving = Some((conversations.iter().copied().collect(), at));
        }
    }

    /// After a gesture on what was checked.
    pub fn uncheck(&mut self) {
        self.checked.clear();
    }

    pub fn listing(&self) -> &Listing {
        &self.listing
    }

    /// Where item `i` starts, from the list's top as it is scrolled.
    pub fn item_top(&self, i: usize) -> f32 {
        self.heights.top(i) - self.offset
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
            self.uncheck();
            self.leaving = None;
            self.moves = Moves::default();
            self.read_once = false;
            self.asleep = Asleep::Still;
            self.rebuild();
        }
        self.store = Some(store);
        self.apart = apart;
        self.reading = Read::Idle;
        let read = self.read();
        if same {
            read
        } else {
            Task::batch([read, self.scroll_to(0.0)])
        }
    }

    /// The account's store changed: read again, once at a time.
    pub fn changed(&mut self) -> Task<Message> {
        if self.reading != Read::Idle {
            self.reading = Read::Again;
            return Task::none();
        }
        self.read()
    }

    /// Whether a row on screen shows a mail here by its headers only: a
    /// copy bringing bodies changes what it shows (smoothness.md, section
    /// 1.3), where it changes no other row.
    pub fn waits_for_bodies(&self) -> bool {
        self.items[self.on_screen()].iter().any(|item| match *item {
            Item::Row(n) => match self.listing.entries.get(n).map(|e| e.kind) {
                Some(EntryKind::Conversation { newest, .. }) => {
                    self.rows.get(&newest).is_some_and(|row| row.headers_only)
                }
                _ => false,
            },
            Item::Mail(f, m) => self
                .listing
                .folds
                .get(f)
                .and_then(|fold| fold.mails.get(m))
                .and_then(|mail| self.rows.get(&mail.message))
                .is_some_and(|row| row.headers_only),
            _ => false,
        })
    }

    /// No account to show.
    pub fn clear(&mut self) {
        let motion = std::mem::take(&mut self.motion);
        *self = List::new(self.clock);
        self.motion = motion;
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
        let Some(list) = self.place.list() else {
            return Task::none();
        };
        self.generation += 1;
        self.reading = Read::Running;
        let generation = self.generation;
        let apart = self.apart.clone();
        Task::perform(
            async move {
                store
                    .try_read(move |r| r.list(list, apart.as_ref()))
                    .await
                    .map(Arc::new)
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
                let again = self.reading == Read::Again;
                self.reading = Read::Idle;
                let mut tasks = Vec::new();
                match listing {
                    Ok(listing) => tasks.push(self.loaded(listing)),
                    Err(e) => tracing::error!(error = %e, "a list does not read"),
                }
                if again {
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
                self.width = size.width;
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
            Message::Check {
                conversation,
                range,
            } => {
                self.check(conversation, range);
                Task::none()
            }
            Message::CheckAll => {
                let order: Vec<ConversationId> = self.conversations().take(MOST).collect();
                self.checked.toggle_all(&order);
                Task::none()
            }
            Message::Hover(source) => {
                self.hovered = source;
                Task::none()
            }
            Message::Uncheck => {
                self.uncheck();
                Task::none()
            }
            // The window sends them, keeps the picker, asks for the Trash.
            Message::Act(..)
            | Message::ArchiveFold(_)
            | Message::Unsubscribe(..)
            | Message::Later(_)
            | Message::Trash
            | Message::OpenDraft { .. } => Task::none(),
        }
    }

    /// `conversation` checked or not; with `range`, every conversation
    /// from the last one checked to it, checked.
    fn check(&mut self, conversation: ConversationId, range: bool) {
        let order: Vec<ConversationId> = self.conversations().collect();
        self.checked.check(conversation, range, &order);
    }

    /// New entries: the items again, the first row on screen kept where
    /// it was; at the list's top, the top: new mail shows as it arrives
    /// (opening.md, section 6.1).
    fn loaded(&mut self, listing: Arc<Listing>) -> Task<Message> {
        let anchor = if self.offset > 0.0 {
            self.anchor()
        } else {
            None
        };
        if self.read_once && self.motion.moves {
            let before = Before {
                listing: &self.listing,
                order: self.order(),
                rows: &self.rows,
                open_folds: &self.open_folds,
            };
            self.moves.read(&before, &listing, self.motion.now());
        }
        // Emptied under the eyes: the drawing settles; opened on an empty
        // inbox, it is still from the start.
        let emptied = self.place == Place::Inbox
            && self.read_once
            && !self.listing.entries.is_empty()
            && listing.entries.is_empty();
        self.asleep = if !listing.entries.is_empty() {
            Asleep::Still
        } else if emptied && self.motion.moves {
            Asleep::Due
        } else {
            std::mem::take(&mut self.asleep)
        };
        self.read_once = true;
        self.listing = listing;
        self.asked.clear();
        self.open_folds
            .retain(|source| self.listing.folds.iter().any(|f| &f.source == source));
        let present: HashSet<ConversationId> = self.conversations().collect();
        self.checked.keep(&present);
        self.rebuild();
        self.next_after_leaving();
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
        // What arrives below or above the screen is there when it is
        // scrolled to: drawn still, it asks no frame; what a copy lists,
        // too (smoothness.md, section 1.3).
        let shown: HashSet<Kept> = if self.copy_lists {
            HashSet::new()
        } else {
            self.items[self.on_screen()]
                .iter()
                .filter_map(|item| self.entering_key(*item))
                .collect()
        };
        self.moves.arrived_on(&shown);
        tasks.push(self.fill());
        Task::batch(tasks)
    }

    /// The open conversation left the list through this window's
    /// gesture: the row now where it was opens, else the one before.
    fn next_after_leaving(&mut self) {
        let Some((gone, at)) = self.leaving.take() else {
            return;
        };
        let Some(opened) = self.opened else {
            return;
        };
        if !gone.contains(&opened.conversation) || self.at.is_some() {
            return;
        }
        let row = |i: &usize| matches!(self.items.get(*i), Some(Item::Row(_)));
        let next = (at..self.items.len())
            .find(row)
            .or_else(|| (0..at.min(self.items.len())).rev().find(row));
        self.at = next;
        self.cursor = next.and_then(|i| self.spot_of(i));
        self.open_cursor();
        self.unasked = self.opened.map(|o| o.conversation);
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
            Item::Day(_) | Item::End(_) | Item::Gone(..) => None,
        }
    }

    /// The entries and what leaves, in the order shown, once each: its
    /// key, the day it shows under, and whether it is on screen.
    fn order(&self) -> Vec<(Kept, Days, bool)> {
        let screen = self.on_screen();
        let mut days = Days::Today;
        let mut order: Vec<(Kept, Days, bool)> = Vec::new();
        for (i, item) in self.items.iter().enumerate() {
            let key = match *item {
                Item::Day(d) => {
                    days = d;
                    None
                }
                Item::Row(n) => self
                    .listing
                    .entries
                    .get(n)
                    .and_then(|e| Kept::of(&self.listing, e.kind)),
                Item::Head(f) => self
                    .listing
                    .folds
                    .get(f)
                    .map(|fold| Kept::Fold(fold.source.clone())),
                Item::Gone(g, Piece::Row | Piece::Head) => {
                    self.moves.ghosts.get(g).map(|ghost| ghost.key.clone())
                }
                _ => None,
            };
            let on = screen.contains(&i);
            match key {
                Some(key) => order.push((key, days, on)),
                // A fold's pieces under its head: on screen if any is.
                None if on => {
                    if let Some(last) = order.last_mut()
                        && matches!(item, Item::Mail(..) | Item::End(_) | Item::Gone(..))
                    {
                        last.2 = true;
                    }
                }
                None => {}
            }
        }
        order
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
        // What leaves shows where it was: before the entry it was above.
        let mut before: HashMap<Kept, Vec<usize>> = HashMap::new();
        let mut at_end = Vec::new();
        if !self.moves.ghosts.is_empty() {
            let listed: HashSet<Kept> = listing
                .entries
                .iter()
                .filter_map(|e| Kept::of(&listing, e.kind))
                .collect();
            for (g, ghost) in self.moves.ghosts.iter().enumerate() {
                match &ghost.before {
                    Some(key) if listed.contains(key) => {
                        before.entry(key.clone()).or_default().push(g);
                    }
                    _ => at_end.push(g),
                }
            }
        }
        for (n, entry) in listing.entries.iter().enumerate() {
            if !before.is_empty()
                && let Some(ghosts) = Kept::of(&listing, entry.kind).and_then(|k| before.get(&k))
            {
                for g in ghosts.clone() {
                    self.push_ghost(g, &mut group);
                }
            }
            // Plus tard is by due time: one header over all. One kept at the
            // top (Non lu) heads the inbox under today, as the mockup does.
            let days = if self.place == Place::Later {
                Days::Later
            } else if let EntryKind::Conversation { on_top: true, .. } = entry.kind {
                Days::Today
            } else {
                Days::of(self.clock.local(entry.date).day, self.today)
            };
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
        for g in at_end {
            self.push_ghost(g, &mut group);
        }
        self.heights = self.measure();
        self.at = self.cursor.as_ref().and_then(|spot| self.find(spot));
    }

    /// Ghost `g`'s pieces, under its day's header.
    fn push_ghost(&mut self, g: usize, group: &mut Option<Days>) {
        let Some(ghost) = self.moves.ghosts.get(g) else {
            return;
        };
        if *group != Some(ghost.days) {
            *group = Some(ghost.days);
            self.days.push(self.items.len());
            self.items.push(Item::Day(ghost.days));
        }
        match &ghost.gone {
            Gone::Row { .. } => self.items.push(Item::Gone(g, Piece::Row)),
            Gone::Fold { fold, open } => {
                self.items.push(Item::Gone(g, Piece::Head));
                if *open {
                    let mails = fold.mails.len();
                    self.items
                        .extend((0..mails).map(|m| Item::Gone(g, Piece::Mail(m))));
                    self.items.push(Item::Gone(g, Piece::End));
                }
            }
        }
    }

    /// The items' heights as they show now: what leaves or comes back
    /// closes or opens.
    fn measure(&self) -> Heights {
        if !self.moves.moving() {
            return Heights::new(self.items.iter().map(|item| self.whole_height(*item)));
        }
        let now = self.motion.now();
        // Only what comes back while it closed opens again.
        let backs = self.moves.backs();
        Heights::new(self.items.iter().map(|item| {
            let item = *item;
            let kept = match item {
                Item::Gone(g, piece) => self.moves.ghost(g, piece, now).height,
                Item::Row(_) | Item::Head(_) | Item::Mail(..) | Item::End(_) if backs => self
                    .entering_key(item)
                    .and_then(|key| self.moves.entering(&key, piece_of(item), now))
                    .map_or(1.0, |posed| posed.pose.height),
                _ => 1.0,
            };
            self.whole_height(item) * kept
        }))
    }

    /// The entry an item shows, when it is coming into the list.
    pub(crate) fn entering_key(&self, item: Item) -> Option<Kept> {
        if self.moves.entering.is_empty() {
            return None;
        }
        let key = match item {
            Item::Row(n) => Kept::of(&self.listing, self.listing.entries.get(n)?.kind)?,
            Item::Head(f) | Item::Mail(f, _) | Item::End(f) => {
                Kept::Fold(self.listing.folds.get(f)?.source.clone())
            }
            Item::Day(_) | Item::Gone(..) => return None,
        };
        self.moves.entering.contains_key(&key).then_some(key)
    }

    /// An item's height when it stands still.
    fn whole_height(&self, item: Item) -> f32 {
        match item {
            Item::Day(_) => day_header::HEIGHT,
            Item::Gone(g, piece) => match (self.moves.ghosts.get(g).map(|g| &g.gone), piece) {
                (Some(Gone::Row { chips: true, .. }), _) => row::HEIGHT_CHIPS,
                (Some(Gone::Fold { fold, open }), Piece::Head) => {
                    fold::head_height(*open, fold.unsubscribe.left.is_some())
                }
                (Some(Gone::Fold { .. }), Piece::Mail(_)) => fold::MAIL,
                (Some(Gone::Fold { .. }), Piece::End) => fold::END,
                _ => row::HEIGHT,
            },
            Item::Row(n) => match self.listing.entries.get(n).map(|e| e.kind) {
                Some(EntryKind::Conversation { chips: true, .. }) => row::HEIGHT_CHIPS,
                _ => row::HEIGHT,
            },
            Item::Head(f) => match self.listing.folds.get(f) {
                Some(f) => fold::head_height(
                    self.open_folds.contains(&f.source),
                    f.unsubscribe.left.is_some(),
                ),
                None => fold::HEAD_CLOSED,
            },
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
                store
                    .try_read(move |r| r.rows(&asked, apart.as_ref()))
                    .await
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
            Key::Check => {
                if let Some(Spot::Conversation(id)) = self.cursor {
                    self.check(id, false);
                }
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

    /// The cursor's conversation in the reader, as he opens it; a fold
    /// opens no conversation.
    fn open_cursor(&mut self) {
        self.unasked = None;
        self.opened = match (
            self.cursor.as_ref(),
            self.at.and_then(|at| self.items.get(at)),
        ) {
            (Some(Spot::Conversation(id)), Some(Item::Row(n))) => {
                match self.listing.entries.get(*n).map(|e| e.kind) {
                    Some(EntryKind::Conversation { newest, .. }) => Some(Opened {
                        conversation: *id,
                        message: newest,
                        named: false,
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
                    named: true,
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
        let Some(offset) = day_header::reveal(&self.heights, at, self.offset, self.height) else {
            return Task::none();
        };
        self.offset = self.clamp(offset);
        self.scroll_to(self.offset)
    }
}

/// The piece of its entry an item of the listing is.
pub(crate) fn piece_of(item: Item) -> Piece {
    match item {
        Item::Head(_) => Piece::Head,
        Item::Mail(_, m) => Piece::Mail(m),
        Item::End(_) => Piece::End,
        Item::Gone(_, piece) => piece,
        Item::Row(_) | Item::Day(_) => Piece::Row,
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn each_place_is_named_as_the_link_names_it() {
        for place in Place::ALL {
            assert_eq!(Place::named(place.name()), Some(place));
            assert_eq!(Place::from(ShowPlace::from(place)), place);
        }
        assert_eq!(Place::ALL.len(), ShowPlace::ALL.len());
        assert_eq!(Place::named("all"), Some(Place::AllMail));
    }
}
