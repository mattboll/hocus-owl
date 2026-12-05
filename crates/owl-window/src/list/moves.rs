//! What moves in the list (opening.md, section 6.1): rows leaving, a fold
//! archived whole, rows arriving, rows an undo brings back. The list keeps
//! the store's word: a row leaves once the store no longer lists it, and
//! is drawn where it was until it is gone ([`Ghost`]); one the store lists
//! again while it leaves turns back from where it is.

use std::collections::{HashMap, HashSet};
use std::time::{Duration, Instant};

use owl_store::{ConversationId, EntryKind, Fold, Listing, RowRead};

use super::Days;
use crate::ui::motion::{self, Pose, Tween};

/// How long after an undo is asked what comes back is its doing.
const UNDOING: Duration = Duration::from_secs(2);
/// What left is remembered for an undo, at most.
const LEFT: usize = 20_000;

/// An entry of the listing, as it stays across reads.
#[derive(Debug, Clone, PartialEq, Eq, Hash)]
pub enum Key {
    Conversation(ConversationId),
    Fold(String),
}

impl Key {
    pub fn of(listing: &Listing, kind: EntryKind) -> Option<Key> {
        match kind {
            EntryKind::Conversation { id, .. } => Some(Key::Conversation(id)),
            EntryKind::Fold(f) => listing.folds.get(f).map(|f| Key::Fold(f.source.clone())),
        }
    }
}

/// A part of what left: a row, or a piece of a fold's card.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Piece {
    Row,
    Head,
    Mail(usize),
    End,
}

/// What a ghost shows, as it was when it left.
#[derive(Debug, Clone)]
pub enum Gone {
    Row { row: Box<RowRead>, chips: bool },
    Fold { fold: Box<Fold>, open: bool },
}

/// An entry the store no longer lists, drawn where it was while it
/// leaves.
#[derive(Debug, Clone)]
pub struct Ghost {
    pub key: Key,
    /// The day it was listed under: its header stays while it leaves.
    pub days: Days,
    pub gone: Gone,
    tween: Tween,
    /// It shows before this entry; at the end without one.
    pub before: Option<Key>,
}

impl Ghost {
    pub fn is_fold(&self) -> bool {
        matches!(self.gone, Gone::Fold { .. })
    }
}

/// How an entry came into the list.
#[derive(Debug, Clone)]
pub enum Entering {
    /// New mail, Plus tard's return: from above.
    Arrive { tween: Tween, glow: Tween },
    /// An undo: from the right, where it went.
    Return { tween: Tween, glow: Tween },
    /// Listed again while it left: turned back from where it was.
    Back {
        tween: Tween,
        fold: bool,
        glow: Tween,
    },
}

/// A row's or a piece's pose: where it is, how much of it shows, and how
/// much of its glow.
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct Posed {
    pub pose: Pose,
    pub glow: f32,
}

impl Entering {
    pub fn posed(&self, piece: Piece, now: Instant) -> Posed {
        match self {
            Entering::Arrive { tween, glow } => Posed {
                pose: motion::arriving(tween.at(now)),
                glow: motion::glow(glow.at(now)),
            },
            Entering::Return { tween, glow } => Posed {
                pose: motion::returning(tween.at(now)),
                glow: motion::glow(glow.at(now)),
            },
            Entering::Back { tween, fold, glow } => Posed {
                pose: leaving_pose(*fold, piece, tween.at(now)),
                glow: motion::glow(glow.at(now)),
            },
        }
    }

    fn moving(&self, now: Instant) -> bool {
        match self {
            Entering::Arrive { tween, glow }
            | Entering::Return { tween, glow }
            | Entering::Back { tween, glow, .. } => tween.moving(now) || glow.moving(now),
        }
    }

    /// Its height moves: it was closing when it came back.
    fn opens(&self, now: Instant) -> bool {
        matches!(self, Entering::Back { tween, .. } if tween.moving(now))
    }
}

/// A piece of what leaves, `u` of its leaving in.
fn leaving_pose(fold: bool, piece: Piece, u: f32) -> Pose {
    if !fold {
        return motion::leaving(u);
    }
    let (mails, card) = motion::fold_leaving(u);
    match piece {
        Piece::Mail(_) => mails,
        Piece::Row | Piece::Head | Piece::End => card,
    }
}

/// What moves in the list, and what it needs to know what comes next.
#[derive(Debug, Default)]
pub struct Moves {
    pub ghosts: Vec<Ghost>,
    pub entering: HashMap<Key, Entering>,
    /// What left this list since it was shown: what an undo brings back.
    left: HashSet<Key>,
    /// When an undo was asked.
    undoing: Option<Instant>,
}

/// What the list was, as the reading of a new listing finds it.
pub struct Before<'a> {
    pub listing: &'a Listing,
    /// Its display order: each entry's and ghost's key, once, with the day
    /// it shows under, and whether it showed on screen.
    pub order: Vec<(Key, Days, bool)>,
    pub rows: &'a HashMap<owl_types::LocalId, RowRead>,
    pub open_folds: &'a HashSet<String>,
}

impl Moves {
    /// Something moves at `now`.
    pub fn moving(&self) -> bool {
        !self.ghosts.is_empty() || !self.entering.is_empty()
    }

    /// An undo was asked: what comes back now returns from where it went.
    pub fn undoing(&mut self, now: Instant) {
        self.undoing = Some(now);
    }

