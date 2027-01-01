//! Triage as the window runs it (triage.md, sections 4, 5 and 6): the
//! gestures of the list's, the search's and the reader's buttons and
//! keys sent to the background process, the toast and its Annuler, `z`,
//! an agent's toast, the network's return, opening that marks read, and
//! a refused record sent again or left.

use std::collections::{HashMap, HashSet};
use std::time::Instant;

use iced::Task;
use owl_link::{GestureEvent, RecordState};
use owl_types::{AccountId, Actor, ConversationId, DraftId, DraftMode, GestureKind};

use super::{Message, Window};
use crate::later::{self, From, Picker};
use crate::list;
use crate::search;
use crate::states::AccountState;
use crate::triage::{self, Act, Key, Msg, Prepared, Toast, Tools};

/// What triage keeps between messages.
#[derive(Debug, Default)]
pub(super) struct Triaging {
    pub(super) toast: Option<Toast>,
    /// `*` pressed: `a` or `n` comes.
    star: bool,
    shift: bool,
    /// What the window said of each record it toasted, for "Annulé : …".
    pub(super) said: HashMap<(AccountId, i64), String>,
    /// The agents' records already toasted.
    seen: HashSet<(AccountId, i64)>,
    /// An account back from offline, and the gestures that waited.
    back: HashMap<AccountId, u64>,
    /// The conversation last marked read by opening it.
    opening: Option<(AccountId, ConversationId)>,
    /// The unread conversation shown that the window opened by itself.
    staying: Option<Staying>,
    /// The Plus tard picker, open.
    pub(super) picker: Option<Picker>,
    /// The Trash's sheet, asking.
    pub(super) trash: Option<TrashAsk>,
}

/// A conversation the window opened by itself after a gesture, shown
/// unread (section 2): his, and read, once he stayed on it
/// [`triage::STAY`].
#[derive(Debug)]
struct Staying {
    this: (AccountId, ConversationId),
    /// Since when it is shown and the window has the keyboard: time
    /// spent elsewhere is not spent on it.
    since: Option<Instant>,
}

/// The Trash's sheet (section 11): what it puts in the trash, and where.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct TrashAsk {
    /// The search's results checked, else the list's.
    pub search: bool,
    pub n: u64,
    /// Every account of them is a Gmail account: "30 jours, puis Gmail".
    pub gmail: bool,
}

impl Window {
    /// The toast shown, with its words.
    pub fn toast(&self) -> Option<&Toast> {
        self.triage.toast.as_ref()
    }

    /// The Plus tard picker, when open.
    pub fn picker(&self) -> Option<&Picker> {
        self.triage.picker.as_ref()
    }

    /// The Trash's sheet, when it asks.
    pub fn trash_ask(&self) -> Option<&TrashAsk> {
        self.triage.trash.as_ref()
    }

    /// The picker or the Trash's sheet takes the keyboard.
    pub(super) fn triage_modal(&self) -> bool {
        self.triage.picker.is_some() || self.triage.trash.is_some()
    }

    /// Escape: the picker or the sheet closed.
    pub(super) fn triage_escape(&mut self) {
        self.triage.picker = None;
        self.triage.trash = None;
    }

