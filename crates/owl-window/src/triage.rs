//! Triage in the window (triage.md, sections 4, 5 and 6): the gestures a
//! button or a key asks for, the toast that says what one did with its
//! Annuler and countdown, and the words of both. The window sends; the
//! background process records, and the rows follow the store.

use std::collections::HashSet;
use std::hash::Hash;
use std::time::{Duration, Instant};

use owl_link::{GestureAnswer, Problem, UndoAnswer};
use owl_types::{AccountId, Actor, GestureKind};
use owl_words::{Count, Lang, number, toast as words};

use crate::clock::Clock;
use crate::shortcut;
use crate::ui::Icon;
use crate::ui::motion::{self, Pose, Tween};

/// At most this many conversations a gesture (section 6).
pub const MOST: usize = 10_000;
/// How long a toast shows.
pub const TOAST: Duration = Duration::from_secs(10);
/// How often time is looked at while its countdown is still (reduced
/// motion): it goes once its time is over.
pub const TICK: Duration = Duration::from_millis(250);

/// How long he stays on a conversation the window opened by itself after
/// a gesture before it is marked read as one he opened (section 2), the
/// window having the keyboard.
pub const STAY: Duration = Duration::from_secs(5);

/// A gesture the window offers.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Act {
    /// "Ranger", `e`.
    Archive,
    /// "Lu", `⇧I`.
    Read,
    /// "Non lu", `⇧U`: kept at the top.
    Unread,
    /// "Remettre dans la boîte".
    ToInbox,
    /// "Plus tard", `b`: back at `until` (seconds since the epoch), as the
    /// picker chose.
    Later { until: i64 },
    /// "Corbeille", `#`: the conversation open at once, those checked
    /// once its sheet asked (section 11).
    Trash,
    /// "Remettre", `#` in the Trash: out of it, where it was.
    Untrash,
    /// "Pas important", on a mail an agent marked (section 9).
    Unimportant,
    /// "Signaler comme spam", `!` (spam.md, section 5).
    Spam,
    /// "Pas un spam", `!` in Spam.
    NotSpam,
}

impl Act {
    pub fn kind(self) -> GestureKind {
        match self {
            Act::Archive => GestureKind::Archive,
            Act::Read => GestureKind::MarkRead,
            Act::Unread => GestureKind::MarkUnread,
            Act::ToInbox => GestureKind::MoveToInbox,
            Act::Later { .. } => GestureKind::Later,
            Act::Trash => GestureKind::Trash,
            Act::Untrash => GestureKind::Untrash,
            Act::Unimportant => GestureKind::UnmarkImportant,
            Act::Spam => GestureKind::Spam,
            Act::NotSpam => GestureKind::NotSpam,
        }
    }

    /// The gesture asked of the background process.
    pub fn gesture(self, conversations: Vec<owl_types::ConversationId>) -> owl_types::Gesture {
        let gesture = owl_types::Gesture::on(self.kind(), conversations);
        match self {
            Act::Later { until } => gesture.until(until),
            _ => gesture,
        }
    }

    /// It takes conversations out of the list that shows them.
    pub fn leaves(self, place: crate::list::Place) -> bool {
        use crate::list::Place;
        match self {
            Act::Archive => place == Place::Inbox,
            Act::Later { .. } => place == Place::Inbox,
            Act::ToInbox => place == Place::Later,
            Act::Trash | Act::Spam => true,
            Act::NotSpam => place == Place::Spam,
            Act::Untrash => place == Place::Trash,
            Act::Read | Act::Unread | Act::Unimportant => false,
        }
    }

    /// Its button, wherever one offers it: a row's hover, the bar over the
    /// rows checked, the reader's.
    pub fn face(self, lang: Lang) -> Face {
        use owl_words::triage as words;
        let (words, icon, key, name) = match self {
            Act::Archive => (
                words::ARCHIVE,
                Icon::Archive,
                Some(shortcut::ARCHIVE),
                "archive",
            ),
            Act::Read => (words::READ, Icon::Check, Some(shortcut::read(lang)), "read"),
            Act::Unread => (
                words::UNREAD,
                Icon::Unread,
                Some(shortcut::unread(lang)),
                "unread",
            ),
            Act::ToInbox => (words::TO_INBOX, Icon::Inbox, None, "to-inbox"),
            Act::Later { .. } => (
                owl_words::later::TITLE,
                Icon::Clock,
                Some(shortcut::LATER),
                "later",
            ),
            Act::Trash => (words::TRASH, Icon::Trash, Some(shortcut::TRASH), "trash"),
            // The Trash's own key, there (section 11).
            Act::Untrash => (words::UNTRASH, Icon::Undo, Some(shortcut::TRASH), "untrash"),
            // A link among the reader's facts, never a button.
            Act::Unimportant => (
                owl_words::reader::NOT_IMPORTANT,
                Icon::X,
                None,
                "unimportant",
            ),
            Act::Spam => (words::REPORT_SPAM, Icon::Spam, Some(shortcut::SPAM), "spam"),
            Act::NotSpam => (
                words::NOT_SPAM,
                Icon::Inbox,
                Some(shortcut::SPAM),
                "not-spam",
            ),
        };
        Face {
            words: words.get(lang),
            icon,
            key,
            name,
        }
    }
}

