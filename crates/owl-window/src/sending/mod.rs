//! Writing's places in the window (writing.md, sections 6 and 8): the
//! drafts kept on this computer (Brouillons, a conversation's "brouillon
//! en cours") and the outbox (its bar at the window's foot, Boîte d'envoi
//! while something waits, "Ta réponse · <état>" in its conversation).
//!
//! What the store keeps is read on a blocking thread, again after each
//! change, one read at a time an account; the `outbox` events move the
//! bars between two reads. The bar's actions are the background
//! process's `outbox` requests, each the user's own press. Drawn in
//! [`view`], told to screen readers in [`described`].

mod described;
mod view;

pub use view::{Cx, short};

/// An entry's state as its words tell it, and where its copy in Envoyés
/// stands: an uncertain send whose copy the account appends asks at once
/// (opening.md section 3.2).
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct Going {
    pub state: OutboxState,
    pub sent_copy: Option<SentCopy>,
}

impl Going {
    /// Uncertain where nothing can be looked for: the user chooses now.
    pub fn asks_at_once(self) -> bool {
        self.state == OutboxState::Unknown && self.sent_copy.is_some_and(SentCopy::owed)
    }
}

use std::collections::{HashMap, HashSet};
use std::sync::Arc;
use std::time::{Duration, Instant};

use iced::Task;
use owl_link::{Client, OutboxAction, OutboxAnswer, OutboxEvent, Problem};
use owl_store::{DraftRef, Reader as StoreReader, StoreError};
use owl_types::{
    AccountId, ConversationId, DraftId, DraftMode, HOLD, OutboxId, OutboxState, SentCopy,
};
use owl_words::Lang;

use crate::clock::Clock;
use crate::composer::Open;
use crate::stores::Store;
use crate::ui::motion::{self, Motion, Pose, Tween};

/// "Envoyé à 8:53" shows this long.
pub const SENT_SHOWN: Duration = Duration::from_secs(6);
/// Bars shown at once, the newest on top.
pub const BARS: usize = 3;
/// How often the countdown moves.
pub const TICK: Duration = Duration::from_millis(250);

/// A draft of ours the user sees, as Brouillons and its conversation's
/// row show it.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Draft {
    pub id: DraftId,
    pub mode: DraftMode,
    pub conversation: Option<ConversationId>,
    /// Its recipients as rows name people: the name, else the address.
    pub to: Vec<String>,
    pub subject: String,
    /// The text's start.
    pub start: String,
    /// Seconds since the epoch.
    pub saved_at: i64,
    /// Changed here and elsewhere, or gone elsewhere: the row says it.
    pub state: Option<owl_types::DraftState>,
    /// The agent that prepared it, while it is the agent's (the user's
    /// first change makes it his): "brouillon d'un agent".
    pub agent: Option<String>,
}

/// An outbox entry still going, as the store keeps it.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Entry {
    pub id: i64,
    pub draft: i64,
    pub state: OutboxState,
    /// The server's words: a refusal, a copy refused.
    pub words: Option<String>,
    /// Where its copy in Envoyés stands.
    pub sent_copy: Option<SentCopy>,
    pub conversation: Option<ConversationId>,
    /// Its draft's recipients, named, and its subject.
    pub to: String,
    pub subject: String,
}

/// What an account's store keeps of writing.
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct Kept {
    /// Newest saved first.
    pub drafts: Vec<Draft>,
    /// Oldest first.
    pub entries: Vec<Entry>,
}

impl Kept {
    /// The draft a conversation holds, the newest saved: its row's chip.
    pub fn draft_in(&self, conversation: ConversationId) -> Option<&Draft> {
        self.drafts
            .iter()
            .find(|d| d.conversation == Some(conversation))
    }
}