    pub(super) fn on_triage(&mut self, msg: Msg) -> Task<Message> {
        match msg {
            Msg::Key(key) => self.triage_key(key),
            Msg::Answered {
                words,
                line,
                answers,
            } => {
                let mut undo = Vec::new();
                let mut refused = None;
                for (account, answer) in answers {
                    match answer {
                        Ok(answer) => {
                            self.triage
                                .said
                                .insert((account.clone(), answer.journal), words.clone());
                            undo.push(account);
                        }
                        Err(problem) => {
                            tracing::warn!(code = %problem.code, "a gesture was refused");
                            refused.get_or_insert(problem);
                        }
                    }
                }
                self.triage.toast = match (undo.is_empty(), refused) {
                    (false, _) => Some(Toast::new(words, line, undo)),
                    (true, Some(problem)) => Some(Toast::said(
                        crate::words::refusal(self.lang, &problem).to_owned(),
                    )),
                    (true, None) => None,
                };
                Task::none()
            }
            Msg::Undo => self.undo(),
            Msg::Undone(answers) => {
                let lang = self.lang;
                let mut said = None;
                let mut refused = None;
                let mut back = Task::none();
                for (account, answer) in answers {
                    match answer {
                        // A send cancelled in its hold: no toast, the bar
                        // goes and the draft comes back in its composer.
                        Ok(answer) if answer.entry.is_some() => {
                            let entry = answer.entry.unwrap_or_default();
                            back = self.on_sending(crate::sending::Msg::Done {
                                account,
                                entry,
                                action: owl_link::OutboxAction::Cancel,
                                answer: Ok(owl_link::OutboxAnswer {
                                    entry,
                                    state: owl_types::OutboxState::Cancelled,
                                }),
                            });
                        }
                        Ok(answer) => {
                            said.get_or_insert_with(|| {
                                match self.triage.said.get(&(account, answer.undone)) {
                                    Some(words) => triage::undone(lang, words),
                                    None => match answer.kind {
                                        Some(kind) => triage::undone(
                                            lang,
                                            &triage::what(
                                                lang,
                                                kind,
                                                answer.conversations,
                                                answer.by.as_ref(),
                                            ),
                                        ),
                                        None => answer.words.clone(),
                                    },
                                }
                            });
                        }
                        Err(problem) => {
                            refused.get_or_insert(problem);
                        }
                    }
                }
                let words = match (said, refused) {
                    (Some(said), _) => Some(said),
                    (None, Some(problem)) => Some(crate::words::refusal(lang, &problem).to_owned()),
                    (None, None) => None,
                };
                if words.is_some() {
                    self.triage.toast = words.map(Toast::said);
                }
                back
            }
            Msg::Close => {
                self.triage.toast = None;
                Task::none()
            }
            Msg::Tick(now) => {
                if let Some(toast) = &mut self.triage.toast
                    && !toast.tick(now)
                {
                    self.triage.toast = None;
                }
                self.stayed();
                Task::none()
            }
            Msg::Shift(held) => {
                self.triage.shift = held;
                Task::none()
            }
            Msg::Done(done) => {
                if let Err(problem) = done {
                    tracing::warn!(code = %problem.code, "a request was refused");
                    self.triage.toast = Some(Toast::said(
                        crate::words::refusal(self.lang, &problem).to_owned(),
                    ));
                }
                Task::none()
            }
            Msg::Later(msg) => self.on_later(msg),
            Msg::Prepared {
                record,
                agent,
                subject,
                draft,
            } => {
                if self.current.as_ref() == Some(&draft.account) {
                    let subject = match subject.trim().is_empty() {
                        true => owl_words::drafts::NO_SUBJECT.get(self.lang).to_owned(),
                        false => subject,
                    };
                    let words = owl_words::toast::agent_draft(
                        self.lang,
                        owl_words::toast::AgentDraft {
                            agent: &agent,
                            subject: &subject,
                        },
                    );
                    let account = draft.account.clone();
                    self.triage
                        .said
                        .insert((account.clone(), record), words.clone());
                    let mut toast = Toast::new(words, None, vec![account]);
                    toast.open = Some(draft);
                    self.triage.toast = Some(toast);
                }
                Task::none()
            }
            Msg::TrashCancel => {
                self.triage.trash = None;
                Task::none()
            }
            Msg::TrashGo => match self.triage.trash.take() {
                Some(ask) if ask.search => self.act_on_search(Act::Trash, None),
                Some(_) => self.act_on_list(Act::Trash, None),
                None => Task::none(),
            },
        }
    }