/// How a gesture's button shows and is said: one place, so that what is
/// drawn and what a screen reader hears name the same words and key.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct Face {
    pub words: &'static str,
    pub icon: Icon,
    /// Its key, said in its tip.
    pub key: Option<&'static str>,
    /// Its node's name, after its owner's key (`reader:archive`).
    pub name: &'static str,
}

/// What a conversation offers where it shows, on its row's hover and in
/// the reader's bar (section 6).
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct Tools {
    /// The gesture that moves it: "Pas un spam" in Spam, "Remettre" in
    /// the Trash, "Remettre dans la boîte" out of the inbox, else "Ranger"
    /// where the server archives.
    pub moving: Option<Act>,
    /// "Plus tard".
    pub later: bool,
    /// "Lu" and "Non lu".
    pub marks: bool,
    /// "Corbeille", with no sheet (section 11), and "Signaler comme spam"
    /// (spam.md, section 5): the reader's bar only, a row's hover stays
    /// three buttons.
    pub trash: bool,
    pub report: bool,
}

impl Tools {
    pub fn of(row: &owl_store::RowRead, offers: Offers) -> Tools {
        // In the Trash, the way back and nothing else (section 11): the
        // server's Trash takes no command but the move out. A conversation
        // half in it, or half in Spam, is there where its mail there
        // shows it, and the store's row says so there only (item 6;
        // spam.md, section 3): everywhere else it offers what follows, on
        // its other mail.
        if row.trashed && !row.spam {
            return Tools {
                moving: Some(Act::Untrash),
                later: false,
                marks: false,
                trash: false,
                report: false,
            };
        }
        let moving = if row.spam {
            Act::NotSpam
        } else if row.inbox {
            Act::Archive
        } else {
            Act::ToInbox
        };
        Tools {
            moving: offers.allows(moving).then_some(moving),
            later: !row.spam && offers.later,
            marks: true,
            trash: !row.spam && offers.trash,
            report: !row.spam && offers.spam,
        }
    }

    /// The reader's bar after "Plus tard", in its order (the mockup's
    /// S53): what moves it, "Non lu", "Corbeille", "Spam".
    pub fn bar(self) -> impl Iterator<Item = Act> {
        self.moving
            .into_iter()
            .chain(self.marks.then_some(Act::Unread))
            .chain(self.trash.then_some(Act::Trash))
            .chain(self.report.then_some(Act::Spam))
    }
}

/// The gestures an account's server lets the window offer (section 12,
/// choice 7): without UIDPLUS, no Ranger, Plus tard nor Corbeille;
/// without a `\Trash` mailbox, no Corbeille; without `\Junk`, no Spam
/// (spam.md, section 1).
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct Offers {
    pub archive: bool,
    pub later: bool,
    pub trash: bool,
    pub spam: bool,
    /// "Se désabonner": the account writes (gmail-misses.md section 1.2).
    pub unsubscribe: bool,
}

impl Offers {
    /// Everything: Gmail, or a server not known to lack anything.
    pub const ALL: Offers = Offers {
        archive: true,
        later: true,
        trash: true,
        spam: true,
        unsubscribe: true,
    };

    /// What `moves` (UIDPLUS), `trash` (a `\Trash` mailbox) and `junk` (a
    /// `\Junk` one) allow.
    pub fn of(moves: bool, trash: bool, junk: bool) -> Offers {
        Offers {
            archive: moves,
            later: moves,
            trash: moves && trash,
            spam: moves && junk,
            unsubscribe: true,
        }
    }