/// A message on its way, as its bar says it.
#[derive(Debug, Clone, PartialEq)]
pub struct Bar {
    pub account: AccountId,
    pub entry: i64,
    pub draft: i64,
    pub state: OutboxState,
    pub words: Option<String>,
    pub sent_copy: Option<SentCopy>,
    pub to: String,
    pub subject: String,
    pub conversation: Option<ConversationId>,
    /// Held: when its hold ends, on the monotonic clock, and how long it
    /// is.
    until: Option<Instant>,
    hold: Duration,
    /// Sent: when, in seconds since the epoch, and when its bar goes.
    sent: Option<(i64, Instant)>,
    /// Sent from an alias Gmail replaced (richer-writing.md section 3.1):
    /// the address its copy shows, and the alias.
    pub rewritten: Option<(String, String)>,
}

impl Bar {
    /// An entry the store keeps, as its bar says it: a held one counted
    /// from the whole hold again, as the sender does.
    fn of(account: &AccountId, entry: &Entry, now: Instant) -> Bar {
        Bar {
            account: account.clone(),
            entry: entry.id,
            draft: entry.draft,
            state: entry.state,
            words: entry.words.clone(),
            sent_copy: entry.sent_copy,
            to: entry.to.clone(),
            subject: entry.subject.clone(),
            conversation: entry.conversation,
            until: (entry.state == OutboxState::Held).then(|| now + HOLD),
            hold: HOLD,
            sent: None,
            rewritten: None,
        }
    }

    pub fn going(&self) -> Going {
        Going {
            state: self.state,
            sent_copy: self.sent_copy,
        }
    }
}

/// What the window tells the module.
#[derive(Debug, Clone)]
pub enum Msg {
    Read {
        account: AccountId,
        kept: Result<Kept, String>,
    },
    /// An entry moved (the background process's `outbox` event).
    Event(Box<OutboxEvent>),
    /// The countdown moves; a sent bar goes.
    Tick(Instant),
    /// A bar's button: Annuler, Renvoyer, (Le) garder en brouillon,
    /// Rouvrir en brouillon. `z` during the hold is Annuler.
    Do {
        account: AccountId,
        entry: i64,
        action: OutboxAction,
    },
    Done {
        account: AccountId,
        entry: i64,
        action: OutboxAction,
        answer: Result<OutboxAnswer, Problem>,
    },
    /// Brouillons' "Nouveau message".
    New(AccountId),
    /// A reply's draft pressed in Brouillons: its conversation read, to
    /// show it with the composer under it (the window's).
    ConversationRead {
        open: Open,
        shown: Option<crate::list::Opened>,
    },
    /// A row of Brouillons pressed.
    OpenDraft {
        account: AccountId,
        draft: DraftId,
        conversation: Option<ConversationId>,
    },
}

/// What the window does of the module's outcome.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum Told {
    /// The composer opens on a draft: back from the outbox (Annuler,
    /// Rouvrir en brouillon), or pressed in Brouillons; a reply's with its
    /// conversation shown.
    Open(Open),
    /// An `outbox` request refused: the toast says why.
    Refused(String),
}

/// What the module reads of the window.
pub struct Ctx<'a> {
    pub lang: Lang,
    pub client: Option<Arc<Client>>,
    pub clock: &'a Clock,
}

#[derive(Default)]
pub struct Sending {
    kept: HashMap<AccountId, Kept>,
    /// Reads under way, with the store to read again from when a change
    /// came meanwhile.
    reading: HashMap<AccountId, Option<Store>>,
    /// The accounts read once: their entries then got their bars.
    seeded: HashSet<AccountId>,
    /// Newest first.
    bars: Vec<Bar>,
    /// The last tick's instant, or the last event's: what the countdown
    /// counts from.
    now: Option<Instant>,
    /// The entry a notification's click asked for (daily-use.md, section
    /// 5.3), until its bar is first.
    first: Option<(AccountId, i64)>,
    motion: Motion,
    /// The bars rising as they come, by account and entry.
    rises: HashMap<(AccountId, i64), Tween>,
    /// When the dots that breathe started to.
    breathing: Option<Instant>,
}