    /// The picker: opened where it was asked, a choice sent as the
    /// gesture of where it was opened.
    fn on_later(&mut self, msg: later::Msg) -> Task<Message> {
        let clock = self.clock;
        match msg {
            later::Msg::Open(from) => {
                // Where a bar offers it, as that bar says: `b` opens it
                // nowhere it is not drawn (spam.md, section 5).
                let offered = match from {
                    From::Batch => self.batch_tools().is_some_and(|t| t.later),
                    From::Reader => self.open_tools().is_some_and(|t| t.later),
                    From::Row(_) | From::Hit(_) => self.offered(from, |o| o.later),
                };
                if !offered {
                    return Task::none();
                }
                let n = match from {
                    From::Batch => self.checked_count(),
                    From::Row(_) | From::Hit(_) | From::Reader => 1,
                };
                if n > 0 {
                    self.triage.picker = Some(Picker::new(from, n));
                }
                Task::none()
            }
            later::Msg::Close => {
                self.triage.picker = None;
                Task::none()
            }
            later::Msg::Choose(pick) => {
                match later::choices(&clock).into_iter().find(|(p, _)| *p == pick) {
                    Some((_, at)) => self.later_at(clock.instant(at)),
                    None => Task::none(),
                }
            }
            later::Msg::Chooser => match &mut self.triage.picker {
                Some(picker) => {
                    picker.open_chooser(&clock);
                    focus_hour()
                }
                None => Task::none(),
            },
            // A press on the calendar takes the focus from the field: it
            // goes back, so the hour is still typed and `↵` still acts.
            later::Msg::Month(by) => match self.chooser() {
                Some(chooser) => {
                    chooser.move_month(by, &clock);
                    focus_hour()
                }
                None => Task::none(),
            },
            later::Msg::Day(day) => match self.chooser() {
                Some(chooser) => {
                    chooser.choose(day, &clock);
                    focus_hour()
                }
                None => Task::none(),
            },
            later::Msg::Move(by) => {
                if let Some(chooser) = self.chooser() {
                    chooser.move_day(by, &clock);
                }
                Task::none()
            }
            later::Msg::Hour(typed) => {
                if let Some(chooser) = self.chooser() {
                    chooser.hour = typed;
                }
                Task::none()
            }
            later::Msg::At(hour) => match self.chooser() {
                Some(chooser) => {
                    let at = later::coming(chooser.day, (hour, 0), clock.now());
                    self.later_at(clock.instant(at))
                }
                None => Task::none(),
            },
            later::Msg::Go => match self.chooser().and_then(|c| c.when(&clock)) {
                Some(at) => self.later_at(clock.instant(at)),
                None => Task::none(),
            },
            later::Msg::Key(rank) => {
                match self
                    .triage
                    .picker
                    .as_ref()
                    .and_then(|p| p.key(rank, &clock))
                {
                    Some(msg) => self.on_later(msg),
                    None => Task::none(),
                }
            }
        }
    }

    /// The picker's chooser, when open.
    fn chooser(&mut self) -> Option<&mut later::Chooser> {
        self.triage.picker.as_mut()?.chooser.as_mut()
    }

    /// The chooser open: its keys, which a focused field takes too.
    pub(super) fn choosing(&self) -> bool {
        self.triage
            .picker
            .as_ref()
            .is_some_and(|p| p.chooser.is_some())
    }

    /// The picker's time chosen: Plus tard on what it was opened for.
    fn later_at(&mut self, until: Option<i64>) -> Task<Message> {
        let Some(picker) = self.triage.picker.take() else {
            return Task::none();
        };
        let Some(until) = until else {
            return Task::none();
        };
        let act = Act::Later { until };
        match picker.from {
            From::Row(id) => self.act_on_list(act, Some(id)),
            From::Hit(id) => self.act_on_search(act, Some(id)),
            From::Batch if self.search.is_shown() => self.act_on_search(act, None),
            From::Batch => self.act_on_list(act, None),
            From::Reader => self.act_on_open(act),
        }
    }

    /// The conversations checked in the list or the search shown.
    fn checked_count(&self) -> u64 {
        match self.search.shown() {
            Some(shown) => shown.checked().len() as u64,
            None => self.list.checked().len() as u64,
        }
    }

    /// Whether what `from` names lets the window offer `what`.
    fn offered(&self, from: From, what: impl Fn(crate::triage::Offers) -> bool) -> bool {
        let offers = match from {
            From::Row(_) => self.list.account().map(|a| self.offers(a)),
            From::Hit(id) => self.search.shown().and_then(|shown| {
                let hit = shown.hit(id)?;
                shown.account(hit).map(|target| target.offers)
            }),
            From::Batch => Some(match self.search.shown() {
                Some(shown) => shown.offers_checked(),
                None => self
                    .list
                    .account()
                    .map_or(crate::triage::Offers::ALL, |a| self.offers(a)),
            }),
            From::Reader => self.opened().map(|(account, _)| self.offers(&account)),
        };
        offers.is_some_and(what)
    }