    pub fn allows(self, act: Act) -> bool {
        match act {
            Act::Archive => self.archive,
            Act::Later { .. } => self.later,
            Act::Trash => self.trash,
            Act::Spam | Act::NotSpam => self.spam,
            Act::Read | Act::Unread | Act::ToInbox | Act::Untrash | Act::Unimportant => true,
        }
    }

    /// What both offer: a batch over several accounts.
    pub fn and(self, other: Offers) -> Offers {
        Offers {
            archive: self.archive && other.archive,
            later: self.later && other.later,
            trash: self.trash && other.trash,
            spam: self.spam && other.spam,
            unsubscribe: self.unsubscribe && other.unsubscribe,
        }
    }
}

/// What the bar over the rows checked offers (section 6), from its first
/// gesture ([`crate::list::first_act`]): in Spam, "Pas un spam" and "Lu"
/// (spam.md, section 5); in the Trash, "Remettre" alone (section 11).
/// The bar draws it and the keys over the rows checked ask it, so that
/// both say the same.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct BatchTools {
    /// Its first button, filled.
    pub first: Option<Act>,
    /// "Lu".
    pub read: bool,
    /// "Plus tard", "Corbeille" (its sheet) and "Spam", each where the
    /// accounts checked allow it, never in Spam nor the Trash.
    pub later: bool,
    pub trash: bool,
    pub report: bool,
}

impl BatchTools {
    pub fn of(first: Act, offers: Offers) -> BatchTools {
        let rest = !matches!(first, Act::NotSpam | Act::Untrash);
        BatchTools {
            first: offers.allows(first).then_some(first),
            read: first != Act::Untrash,
            later: rest && offers.later,
            trash: rest && offers.trash,
            report: rest && offers.spam,
        }
    }
}

/// The triage keys (section 6), when no field has them.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Key {
    /// `e`.
    Archive,
    /// `⇧I`.
    Read,
    /// `⇧U`.
    Unread,
    /// `z`: the last gesture undone.
    Undo,
    /// `b`: the Plus tard picker.
    Later,
    /// `#`: the conversation open to the Trash, or its sheet for what is
    /// checked; in the Trash, "Remettre".
    Trash,
    /// `!`: report as spam; in Spam, not spam.
    Spam,
    /// `*`, then `a` (all) or `n` (none).
    Star,
    All,
    None,
}

/// What triage tells the window.
#[derive(Debug, Clone)]
pub enum Msg {
    Key(Key),
    /// A gesture's records, by account, and what its toast says.
    Answered {
        words: String,
        line: Option<String>,
        answers: Vec<(AccountId, Result<GestureAnswer, Problem>)>,
    },
    /// The toast's "Annuler".
    Undo,
    Undone(Vec<(AccountId, Result<UndoAnswer, Problem>)>),
    /// The toast's ✕.
    Close,
    /// Time went by: the countdown moves, and he stays on the
    /// conversation the window opened by itself.
    Tick(Instant),
    /// Shift held or not: a box pressed with it checks a range.
    Shift(bool),
    /// "Réessayer", "Laisser" or an opening answered: a refusal said.
    Done(Result<(), Problem>),
    /// The Plus tard picker.
    Later(crate::later::Msg),
    /// The Trash's sheet: "Mettre à la corbeille", or "Annuler".
    TrashGo,
    TrashCancel,
    /// An agent's draft, read from the store: its toast, "<agent> a
    /// préparé un brouillon : « <objet> »", with Ouvrir and Annuler.
    Prepared {
        record: i64,
        agent: String,
        subject: String,
        draft: Prepared,
    },
}

/// A count as people read it: "10 000" in French.
#[derive(Debug, Clone, Copy)]
pub struct Grouped {
    pub n: u64,
    pub lang: Lang,
}

impl std::fmt::Display for Grouped {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.write_str(&number::grouped(self.lang, self.n))
    }
}

impl Count for Grouped {
    fn count(self) -> u64 {
        self.n
    }
}

pub fn grouped(lang: Lang, n: u64) -> Grouped {
    Grouped { n, lang }
}

/// A draft an agent prepared, as its toast's "Ouvrir" opens it: a
/// reply's under its conversation, as Brouillons does.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Prepared {
    pub account: AccountId,
    pub draft: owl_types::DraftId,
    pub conversation: Option<owl_types::ConversationId>,
}

