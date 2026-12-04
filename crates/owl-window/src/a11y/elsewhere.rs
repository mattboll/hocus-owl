//! No screen reader's adapter off Linux yet (`accesskit_macos` for
//! VoiceOver, docs/spikes/14-macos.md): no assistive technology ever
//! listens, and the window describes nothing.

use super::{Event, Tree};

pub struct Bridge;

impl std::fmt::Debug for Bridge {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_struct("Bridge").finish_non_exhaustive()
    }
}

impl Bridge {
    pub fn new(_tell: impl Fn(Event) + Send + Sync + 'static) -> Self {
        Bridge
    }

    pub fn show(&mut self, _tree: Tree) {}

    pub fn focused(&mut self, _active: bool) {}

    pub fn forget(&mut self) {}
}