    /// Arrivals off `shown`, the entries on screen, end at once; what
    /// comes back from a gesture still moves.
    pub fn arrived_on(&mut self, shown: &HashSet<Key>) {
        self.entering
            .retain(|key, e| !matches!(e, Entering::Arrive { .. }) || shown.contains(key));
    }

    /// Everything at its end at once: reduced motion.
    pub fn still(&mut self) {
        self.ghosts.clear();
        self.entering.clear();
    }

    /// The listing read again: what left it leaves, what came arrives,
    /// what came back while leaving turns back.
    pub fn read(&mut self, before: &Before<'_>, after: &Listing, now: Instant) {
        let keys = |listing: &Listing| -> HashSet<Key> {
            listing
                .entries
                .iter()
                .filter_map(|e| Key::of(listing, e.kind))
                .collect()
        };
        let had = keys(before.listing);
        let has = keys(after);
        let undo = self
            .undoing
            .is_some_and(|at| now.saturating_duration_since(at) < UNDOING);

        // What came.
        let mut returned = false;
        for entry in &after.entries {
            let Some(key) = Key::of(after, entry.kind) else {
                continue;
            };
            if had.contains(&key) {
                continue;
            }
            let glow = Tween::start(motion::GLOW, now);
            let entering = match self.ghosts.iter().position(|g| g.key == key) {
                Some(at) => {
                    let ghost = self.ghosts.remove(at);
                    let fold = ghost.is_fold();
                    let mut tween = ghost.tween;
                    tween.back(now);
                    returned = true;
                    Entering::Back { tween, fold, glow }
                }
                None if undo && self.left.contains(&key) => {
                    returned = true;
                    Entering::Return {
                        tween: Tween::start(motion::RETURN, now),
                        glow,
                    }
                }
                None => Entering::Arrive {
                    tween: Tween::start(motion::ARRIVE, now),
                    glow,
                },
            };
            self.left.remove(&key);
            self.entering.insert(key, entering);
        }
        if returned {
            self.undoing = None;
        }

        // What left: each on screen leaves from where it was; each before
        // the next one still listed.
        let mut next: Option<Key> = None;
        let mut anchors: HashMap<Key, Option<Key>> = HashMap::new();
        let mut leaving = Vec::new();
        for (key, days, on_screen) in before.order.iter().rev() {
            if has.contains(key) {
                next = Some(key.clone());
                continue;
            }
            anchors.insert(key.clone(), next.clone());
            if had.contains(key) {
                if self.left.len() >= LEFT {
                    self.left.clear();
                }
                self.left.insert(key.clone());
                self.entering.remove(key);
                if *on_screen {
                    leaving.push((key.clone(), *days));
                }
            }
        }
        for ghost in &mut self.ghosts {
            if let Some(anchor) = anchors.get(&ghost.key) {
                ghost.before = anchor.clone();
            }
        }
        for (key, days) in leaving {
            let Some(gone) = gone(before, &key) else {
                continue;
            };
            let length = match gone {
                Gone::Row { .. } => motion::LEAVE,
                Gone::Fold { .. } => motion::fold_length(),
            };
            self.ghosts.push(Ghost {
                before: anchors.get(&key).cloned().flatten(),
                key,
                days,
                gone,
                tween: Tween::start(length, now),
            });
        }
        // Ghosts before the same entry show in the order they were shown.
        let place: HashMap<&Key, usize> = before
            .order
            .iter()
            .enumerate()
            .map(|(at, (key, ..))| (key, at))
            .collect();
        self.ghosts
            .sort_by_key(|g| place.get(&g.key).copied().unwrap_or(usize::MAX));
    }

    /// Time went by: what is done is dropped. Whether the list's items
    /// change (a ghost gone).
    pub fn frame(&mut self, now: Instant) -> bool {
        let ghosts = self.ghosts.len();
        self.ghosts.retain(|g| g.tween.moving(now));
        self.entering.retain(|_, e| e.moving(now));
        self.ghosts.len() != ghosts
    }

    /// Something listed again while it left turns back.
    pub fn backs(&self) -> bool {
        self.entering
            .values()
            .any(|e| matches!(e, Entering::Back { .. }))
    }

    /// Some height moves at `now`: the list's heights are worked out
    /// again each frame.
    pub fn heights_move(&self, now: Instant) -> bool {
        !self.ghosts.is_empty() || self.entering.values().any(|e| e.opens(now))
    }

    /// A ghost's piece, at `now`.
    pub fn ghost(&self, ghost: usize, piece: Piece, now: Instant) -> Pose {
        self.ghosts.get(ghost).map_or(Pose::GONE, |g| {
            leaving_pose(g.is_fold(), piece, g.tween.at(now))
        })
    }

    /// How an entry listed shows at `now`, while it comes.
    pub fn entering(&self, key: &Key, piece: Piece, now: Instant) -> Option<Posed> {
        self.entering.get(key).map(|e| e.posed(piece, now))
    }
}

/// What `key` showed before it left: its row, read, or its fold.
fn gone(before: &Before<'_>, key: &Key) -> Option<Gone> {
    match key {
        Key::Conversation(id) => before.listing.entries.iter().find_map(|e| match e.kind {
            EntryKind::Conversation {
                id: c,
                newest,
                chips,
                ..
            } if c == *id => before.rows.get(&newest).map(|row| Gone::Row {
                row: Box::new(row.clone()),
                chips,
            }),
            _ => None,
        }),
        Key::Fold(source) => before
            .listing
            .folds
            .iter()
            .find(|f| &f.source == source)
            .map(|fold| Gone::Fold {
                fold: Box::new(fold.clone()),
                open: before.open_folds.contains(source),
            }),
    }
}