/// The toast shown: its words, its line, the accounts its Annuler undoes
/// (none after an undo), and how much of its time is left.
#[derive(Debug, Clone)]
pub struct Toast {
    pub words: String,
    pub line: Option<String>,
    pub undo: Vec<AccountId>,
    /// "Ouvrir": the draft an agent prepared (writing.md, section 10).
    pub open: Option<Prepared>,
    /// An unsubscribing held (gmail-misses.md section 1.2): Annuler takes
    /// its record back, and says it undid `.2`.
    pub unsubscribe: Option<(AccountId, i64, String)>,
    shown: Instant,
    pub left: f32,
    /// As it comes (opening.md, section 6.1).
    rise: Option<Tween>,
    /// The window showed it: it has its time and its rise.
    stamped: bool,
}

impl Toast {
    /// A toast that only says: no second line, nothing to undo.
    pub fn said(words: String) -> Toast {
        Toast::new(words, None, Vec::new())
    }

    pub fn new(words: String, line: Option<String>, undo: Vec<AccountId>) -> Toast {
        Toast {
            words,
            line,
            undo,
            open: None,
            unsubscribe: None,
            shown: Instant::now(),
            left: 1.0,
            rise: None,
            stamped: false,
        }
    }

    /// It has an Annuler.
    pub fn undoes(&self) -> bool {
        !self.undo.is_empty() || self.unsubscribe.is_some()
    }

    /// Just made: the window has not shown it yet.
    pub(crate) fn new_one(&self) -> bool {
        !self.stamped
    }

    /// Shown from `now`, rising as `rise` goes.
    pub(crate) fn shown(mut self, now: Instant, rise: Option<Tween>) -> Toast {
        self.shown = now;
        self.rise = rise;
        self.stamped = true;
        self
    }

    /// Where it is as it comes.
    pub fn pose(&self, now: Instant) -> Pose {
        self.rise
            .as_ref()
            .map_or(Pose::REST, |rise| motion::rising(rise.at(now)))
    }

    /// Everything at its end: reduced motion.
    pub(crate) fn still(&mut self) {
        self.rise = None;
    }

    /// Time went by: what is left; gone at zero.
    pub fn tick(&mut self, now: Instant) -> bool {
        let gone = now.saturating_duration_since(self.shown).as_secs_f32();
        self.left = (1.0 - gone / TOAST.as_secs_f32()).max(0.0);
        self.left > 0.0
    }
}

/// A quoted subject, cut as the mockup cuts it.
pub fn quoted(subject: &str) -> String {
    let chars: Vec<char> = subject.chars().collect();
    if chars.len() > 46 {
        let cut: String = chars[..44].iter().collect();
        format!("{cut}…")
    } else {
        subject.to_owned()
    }
}

/// What a gesture of the user's did, as its toast says it: one
/// conversation by its subject where the mockup names it; a time to come
/// back as `clock` says it.
pub fn done(lang: Lang, act: Act, n: u64, subject: Option<&str>, clock: &Clock) -> String {
    let n_ = grouped(lang, n);
    match (act, n, subject) {
        (Act::Later { until }, ..) => {
            let when = crate::later::said(lang, clock.local(until), clock.today());
            if n == 1 {
                words::later_one(lang, when)
            } else {
                words::later_n(lang, words::LaterN { n: n_, when })
            }
        }
        (Act::Trash, 1, Some(subject)) => words::trash_one(lang, quoted(subject)),
        (Act::Trash, ..) => words::trash(lang, n_),
        (Act::Untrash, 1, _) => words::UNTRASH_ONE.get(lang).to_owned(),
        (Act::Untrash, ..) => words::untrash(lang, n_),
        (Act::Archive, 1, Some(subject)) => words::archived_one(lang, quoted(subject)),
        (Act::Archive, ..) => words::archived(lang, n_),
        (Act::Read, 1, _) => words::READ_ONE.get(lang).to_owned(),
        (Act::Read, ..) => words::read(lang, n_),
        (Act::Unread, ..) => words::UNREAD.get(lang).to_owned(),
        (Act::ToInbox, 1, _) => words::TO_INBOX_ONE.get(lang).to_owned(),
        (Act::ToInbox, ..) => words::to_inbox(lang, n_),
        (Act::Unimportant, 1, Some(subject)) => words::unimportant_one(lang, quoted(subject)),
        (Act::Unimportant, ..) => words::unimportant(lang, n_),
        (Act::Spam, 1, Some(subject)) => words::spam_one(lang, quoted(subject)),
        (Act::Spam, ..) => words::spam(lang, n_),
        (Act::NotSpam, 1, Some(subject)) => words::not_spam_one(lang, quoted(subject)),
        (Act::NotSpam, ..) => words::not_spam(lang, n_),
    }
}