    /// `#` out of the Trash (section 11): what is checked goes once its
    /// sheet asked, where the bar over it offers "Corbeille"; with nothing
    /// checked, the conversation open goes at once, where its bar offers
    /// it ([`Tools`]).
    fn trash_key(&mut self) -> Task<Message> {
        if self.checked_count() > 0 {
            return self.ask_trash();
        }
        if self.open_tools().is_some_and(|t| t.trash) {
            self.act_on_open(Act::Trash)
        } else {
            Task::none()
        }
    }

    /// What the reader's bar offers: from the row it was drawn from,
    /// never another's while this one loads.
    fn open_tools(&self) -> Option<Tools> {
        let (account, opened) = self.opened()?;
        let row = self
            .reader
            .shown()
            .filter(|s| s.conversation == opened.conversation)
            .and_then(|s| s.read.as_ref())
            .and_then(|r| r.row.as_ref())?;
        Some(Tools::of(row, self.offers(&account)))
    }

    /// What the bar over the rows checked offers, as it draws it: the
    /// keys over them do no more (none in Spam's but "Pas un spam" and
    /// "Lu"; spam.md, section 5).
    fn batch_tools(&self) -> Option<triage::BatchTools> {
        match self.search.shown() {
            Some(shown) => shown.batch().map(|b| b.tools()),
            None => {
                let offers = self
                    .list
                    .account()
                    .map_or(triage::Offers::ALL, |a| self.offers(a));
                self.list.batch(offers).map(|b| b.tools())
            }
        }
    }

    /// "Corbeille" over the rows checked: its sheet asks first. (In the
    /// Trash, `#` is "Remettre": [`Window::triage_key`].)
    pub(super) fn ask_trash(&mut self) -> Task<Message> {
        let n = self.checked_count();
        if n == 0 || !self.batch_tools().is_some_and(|t| t.trash) {
            return Task::none();
        }
        let gmail = |account: &AccountId| self.is_gmail(account);
        let (search, gmail) = match self.search.shown() {
            Some(shown) => (
                true,
                shown
                    .checked()
                    .iter()
                    .filter_map(|hit| shown.account(hit))
                    .all(|target| target.gmail),
            ),
            None => (false, self.list.account().is_none_or(gmail)),
        };
        self.triage.picker = None;
        self.triage.trash = Some(TrashAsk { search, n, gmail });
        Task::none()
    }

    /// `!` (spam.md, section 5): "Pas un spam" on what is in Spam, else
    /// "Signaler comme spam", on what is checked or the conversation open;
    /// nothing where the server has no Spam.
    fn spam_key(&mut self) -> Task<Message> {
        let from = if self.checked_count() > 0 {
            From::Batch
        } else if self.opened().is_some() {
            From::Reader
        } else {
            return Task::none();
        };
        if !self.offered(from, |o| o.spam) {
            return Task::none();
        }
        let in_spam = self.target_in(list::Place::Spam, |r| r.spam);
        self.act_on_target(if in_spam { Act::NotSpam } else { Act::Spam })
    }

    /// Whether what a key acts on, the conversations checked or else the
    /// one open, is all in `place`: the list's own, or in a search every
    /// such result's row saying so.
    fn target_in(&self, place: list::Place, there: impl Fn(&owl_store::RowRead) -> bool) -> bool {
        let Some(shown) = self.search.shown() else {
            return self.list.place() == place;
        };
        let hits = match shown.checked() {
            hits if hits.is_empty() => shown
                .cursor()
                .and_then(|id| shown.hit(id))
                .into_iter()
                .copied()
                .collect(),
            hits => hits,
        };
        !hits.is_empty() && hits.iter().all(|h| shown.row(h).is_some_and(&there))
    }

    /// A fold's "Ranger": its conversations as the list shows
    /// them, in one gesture (section 7).
    pub(super) fn archive_fold(&mut self, source: &str) -> Task<Message> {
        let Some(account) = self.list.account().cloned() else {
            return Task::none();
        };
        let conversations = self.list.fold_conversations(source);
        if conversations.is_empty() {
            return Task::none();
        }
        self.list.leave(&conversations);
        self.send(Act::Archive, vec![(account, conversations)], None)
    }

    /// Whether Shift is held: a box pressed checks a range.
    pub(super) fn shift(&self) -> bool {
        self.triage.shift
    }