/// "Envoi incertain : vérification dans Envoyés…": its dot breathes
/// (opening.md, section 6.1).
fn breathes(bar: &Bar) -> bool {
    match bar.state {
        OutboxState::Checking => true,
        OutboxState::Unknown => !bar.going().asks_at_once(),
        _ => false,
    }
}

/// The states Boîte d'envoi shows (section 6): waiting, uncertain,
/// refused; not held, going, sent or cancelled.
pub fn waits(state: OutboxState) -> bool {
    use OutboxState::*;
    matches!(
        state,
        Queued | Deferred | Unknown | Checking | NotFound | Rejected
    )
}

impl Sending {
    /// Whether movements start, and the clock they run on.
    pub fn set_motion(&mut self, motion: Motion) {
        if !motion.moves {
            self.rises.clear();
        }
        self.motion = motion;
    }

    /// A bar put at `at`, rising as it comes.
    fn add(&mut self, at: usize, bar: Bar) {
        self.rise(&bar);
        self.bars.insert(at, bar);
    }

    fn rise(&mut self, bar: &Bar) {
        if let Some(rise) = self.motion.start(motion::RISE) {
            self.rises.insert((bar.account.clone(), bar.entry), rise);
        }
    }

    /// Something moves on a bar: it rises, its countdown shrinks, its dot
    /// breathes. Never with reduced motion.
    pub fn moving(&self) -> bool {
        if self.motion.still {
            return false;
        }
        let now = self.motion.now();
        self.rises.values().any(|r| r.moving(now))
            || self
                .bars()
                .iter()
                .any(|b| self.left(b).is_some() || breathes(b))
    }

    /// Where `bar` is as it comes.
    pub(crate) fn pose(&self, bar: &Bar) -> Pose {
        let now = self.motion.now();
        self.rises
            .get(&(bar.account.clone(), bar.entry))
            .map_or(Pose::REST, |rise| motion::rising(rise.at(now)))
    }

    /// A held bar's countdown, from 1 to 0: still, whole, with reduced
    /// motion (choice 15: its seconds count in its words).
    pub(crate) fn left(&self, bar: &Bar) -> Option<f32> {
        self.seconds_left(bar)?;
        if self.motion.still {
            return Some(1.0);
        }
        let (until, now) = (bar.until?, self.now?);
        let left = until.saturating_duration_since(now).as_secs_f32();
        Some((left / bar.hold.as_secs_f32().max(0.001)).clamp(0.0, 1.0))
    }

    /// How opaque `bar`'s dot is: an uncertain send being checked
    /// breathes, but with reduced motion.
    pub(crate) fn dot(&self, bar: &Bar) -> f32 {
        match self.breathing {
            Some(from) if breathes(bar) && !self.motion.still => {
                motion::breath(self.motion.now().saturating_duration_since(from))
            }
            _ => 1.0,
        }
    }

    /// What `account`'s store keeps, once read.
    pub fn kept(&self, account: &AccountId) -> Option<&Kept> {
        self.kept.get(account)
    }

    /// The bars shown, newest first.
    pub fn bars(&self) -> &[Bar] {
        &self.bars[..self.bars.len().min(BARS)]
    }

    /// `account`'s drafts: Brouillons' count.
    pub fn draft_count(&self, account: &AccountId) -> u64 {
        self.kept(account).map_or(0, |k| k.drafts.len() as u64)
    }