/// A record by its kind and count, for what was undone when the window
/// did not word it itself: an agent's, or one of before this window.
pub fn what(lang: Lang, kind: GestureKind, n: u64, by: Option<&Actor>) -> String {
    let n_ = grouped(lang, n);
    let what = match kind {
        GestureKind::Archive => words::archived(lang, n_),
        GestureKind::MarkRead => words::read(lang, n_),
        GestureKind::MarkUnread => words::unread_n(lang, n_),
        GestureKind::MoveToInbox => words::to_inbox(lang, n_),
        GestureKind::Later => words::later(lang, n_),
        GestureKind::AddLabel => words::label(lang, n_),
        GestureKind::RemoveLabel => words::unlabel(lang, n_),
        GestureKind::MarkImportant => words::important(lang, n_),
        GestureKind::UnmarkImportant => words::unimportant(lang, n_),
        GestureKind::Trash => words::trash(lang, n_),
        GestureKind::Untrash => words::untrash(lang, n_),
        GestureKind::Spam => words::spam(lang, n_),
        GestureKind::NotSpam => words::not_spam(lang, n_),
        // Drafts' toasts are their own (writing.md, section 10).
        GestureKind::CreateDraft
        | GestureKind::UpdateDraft
        | GestureKind::SaveDraft
        | GestureKind::DiscardDraft => words::label(lang, n_),
    };
    match by {
        Some(Actor::Agent(agent)) => words::by(
            lang,
            words::By {
                what,
                agent: agent.as_str(),
            },
        ),
        _ => what,
    }
}

/// An agent's gesture, its toast: the agent named as it connected.
pub fn agent(lang: Lang, kind: GestureKind, agent: &str, n: u64) -> Option<String> {
    let n = grouped(lang, n);
    Some(match kind {
        GestureKind::Archive => words::agent_archived(lang, words::AgentArchived { n, agent }),
        GestureKind::MarkRead => words::agent_read(lang, words::AgentRead { n, agent }),
        GestureKind::MarkUnread => words::agent_unread(lang, words::AgentUnread { n, agent }),
        GestureKind::MoveToInbox => words::agent_to_inbox(lang, words::AgentToInbox { n, agent }),
        GestureKind::Later => words::agent_later(lang, words::AgentLater { n, agent }),
        GestureKind::AddLabel => words::agent_label(lang, words::AgentLabel { n, agent }),
        GestureKind::RemoveLabel => words::agent_unlabel(lang, words::AgentUnlabel { n, agent }),
        GestureKind::MarkImportant => {
            words::agent_important(lang, words::AgentImportant { n, agent })
        }
        GestureKind::UnmarkImportant => {
            words::agent_unimportant(lang, words::AgentUnimportant { n, agent })
        }
        // Agents cannot trash nor report spam; drafts' toasts are their
        // own.
        GestureKind::Trash
        | GestureKind::Untrash
        | GestureKind::Spam
        | GestureKind::NotSpam
        | GestureKind::CreateDraft
        | GestureKind::UpdateDraft
        | GestureKind::SaveDraft
        | GestureKind::DiscardDraft => return None,
    })
}

/// "Annulé : <what>", the first letter of what was said lowered.
pub fn undone(lang: Lang, what: &str) -> String {
    let mut chars = what.chars();
    let lowered = match chars.next() {
        Some(c) => c.to_lowercase().chain(chars).collect(),
        None => String::new(),
    };
    words::undone(lang, lowered)
}

/// What a list or the search's results have checked (section 6): the
/// set, and the last one checked or unchecked, a Shift range's start. The
/// order is the caller's, newest first.
#[derive(Debug, Clone)]
pub struct Checks<K> {
    set: HashSet<K>,
    anchor: Option<K>,
}

impl<K> Default for Checks<K> {
    fn default() -> Self {
        Checks {
            set: HashSet::new(),
            anchor: None,
        }
    }
}

impl<K: Copy + Eq + Hash> Checks<K> {
    pub fn is_empty(&self) -> bool {
        self.set.is_empty()
    }

    pub fn contains(&self, key: K) -> bool {
        self.set.contains(&key)
    }