    fn triage_key(&mut self, key: Key) -> Task<Message> {
        let star = std::mem::take(&mut self.triage.star);
        // In the Trash, the way back and nothing else (section 11).
        let trashed = matches!(
            key,
            Key::Archive | Key::Read | Key::Unread | Key::Later | Key::Trash | Key::Spam
        ) && self.target_in(list::Place::Trash, |r| r.trashed && !r.spam);
        match key {
            Key::Trash if trashed => self.act_on_target(Act::Untrash),
            _ if trashed => Task::none(),
            Key::Star => {
                self.triage.star = true;
                Task::none()
            }
            // `a` alone: À tous (writing.md, section 8).
            Key::All if !star => self.write(super::Write::ReplyAll),
            Key::None if !star => Task::none(),
            Key::All => self.check_all(true),
            Key::None => self.check_all(false),
            Key::Archive => self.mark_or_move(Act::Archive),
            Key::Read => self.mark_or_move(Act::Read),
            Key::Unread => self.mark_or_move(Act::Unread),
            // A send in its hold is the most recent thing to undo.
            Key::Undo => self.cancel_held().unwrap_or_else(|| self.undo()),
            Key::Later => {
                let from = if self.checked_count() > 0 {
                    From::Batch
                } else if self.opened().is_some() {
                    From::Reader
                } else {
                    return Task::none();
                };
                self.on_later(later::Msg::Open(from))
            }
            Key::Trash => self.trash_key(),
            Key::Spam => self.spam_key(),
        }
    }

    /// `e`, `⇧I`, `⇧U`: over the rows checked, where the bar over them
    /// offers "Ranger" (or "Remettre dans la boîte") and "Lu", as `#` and
    /// `b` (#278): none of them in Spam's but "Lu", whose marks go
    /// together; else on the conversation open.
    fn mark_or_move(&mut self, act: Act) -> Task<Message> {
        if self.checked_count() > 0 {
            let offered = self.batch_tools().is_some_and(|t| match act {
                Act::Archive => matches!(t.first, Some(Act::Archive | Act::ToInbox)),
                _ => t.read,
            });
            if !offered {
                return Task::none();
            }
        }
        self.act_on_target(act)
    }

    /// `* a`, `* n`: every conversation checked, or none.
    fn check_all(&mut self, all: bool) -> Task<Message> {
        if let Some(shown) = self.search.shown() {
            if shown.all_checked() != all {
                return self.step(Message::Search(search::Msg::CheckAll));
            }
            if !all {
                return self.step(Message::Search(search::Msg::Uncheck));
            }
            return Task::none();
        }
        if !all {
            return self.step(Message::List(list::Message::Uncheck));
        }
        if !self.list.all_checked() {
            return self.step(Message::List(list::Message::CheckAll));
        }
        Task::none()
    }

    /// A key's gesture: on the conversations checked, else on the one
    /// open (section 6).
    fn act_on_target(&mut self, act: Act) -> Task<Message> {
        let checked = match self.search.shown() {
            Some(shown) => !shown.checked().is_empty(),
            None => !self.list.checked().is_empty(),
        };
        match (checked, self.search.is_shown()) {
            (true, true) => self.act_on_search(act, None),
            (true, false) => self.act_on_list(act, None),
            (false, _) => self.act_on_open(act),
        }
    }

    /// A gesture on a row of the list, or on its conversations checked.
    pub(super) fn act_on_list(&mut self, act: Act, row: Option<ConversationId>) -> Task<Message> {
        let Some(account) = self.list.account().cloned() else {
            return Task::none();
        };
        let conversations = match row {
            Some(id) => vec![id],
            None => self.list.checked(),
        };
        if conversations.is_empty() {
            return Task::none();
        }
        let subject = match conversations.as_slice() {
            [one] => self.list.row_of(*one).map(|r| r.subject.clone()),
            _ => None,
        };
        if act.leaves(self.list.place()) {
            self.list.leave(&conversations);
        }
        if row.is_none() {
            self.list.uncheck();
        }
        self.send(act, vec![(account, conversations)], subject)
    }