    /// `account`'s entries, the freshest state of each (a bar's, else the
    /// store's), oldest first.
    pub fn entries(&self, account: &AccountId) -> Vec<Entry> {
        let mut entries: Vec<Entry> = self
            .kept(account)
            .map(|k| k.entries.clone())
            .unwrap_or_default();
        for entry in &mut entries {
            if let Some(bar) = self.bar(account, entry.id) {
                entry.state = bar.state;
                entry.words.clone_from(&bar.words);
                entry.sent_copy = bar.sent_copy.or(entry.sent_copy);
            }
        }
        for bar in self.bars.iter().rev() {
            if &bar.account == account && !entries.iter().any(|e| e.id == bar.entry) {
                entries.push(Entry {
                    id: bar.entry,
                    draft: bar.draft,
                    state: bar.state,
                    words: bar.words.clone(),
                    sent_copy: bar.sent_copy,
                    conversation: bar.conversation,
                    to: bar.to.clone(),
                    subject: bar.subject.clone(),
                });
            }
        }
        entries.retain(|e| !e.state.ended());
        entries
    }

    /// Boîte d'envoi's entries: those that wait.
    pub fn waiting(&self, account: &AccountId) -> Vec<Entry> {
        let mut entries = self.entries(account);
        entries.retain(|e| waits(e.state));
        entries
    }

    /// Entries that go by themselves once the network or the account is
    /// back: the banner counts them.
    pub fn queued(&self, account: &AccountId) -> u64 {
        self.entries(account)
            .iter()
            .filter(|e| matches!(e.state, OutboxState::Queued | OutboxState::Deferred))
            .count() as u64
    }

    /// A reply of `conversation` on its way, not sent: "Ta réponse ·
    /// <état>" once its hold is over (the bar says the hold).
    pub fn going_in(&self, account: &AccountId, conversation: ConversationId) -> Option<Going> {
        self.entries(account)
            .into_iter()
            .rev()
            .find(|e| e.conversation == Some(conversation))
            .map(|e| Going {
                state: e.state,
                sent_copy: e.sent_copy,
            })
    }

    /// The newest bar still in its hold: what `z` cancels.
    pub fn held(&self) -> Option<&Bar> {
        self.bars
            .iter()
            .find(|b| b.state == OutboxState::Held && self.seconds_left(b).is_some())
    }

    /// Whether time moves something: a countdown, a sent bar to go.
    pub fn ticking(&self) -> bool {
        self.bars
            .iter()
            .any(|b| b.state == OutboxState::Held || b.sent.is_some())
    }

    /// A held bar's whole seconds left, counting down from the hold's;
    /// `None` once it is over (the entry leaves at its next event).
    pub fn seconds_left(&self, bar: &Bar) -> Option<u64> {
        let until = bar.until?;
        let now = self.now?;
        let left = until.saturating_duration_since(now);
        (!left.is_zero()).then(|| left.as_secs_f32().ceil() as u64)
    }

    /// When a sent bar's message left, seconds since the epoch.
    pub fn sent_at(bar: &Bar) -> Option<i64> {
        bar.sent.map(|(at, _)| at)
    }

    fn bar(&self, account: &AccountId, entry: i64) -> Option<&Bar> {
        self.bars
            .iter()
            .find(|b| &b.account == account && b.entry == entry)
    }

    fn bar_mut(&mut self, account: &AccountId, entry: i64) -> Option<&mut Bar> {
        self.bars
            .iter_mut()
            .find(|b| &b.account == account && b.entry == entry)
    }

    /// `account`'s drafts and entries read again from `store`; after the
    /// read under way, when there is one.
    pub fn read(&mut self, account: AccountId, store: Store) -> Task<Msg> {
        if let Some(again) = self.reading.get_mut(&account) {
            *again = Some(store);
            return Task::none();
        }
        self.reading.insert(account.clone(), None);
        Task::perform(
            async move {
                let kept = store.try_read(read_kept).await;
                (account, kept)
            },
            |(account, kept)| Msg::Read { account, kept },
        )
    }

    /// A notification's click on a send stuck: its bar first, now or once
    /// its account is read.
    pub fn put_first(&mut self, account: AccountId, entry: i64) {
        self.first = Some((account, entry));
        self.bring_first();
    }