    /// Those of `order` checked, in its order, at most [`MOST`].
    pub fn picked<T>(&self, order: impl IntoIterator<Item = T>, key: impl Fn(&T) -> K) -> Vec<T> {
        if self.set.is_empty() {
            return Vec::new();
        }
        order
            .into_iter()
            .filter(|item| self.set.contains(&key(item)))
            .take(MOST)
            .collect()
    }

    /// Every one "Tout cocher" takes (the first [`MOST`] of `order`) is
    /// checked: it says "Tout décocher".
    pub fn all(&self, order: impl IntoIterator<Item = K>) -> bool {
        !self.set.is_empty() && order.into_iter().take(MOST).all(|k| self.set.contains(&k))
    }

    /// "Tout cocher": the first [`MOST`] of `order` checked, or none when
    /// they all were.
    pub fn toggle_all(&mut self, order: &[K]) {
        if self.all(order.iter().copied()) {
            self.clear();
        } else {
            self.set = order.iter().take(MOST).copied().collect();
        }
    }

    /// `key` checked or not; with `range`, every one of `order` from the
    /// last one checked or unchecked to it, checked.
    pub fn check(&mut self, key: K, range: bool, order: &[K]) {
        let at = |k: K| order.iter().position(|o| *o == k);
        match (range, self.anchor.and_then(at), at(key)) {
            (true, Some(from), Some(to)) => {
                let (a, b) = (from.min(to), from.max(to));
                self.set.extend(order[a..=b].iter().copied());
            }
            _ => {
                if !self.set.remove(&key) {
                    self.set.insert(key);
                }
            }
        }
        self.anchor = Some(key);
    }

    /// Nothing checked: after a gesture on what was.
    pub fn clear(&mut self) {
        self.set.clear();
        self.anchor = None;
    }

    /// Only those still shown kept, once the list is read again.
    pub fn keep(&mut self, present: &HashSet<K>) {
        self.set.retain(|k| present.contains(k));
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn checks_toggle_range_and_all() {
        let order = [5, 4, 3, 2, 1];
        let mut checks = Checks::default();
        checks.check(4, false, &order);
        checks.check(2, true, &order);
        assert_eq!(checks.picked(order, |k| *k), [4, 3, 2]);
        checks.check(3, false, &order);
        assert_eq!(checks.picked(order, |k| *k), [4, 2]);
        assert!(!checks.all(order));
        checks.toggle_all(&order);
        assert!(checks.all(order));
        checks.keep(&HashSet::from([5, 1]));
        assert_eq!(checks.picked(order, |k| *k), [5, 1]);
        checks.toggle_all(&[5, 1]);
        assert!(checks.is_empty());
    }

    #[test]
    fn a_toast_says_what_was_done_in_both_languages() {
        let fr = Lang::French;
        assert_eq!(
            done(fr, Act::Archive, 1, Some("Point jeudi"), &Clock::mockup()),
            "«\u{202F}Point jeudi\u{202F}» lue et rangée"
        );
        assert_eq!(
            done(fr, Act::Archive, 10_000, None, &Clock::mockup()),
            "10\u{202F}000 conversations lues et rangées"
        );
        assert_eq!(done(fr, Act::Read, 1, Some("x"), &Clock::mockup()), "Lue");
        assert_eq!(
            done(fr, Act::Read, 4, None, &Clock::mockup()),
            "4 conversations lues"
        );
        assert_eq!(
            done(fr, Act::Unread, 3, None, &Clock::mockup()),
            "Non lu, gardé en haut"
        );
        assert_eq!(
            done(Lang::English, Act::Archive, 2, None, &Clock::mockup()),
            "2 conversations read and archived"
        );
        assert_eq!(
            done(fr, Act::Unimportant, 1, Some("Alerte"), &Clock::mockup()),
            "«\u{202F}Alerte\u{202F}»\u{202F}: pas important"
        );
        assert_eq!(
            done(
                Lang::English,
                Act::Unimportant,
                1,
                Some("Alert"),
                &Clock::mockup()
            ),
            "“Alert”: not important"
        );
        let secretaire = Actor::Agent(owl_types::AgentName::new("secretaire").unwrap());
        assert_eq!(
            undone(fr, &what(fr, GestureKind::Archive, 4, Some(&secretaire))),
            "Annulé\u{202F}: 4 conversations lues et rangées par secretaire"
        );
        assert_eq!(
            agent(fr, GestureKind::Archive, "secretaire", 4).as_deref(),
            Some("secretaire a rangé 4 conversations")
        );
        assert_eq!(quoted(&"a".repeat(50)).chars().count(), 45);
    }
}