    /// A gesture on a result of the search, or on its results checked,
    /// each account's in a gesture of its own.
    pub(super) fn act_on_search(&mut self, act: Act, hit: Option<search::HitId>) -> Task<Message> {
        let Some(shown) = self.search.shown_mut() else {
            return Task::none();
        };
        let hits: Vec<search::Hit> = match hit {
            Some(id) => shown.hit(id).copied().into_iter().collect(),
            None => shown.checked(),
        };
        if hits.is_empty() {
            return Task::none();
        }
        let subject = match hits.as_slice() {
            [one] => shown.row(one).map(|r| r.subject.clone()),
            _ => None,
        };
        let mut targets: Vec<(AccountId, Vec<ConversationId>)> = Vec::new();
        for hit in &hits {
            let Some(target) = shown.account(hit) else {
                continue;
            };
            match targets.iter_mut().find(|(a, _)| a == &target.id) {
                Some((_, conversations)) => conversations.push(hit.conversation),
                None => targets.push((target.id.clone(), vec![hit.conversation])),
            }
        }
        if matches!(
            act,
            Act::Archive
                | Act::ToInbox
                | Act::Later { .. }
                | Act::Trash
                | Act::Untrash
                | Act::Spam
                | Act::NotSpam
        ) {
            let ids: Vec<search::HitId> = hits.iter().map(search::Hit::id).collect();
            shown.leave(&ids);
        }
        if hit.is_none() {
            shown.uncheck();
        }
        self.send(act, targets, subject)
    }

    /// A gesture on the conversation open: the reader's toolbar, or a key
    /// with nothing checked.
    pub(super) fn act_on_open(&mut self, act: Act) -> Task<Message> {
        let Some((account, opened)) = self.opened() else {
            return Task::none();
        };
        if self.search.is_shown() {
            return match self.search.shown().and_then(search::Shown::cursor) {
                Some(cursor) => self.act_on_search(act, Some(cursor)),
                None => Task::none(),
            };
        }
        let subject = self
            .reader
            .shown()
            .and_then(|s| s.read.as_ref())
            .and_then(|r| r.row.as_ref())
            .map(|r| r.subject.clone());
        if act.leaves(self.list.place()) {
            self.list.leave(&[opened.conversation]);
        }
        self.send(act, vec![(account, vec![opened.conversation])], subject)
    }

    /// The gesture asked of the background process, an account at a
    /// time; its toast when they answer.
    fn send(
        &mut self,
        act: Act,
        targets: Vec<(AccountId, Vec<ConversationId>)>,
        subject: Option<String>,
    ) -> Task<Message> {
        let Some(client) = self.link.client() else {
            return Task::none();
        };
        // A gesture the account's server does not allow is never asked,
        // whatever asked it (a key, a stale view).
        let targets: Vec<(AccountId, Vec<ConversationId>)> = targets
            .into_iter()
            .filter(|(account, _)| self.offers(account).allows(act))
            .collect();
        if targets.is_empty() {
            return Task::none();
        }
        // "Non lu" on the conversation shown: it stays unread while
        // shown, one the window opened by itself too.
        let shown = self
            .reader
            .shown()
            .map(|shown| (shown.account.clone(), shown.conversation));
        if let Some((account, conversation)) = shown
            && act == Act::Unread
            && targets
                .iter()
                .any(|(a, c)| a == &account && c.contains(&conversation))
        {
            self.his();
            self.triage.opening = Some((account, conversation));
        }
        let n: u64 = targets.iter().map(|(_, c)| c.len() as u64).sum();
        let words = triage::done(self.lang, act, n, subject.as_deref(), &self.clock);
        // Offline: it shows here, and leaves when the network is back.
        let line = targets
            .iter()
            .find(|(account, _)| self.offline(account))
            .map(|(account, _)| {
                let said = if self.is_gmail(account) {
                    owl_words::toast::OFFLINE_GMAIL
                } else {
                    owl_words::toast::OFFLINE_SERVER
                };
                said.get(self.lang).to_owned()
            });
        Task::perform(
            async move {
                let mut answers = Vec::new();
                for (account, conversations) in targets {
                    let answer = client
                        .gesture(account.clone(), act.gesture(conversations))
                        .await
                        .map_err(crate::words::problem);
                    answers.push((account, answer));
                }
                answers
            },
            move |answers| {
                Message::Triage(Msg::Answered {
                    words: words.clone(),
                    line: line.clone(),
                    answers,
                })
            },
        )
    }