    /// The entry asked for first, its bar made from what the store keeps
    /// when it has none; left asked while its account is not read.
    fn bring_first(&mut self) {
        let Some((account, entry)) = self.first.clone() else {
            return;
        };
        let bar = match self
            .bars
            .iter()
            .position(|b| b.account == account && b.entry == entry)
        {
            Some(at) => self.bars.remove(at),
            None => {
                let kept = self
                    .kept
                    .get(&account)
                    .and_then(|k| k.entries.iter().find(|e| e.id == entry));
                match kept {
                    Some(kept) => Bar::of(&account, kept, self.motion.now()),
                    None => return,
                }
            }
        };
        self.rise(&bar);
        self.bars.insert(0, bar);
        self.first = None;
    }

    /// The accounts gone: what they kept forgotten.
    pub fn keep_only(&mut self, known: &[AccountId]) {
        self.kept.retain(|id, _| known.contains(id));
        self.bars.retain(|b| known.contains(&b.account));
    }

    /// Envoyer answered: the entry's bar, held, before its first event.
    pub fn sent(&mut self, sent: Sent) {
        let now = self.motion.now();
        self.now = Some(self.now.map_or(now, |n| n.max(now)));
        if self.bar(&sent.account, sent.entry).is_some() {
            return;
        }
        let hold = Duration::from_millis(sent.hold_ms);
        self.add(
            0,
            Bar {
                account: sent.account,
                entry: sent.entry,
                draft: sent.draft,
                state: OutboxState::Held,
                words: None,
                sent_copy: None,
                to: sent.to,
                subject: sent.subject,
                conversation: sent.conversation,
                until: Some(now + hold),
                hold,
                sent: None,
                rewritten: None,
            },
        );
    }

    pub fn update(&mut self, msg: Msg, cx: &Ctx<'_>) -> (Task<Msg>, Option<Told>) {
        match msg {
            Msg::Read { account, kept } => (self.was_read(account, kept), None),
            Msg::Event(event) => {
                self.moved(*event, cx.clock);
                (Task::none(), None)
            }
            Msg::Tick(at) => {
                self.now = Some(self.now.map_or(at, |n| n.max(at)));
                self.bars
                    .retain(|b| !b.sent.is_some_and(|(_, gone)| gone <= at));
                let now = self.motion.now();
                self.rises.retain(|_, rise| rise.moving(now));
                if self.bars.iter().any(breathes) {
                    self.breathing.get_or_insert(now);
                } else {
                    self.breathing = None;
                }
                (Task::none(), None)
            }
            Msg::Do {
                account,
                entry,
                action,
            } => (ask(cx, account, entry, action), None),
            Msg::Done {
                account,
                entry,
                action,
                answer,
            } => self.done(account, entry, action, answer, cx),
            Msg::New(account) => (Task::none(), Some(Told::Open(Open::new(account)))),
            Msg::ConversationRead { open, .. } => (Task::none(), Some(Told::Open(open))),
            Msg::OpenDraft {
                account,
                draft,
                conversation,
            } => (
                Task::none(),
                Some(Told::Open(Open::draft(account, draft).within(conversation))),
            ),
        }
    }

    fn was_read(&mut self, account: AccountId, kept: Result<Kept, String>) -> Task<Msg> {
        match kept {
            Ok(kept) => {
                // Read once: what waits gets its bar, the window opened on
                // it (writing.md section 6: it is said when the window opens).
                if self.seeded.insert(account.clone()) {
                    let now = self.motion.now();
                    for entry in kept.entries.iter().rev() {
                        if self.bar(&account, entry.id).is_none() {
                            let at = self.bars.len();
                            self.add(at, Bar::of(&account, entry, now));
                        }
                    }
                    self.now = Some(self.now.map_or(now, |n| n.max(now)));
                }
                // Who and what, for the bars an event made.
                for bar in self.bars.iter_mut().filter(|b| b.account == account) {
                    if let Some(entry) = kept.entries.iter().find(|e| e.id == bar.entry) {
                        bar.to.clone_from(&entry.to);
                        bar.subject.clone_from(&entry.subject);
                        bar.conversation = entry.conversation;
                    }
                }
                self.kept.insert(account.clone(), kept);
                self.bring_first();
            }
            Err(e) => tracing::error!(%account, error = %e, "reading the drafts and the outbox"),
        }
        match self.reading.remove(&account).flatten() {
            Some(store) => self.read(account, store),
            None => Task::none(),
        }
    }

