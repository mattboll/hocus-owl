//! The window on AT-SPI, through AccessKit's adapter (decision 0001,
//! spike 3), read from Hocuspanda's `hocus-a11y` (its `bridge.rs`). The
//! adapter runs on a thread of its own with its own D-Bus connection, on
//! the session's accessibility bus; it asks for a tree only once a screen
//! reader (or any assistive technology) is on, and until then the window
//! describes nothing. What a screen reader asks comes back as an
//! [`Event`].

use std::collections::{HashMap, HashSet};
use std::sync::{Arc, Mutex, PoisonError};

use accesskit::{
    ActionHandler, ActionRequest, ActivationHandler, DeactivationHandler, NodeId, TreeId,
    TreeUpdate,
};

use super::tree::{Act, Tree};

/// What comes back from AccessKit's thread.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum Event {
    /// An assistive technology started (`true`) or stopped listening: the
    /// window describes itself again, whole, or stops.
    Listening(bool),
    /// A screen reader asked `act` of the node of `key`.
    Asked { key: String, act: Act },
}

type Tell = Arc<dyn Fn(Event) + Send + Sync>;

/// The ids of the window's nodes, for their actions.
type Keys = Arc<Mutex<HashMap<NodeId, String>>>;

/// The window's adapter, and what it last handed over.
pub struct Bridge {
    adapter: accesskit_unix::Adapter,
    keys: Keys,
    last: Option<Tree>,
    /// Its first tree went over: what comes now is an update, whose new
    /// polite nodes are said (those of a first tree are not).
    primed: bool,
    /// The subtrees AccessKit holds now, as they were handed over.
    sent: HashMap<TreeId, TreeUpdate>,
    active: bool,
}

impl std::fmt::Debug for Bridge {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_struct("Bridge")
            .field("primed", &self.primed)
            .field("subtrees", &self.sent.len())
            .finish_non_exhaustive()
    }
}

impl Bridge {
    /// `tell` is called on AccessKit's thread: it should only send the
    /// event on to the window's loop.
    pub fn new(tell: impl Fn(Event) + Send + Sync + 'static) -> Self {
        let tell: Tell = Arc::new(tell);
        let keys = Keys::default();
        let adapter = accesskit_unix::Adapter::new(
            Activation { tell: tell.clone() },
            Actions {
                tell: tell.clone(),
                keys: keys.clone(),
            },
            Deactivation { tell },
        );
        Self {
            adapter,
            keys,
            last: None,
            primed: false,
            sent: HashMap::new(),
            active: false,
        }
    }

    /// Hands `tree` over when it changed: our nodes first, then each
    /// subtree whose graft is new or whose content changed, then the
    /// focus, when it is inside a subtree. AccessKit refuses (panics on)
    /// a subtree without its graft, a graft focused without its subtree,
    /// and a first subtree without its tree's information: the order here
    /// keeps to that.
    pub fn show(&mut self, tree: Tree) {
        if self.last.as_ref() == Some(&tree) {
            return;
        }
        {
            let mut keys = self.keys.lock().unwrap_or_else(PoisonError::into_inner);
            keys.clear();
            keys.extend(tree.keys());
        }
        // A first tree says nothing on its own: it goes without its polite
        // nodes, which come in an update at once.
        let first = (!self.primed).then(|| tree.quiet());
        let mut applied = false;
        self.adapter.update_if_active(|| {
            applied = true;
            first.as_ref().unwrap_or(&tree).update(false)
        });
        if !applied {
            // Nothing listens: nothing is held.
            self.last = None;
            self.sent.clear();
            return;
        }
        if first.is_some() {
            self.primed = true;
            self.adapter.update_if_active(|| tree.update(false));
        }
        let grafts: HashSet<TreeId> = tree.all().iter().filter_map(|n| n.graft).collect();
        // Those whose graft went are gone with it.
        self.sent.retain(|id, _| grafts.contains(id));
        for subtree in &tree.subtrees {
            let id = subtree.tree_id;
            if !grafts.contains(&id) || subtree.tree.is_none() {
                continue;
            }
            if self.sent.get(&id) == Some(subtree) {
                continue;
            }
            self.adapter.update_if_active(|| subtree.clone());
            self.sent.insert(id, subtree.clone());
        }
        let in_subtree = tree
            .focus
            .as_deref()
            .and_then(|key| tree.find(key))
            .and_then(|n| n.graft)
            .is_some_and(|id| self.sent.contains_key(&id));
        if in_subtree {
            self.adapter.update_if_active(|| tree.update(true));
        }
        tracing::trace!(tree = %tree.dump(), "the accessibility tree");
        self.last = Some(tree);
    }

    /// The window has the keyboard, or lost it.
    pub fn focused(&mut self, active: bool) {
        if self.active != active {
            self.adapter.update_window_focus_state(active);
            self.active = active;
        }
    }

    /// What was handed over is forgotten: the next [`Self::show`] hands
    /// the tree over whole (an assistive technology started).
    pub fn forget(&mut self) {
        self.last = None;
        self.primed = false;
        self.sent.clear();
    }
}

struct Activation {
    tell: Tell,
}

impl ActivationHandler for Activation {
    /// The tree comes from the window's loop, as soon as it hears.
    fn request_initial_tree(&mut self) -> Option<TreeUpdate> {
        tracing::info!("an assistive technology listens: the window describes itself");
        (self.tell)(Event::Listening(true));
        None
    }
}

struct Deactivation {
    tell: Tell,
}

impl DeactivationHandler for Deactivation {
    fn deactivate_accessibility(&mut self) {
        tracing::info!("no assistive technology listens any more");
        (self.tell)(Event::Listening(false));
    }
}

struct Actions {
    tell: Tell,
    keys: Keys,
}

impl ActionHandler for Actions {
    fn do_action(&mut self, request: ActionRequest) {
        // The reader's subtrees are drawn, not ours to act on: their links
        // open from the window's own keys.
        if request.target_tree != TreeId::ROOT {
            return;
        }
        let Some(act) = Act::of(request.action) else {
            return;
        };
        let key = self
            .keys
            .lock()
            .unwrap_or_else(PoisonError::into_inner)
            .get(&request.target_node)
            .cloned();
        if let Some(key) = key {
            (self.tell)(Event::Asked { key, act });
        }
    }
}