    /// Annuler, `z`: the toast's accounts' last gesture, else the account
    /// shown's, one per press.
    fn undo(&mut self) -> Task<Message> {
        if let Some((account, record, what)) = self
            .triage
            .toast
            .as_ref()
            .and_then(|t| t.unsubscribe.clone())
        {
            return self.cancel_unsubscribe(account, record, what);
        }
        let accounts: Vec<AccountId> = match &self.triage.toast {
            Some(toast) if !toast.undo.is_empty() => toast.undo.clone(),
            _ => self.current.clone().into_iter().collect(),
        };
        let Some(client) = self.link.client() else {
            return Task::none();
        };
        if accounts.is_empty() {
            return Task::none();
        }
        // What it brings back returns from where it went (opening.md,
        // section 6.1).
        self.list.undoing();
        Task::perform(
            async move {
                let mut answers = Vec::new();
                for account in accounts {
                    let answer = client
                        .undo(account.clone())
                        .await
                        .map_err(crate::words::problem);
                    answers.push((account, answer));
                }
                answers
            },
            |answers| Message::Triage(Msg::Undone(answers)),
        )
    }

    /// "Réessayer" or "Laisser" on the refused record the reader shows.
    pub(super) fn refused_choice(&mut self, retry: bool, record: i64) -> Task<Message> {
        let Some(account) = self.reader.shown().map(|s| s.account.clone()) else {
            return Task::none();
        };
        let Some(client) = self.link.client() else {
            return Task::none();
        };
        Task::perform(
            async move {
                let done = if retry {
                    client.retry(account, record).await.map(drop)
                } else {
                    client.drop_refused(account, record).await.map(drop)
                };
                done.map_err(crate::words::problem)
            },
            |done| Message::Triage(Msg::Done(done)),
        )
    }

    /// The conversation the reader shows, when the window opened it by
    /// itself after a gesture and it is not his yet: the reader's view
    /// then says his first press or scroll in it.
    pub(super) fn unasked(&self) -> Option<(AccountId, ConversationId)> {
        if self.search.is_shown() {
            let (account, opened) = self.search.unasked()?;
            return Some((account.clone(), opened.conversation));
        }
        Some((self.current.clone()?, self.list.unasked()?))
    }

    /// He acted in the conversation the window opened by itself, or
    /// stayed on it: it is read as one he opened.
    pub(super) fn his(&mut self) {
        self.list.his();
        self.search.his();
    }

    /// The window has the keyboard, or lost it: he stays on what it
    /// shows from now, or no longer.
    pub(super) fn staying_focused(&mut self, on: bool) {
        let now = self.pace.now();
        if let Some(staying) = &mut self.triage.staying {
            staying.since = on.then_some(now);
        }
    }

    /// The window counts the time he stays on a conversation.
    pub(super) fn stays(&self) -> bool {
        self.triage
            .staying
            .as_ref()
            .is_some_and(|s| s.since.is_some())
    }

    /// Time went by on the conversation the window opened by itself.
    fn stayed(&mut self) {
        let now = self.pace.now();
        let since = self.triage.staying.as_ref().and_then(|s| s.since);
        if since.is_some_and(|since| now.saturating_duration_since(since) >= triage::STAY) {
            self.his();
        }
    }

    /// The reader shows an unread conversation: it is marked read, once
    /// (section 2); `j` and `k` too. One the window opened by itself
    /// after a gesture waits until it is his.
    pub(super) fn send_opening(&mut self) -> Task<Message> {
        let unread = self.reader.shown().and_then(|shown| {
            let read = shown.read.as_ref()?;
            let unread = read.row.as_ref().is_some_and(|row| row.unread);
            unread.then(|| ((shown.account.clone(), shown.conversation), read.spam))
        });
        let Some((this, spam)) = unread else {
            self.triage.staying = None;
            return Task::none();
        };
        if self.unasked().as_ref() == Some(&this) {
            if self.triage.staying.as_ref().map(|s| &s.this) != Some(&this) {
                self.triage.staying = Some(Staying {
                    this,
                    since: self.focused.then(|| self.pace.now()),
                });
            }
            return Task::none();
        }
        self.triage.staying = None;
        if self.triage.opening.as_ref() == Some(&this) {
            return Task::none();
        }
        let Some(client) = self.link.client() else {
            return Task::none();
        };
        self.triage.opening = Some(this.clone());
        let (account, conversation) = this;
        Task::perform(
            async move {
                client
                    .opened(account, conversation, spam)
                    .await
                    .map(drop)
                    .map_err(crate::words::problem)
            },
            |done| Message::Triage(Msg::Done(done)),
        )
    }