    /// An entry moved: its bar follows, made if it had none.
    fn moved(&mut self, event: OutboxEvent, clock: &Clock) {
        let now = self.motion.now();
        self.now = Some(self.now.map_or(now, |n| n.max(now)));
        if let Some(kept) = self.kept.get_mut(&event.account) {
            if event.state.ended() {
                kept.entries.retain(|e| e.id != event.entry);
            } else if let Some(entry) = kept.entries.iter_mut().find(|e| e.id == event.entry) {
                entry.state = event.state;
                entry.words.clone_from(&event.words);
                entry.sent_copy = event.sent_copy.or(entry.sent_copy);
            }
        }
        if event.state == OutboxState::Cancelled {
            self.bars
                .retain(|b| !(b.account == event.account && b.entry == event.entry));
            return;
        }
        if self.bar(&event.account, event.entry).is_none() {
            let entry = self
                .kept
                .get(&event.account)
                .and_then(|k| k.entries.iter().find(|e| e.id == event.entry));
            self.add(
                0,
                Bar {
                    account: event.account.clone(),
                    entry: event.entry,
                    draft: event.draft,
                    state: event.state,
                    words: None,
                    sent_copy: entry.and_then(|e| e.sent_copy),
                    to: entry.map(|e| e.to.clone()).unwrap_or_default(),
                    subject: entry.map(|e| e.subject.clone()).unwrap_or_default(),
                    conversation: entry.and_then(|e| e.conversation),
                    until: None,
                    hold: HOLD,
                    sent: None,
                    rewritten: None,
                },
            );
        }
        let Some(bar) = self.bar_mut(&event.account, event.entry) else {
            return;
        };
        bar.state = event.state;
        bar.words = event.words;
        bar.sent_copy = event.sent_copy.or(bar.sent_copy);
        bar.hold = event.hold_ms.map_or(HOLD, Duration::from_millis);
        bar.until = match event.state {
            OutboxState::Held => Some(now + bar.hold),
            _ => None,
        };
        if event.state == OutboxState::Sent
            && let (Some(from), Some(copy)) = (&event.from, &event.copy_from)
            && !owl_types::same_identity(from, copy)
        {
            bar.rewritten = Some((copy.clone(), from.clone()));
        }
        if event.state == OutboxState::Sent && bar.sent.is_none() {
            let at = clock.instant(clock.now()).unwrap_or_default();
            bar.sent = Some((at, now + SENT_SHOWN));
        }
    }

    fn done(
        &mut self,
        account: AccountId,
        entry: i64,
        action: OutboxAction,
        answer: Result<OutboxAnswer, Problem>,
        cx: &Ctx<'_>,
    ) -> (Task<Msg>, Option<Told>) {
        match answer {
            Ok(answer) => {
                let bar = self.bar(&account, entry).cloned();
                let (draft, conversation) = match &bar {
                    Some(bar) => (bar.draft, bar.conversation),
                    None => {
                        let kept = self.entries(&account);
                        match kept.iter().find(|e| e.id == entry) {
                            Some(e) => (e.draft, e.conversation),
                            None => return (Task::none(), None),
                        }
                    }
                };
                self.moved(
                    OutboxEvent {
                        account: account.clone(),
                        entry,
                        draft,
                        state: answer.state,
                        hold_ms: None,
                        sent_copy: bar.as_ref().and_then(|b| b.sent_copy),
                        words: bar.and_then(|b| b.words),
                        from: None,
                        copy_from: None,
                    },
                    cx.clock,
                );
                // Annuler and Rouvrir bring the draft back in its
                // composer; Garder en brouillon leaves it in Brouillons.
                let back = matches!(action, OutboxAction::Cancel | OutboxAction::Reopen)
                    && answer.state == OutboxState::Cancelled;
                let told = back
                    .then(|| Told::Open(Open::draft(account, DraftId(draft)).within(conversation)));
                (Task::none(), told)
            }
            Err(problem) => {
                tracing::warn!(code = %problem.code, "an outbox request was refused");
                (
                    Task::none(),
                    Some(Told::Refused(
                        crate::words::refusal(cx.lang, &problem).to_owned(),
                    )),
                )
            }
        }
    }
}

/// Envoyer's answer, and what the composer knew of the message.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Sent {
    pub account: AccountId,
    pub entry: i64,
    pub draft: i64,
    pub hold_ms: u64,
    pub to: String,
    pub subject: String,
    pub conversation: Option<ConversationId>,
}

/// An outbox request, the user's press.
fn ask(cx: &Ctx<'_>, account: AccountId, entry: i64, action: OutboxAction) -> Task<Msg> {
    let Some(client) = cx.client.clone() else {
        return Task::none();
    };
    let told = account.clone();
    Task::perform(
        async move {
            client
                .outbox(account, OutboxId(entry), action)
                .await
                .map_err(crate::words::problem)
        },
        move |answer| Msg::Done {
            account: told.clone(),
            entry,
            action,
            answer,
        },
    )
}

/// People as rows name them: each one's name, else the address.
pub fn named<'a>(people: impl IntoIterator<Item = (Option<&'a str>, &'a str)>) -> Vec<String> {
    people
        .into_iter()
        .map(|(name, address)| {
            name.filter(|n| !n.trim().is_empty())
                .unwrap_or(address)
                .to_owned()
        })
        .collect()
}

/// Our drafts the user sees and the outbox's entries, from the store.
fn read_kept(reader: &StoreReader) -> Result<Kept, StoreError> {
    let mut drafts: Vec<Draft> = reader
        .drafts()?
        .into_iter()
        .filter_map(|row| {
            // Those written elsewhere wait for drafts on the server.
            let DraftRef::Ours(id) = row.draft else {
                return None;
            };
            Some(Draft {
                id,
                mode: row.mode.unwrap_or(DraftMode::New),
                conversation: row.conversation,
                to: named(
                    row.to
                        .iter()
                        .map(|p| (p.name.as_deref(), p.address.as_str())),
                ),
                subject: row.subject,
                start: row.start,
                saved_at: row.saved_at,
                state: row.state,
                agent: match row.origin {
                    Some(owl_types::Actor::Agent(name)) if !row.edited_by_user => {
                        Some(name.as_str().to_owned())
                    }
                    _ => None,
                },
            })
        })
        .collect();
    drafts.sort_by_key(|d| std::cmp::Reverse((d.saved_at, d.id)));
    let mut entries = Vec::new();
    for entry in reader.outbox()? {
        let draft = reader.draft(entry.draft)?;
        let (to, subject) = match &draft {
            Some(d) => (
                named(
                    d.fields
                        .to
                        .iter()
                        .chain(&d.fields.cc)
                        .chain(&d.fields.bcc)
                        .map(|p| (p.name.as_deref(), p.address.as_str())),
                )
                .join(", "),
                d.fields.subject.clone(),
            ),
            None => (String::new(), String::new()),
        };
        entries.push(Entry {
            id: entry.id.0,
            draft: entry.draft.0,
            state: entry.state,
            words: entry.words,
            sent_copy: Some(entry.sent_copy),
            conversation: entry.conversation,
            to,
            subject,
        });
    }
    Ok(Kept { drafts, entries })
}