    /// A gesture's event: an agent's, on the account shown, is toasted
    /// once, with its name; a draft it prepared, once its subject is read.
    pub(super) fn on_gesture(&mut self, event: &GestureEvent) -> Task<Message> {
        let Actor::Agent(agent) = &event.who else {
            return Task::none();
        };
        if self.current.as_ref() != Some(&event.account)
            || matches!(
                event.state,
                RecordState::Cancelled | RecordState::Undone | RecordState::Refused
            )
            || !self
                .triage
                .seen
                .insert((event.account.clone(), event.record))
        {
            return Task::none();
        }
        if event.kind == GestureKind::CreateDraft {
            return self.prepared(event, agent.as_str());
        }
        let lang = self.lang;
        let Some(words) = triage::agent(lang, event.kind, agent.as_str(), event.conversations)
        else {
            return Task::none();
        };
        self.triage.said.insert(
            (event.account.clone(), event.record),
            triage::what(lang, event.kind, event.conversations, Some(&event.who)),
        );
        self.triage.toast = Some(Toast::new(words, None, vec![event.account.clone()]));
        Task::none()
    }

    /// An agent's draft: its subject and its conversation read from the
    /// store, then its toast (writing.md, section 10).
    fn prepared(&self, event: &GestureEvent, agent: &str) -> Task<Message> {
        let (Some(draft), Some(store)) = (event.draft, self.store(&event.account).cloned()) else {
            return Task::none();
        };
        let (account, record, agent) = (event.account.clone(), event.record, agent.to_owned());
        let draft = DraftId(draft);
        Task::perform(
            async move { store.read(move |r| r.draft(draft)).await },
            move |read| match read {
                Ok(Ok(Some(kept))) => Message::Triage(Msg::Prepared {
                    record,
                    agent,
                    subject: kept.fields.subject,
                    draft: Prepared {
                        account,
                        draft,
                        conversation: kept.conversation.filter(|_| kept.mode != DraftMode::New),
                    },
                }),
                Ok(Ok(None)) => Message::Triage(Msg::Done(Ok(()))),
                Ok(Err(e)) => {
                    tracing::warn!(error = %e, "an agent's draft did not read");
                    Message::Triage(Msg::Done(Ok(())))
                }
                Err(e) => {
                    tracing::warn!(error = %e, "an agent's draft did not read");
                    Message::Triage(Msg::Done(Ok(())))
                }
            },
        )
    }

    /// An account's new state: back from offline, the gestures that
    /// waited are counted until they are done.
    pub(super) fn state_changed(&mut self, account: &AccountId, was_offline: bool) {
        if !was_offline || self.offline(account) {
            return;
        }
        let waiting = self.waiting(account);
        if waiting > 0 {
            self.triage.back.insert(account.clone(), waiting);
        }
    }

    pub(super) fn offline(&self, account: &AccountId) -> bool {
        self.state(account).is_some_and(|sync| {
            matches!(
                AccountState::of(sync, &self.clock),
                AccountState::Offline { .. }
            )
        })
    }

    /// The account's counts read again: once nothing waits after the
    /// network came back, "Réseau revenu : <n> gestes faits".
    pub(super) fn counted(&mut self, account: &AccountId) {
        let Some(waiting) = self.sidebar.counts(account).map(|p| p.waiting) else {
            return;
        };
        if waiting > 0 {
            return;
        }
        let Some(n) = self.triage.back.remove(account) else {
            return;
        };
        if self.current.as_ref() != Some(account) {
            return;
        }
        let n_ = triage::grouped(self.lang, n);
        let words = if self.is_gmail(account) {
            owl_words::toast::network_back_gmail(self.lang, n_)
        } else {
            owl_words::toast::network_back_server(self.lang, n_)
        };
        self.triage.toast = Some(Toast::said(words));
    }

    /// The gestures waiting on `account`, as the store last counted them.
    pub(super) fn waiting(&self, account: &AccountId) -> u64 {
        self.sidebar.counts(account).map_or(0, |p| p.waiting)
    }
}

/// The chooser's field focused: the hour is typed at once.
fn focus_hour() -> Task<Message> {
    iced::widget::operation::focus(later::hour_field())
}
