//! The window for screen readers (window-reading.md, section 13; decision
//! 0001): our own AccessKit tree, built from the model by each part of the
//! window ([`Tree`]), handed to AT-SPI by `accesskit_unix` ([`Bridge`]);
//! the reader's subtrees grafted under their messages, their ids their
//! own. Nothing is built while no assistive technology listens.
//!
//! AT-SPI's adapter drops a table's row and column counts and a heading's
//! level (spike 3's two gaps; AccessKit's issues 843, 854 and 871): until
//! it carries them, the node's name says them ([`said_in_names`]).

#[cfg(target_os = "linux")]
mod bridge;
#[cfg(not(target_os = "linux"))]
mod elsewhere;
mod tree;

#[cfg(target_os = "linux")]
pub use bridge::Bridge;
#[cfg(not(target_os = "linux"))]
pub use elsewhere::Bridge;
pub use tree::{Act, Node, Rect, Role, Style, Tree};

use accesskit::TreeUpdate;
use owl_words::{Lang, a11y as words};

/// What comes back from AccessKit's thread.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum Event {
    /// An assistive technology started (`true`) or stopped listening: the
    /// window describes itself again, whole, or stops.
    Listening(bool),
    /// A screen reader asked `act` of the node of `key`.
    Asked { key: String, act: Act },
}

/// What a part of the window answers to a screen reader's click, by the
/// node's key: the message the same gesture gives.
#[derive(Debug)]
pub struct Acts<M> {
    pub on: Vec<(String, M)>,
}

impl<M> Default for Acts<M> {
    fn default() -> Self {
        Self { on: Vec::new() }
    }
}

impl<M> Acts<M> {
    /// `node`, clicked by a screen reader as by the pointer: `message`.
    pub fn click(&mut self, node: Node, message: M) -> Node {
        self.on.push((node.key.clone(), message));
        node.act(Act::Click)
    }

    /// The same, in the window's messages.
    pub fn map<N>(self, f: impl Fn(M) -> N) -> Acts<N> {
        Acts {
            on: self.on.into_iter().map(|(k, m)| (k, f(m))).collect(),
        }
    }

    pub fn extend(&mut self, other: Acts<M>) {
        self.on.extend(other.on);
    }
}

/// The reader's subtree with what AT-SPI drops said in the names: a
/// heading's level ("…, titre de niveau 2"), a table's rows and columns.
pub fn said_in_names(lang: Lang, subtree: &TreeUpdate) -> TreeUpdate {
    let mut said = subtree.clone();
    for (_, node) in &mut said.nodes {
        match node.role() {
            accesskit::Role::Heading => {
                let Some(level) = node.level() else { continue };
                let name = node.label().unwrap_or_default().to_owned();
                // AccessKit counts levels from 0.
                let level = words::level(lang, level + 1);
                node.set_label(join(&[&name, &level]));
            }
            accesskit::Role::Table => {
                let (Some(rows), Some(columns)) = (node.row_count(), node.column_count()) else {
                    continue;
                };
                let name = node.label().unwrap_or_default().to_owned();
                node.set_label(join(&[
                    &name,
                    words::TABLE.get(lang),
                    &words::rows(lang, rows as u64),
                    &words::columns(lang, columns as u64),
                ]));
            }
            _ => {}
        }
    }
    said
}

/// Words joined by commas, the empty ones left out: a node's name.
pub fn join(parts: &[&str]) -> String {
    parts
        .iter()
        .filter(|p| !p.is_empty())
        .copied()
        .collect::<Vec<_>>()
        .join(", ")
}

#[cfg(test)]
mod tests {
    use accesskit::{Node as KitNode, NodeId, Role as KitRole, TreeId, TreeInfo, Uuid};

    use super::*;

    #[test]
    fn the_level_and_the_counts_are_said_in_the_names() {
        let mut heading = KitNode::new(KitRole::Heading);
        heading.set_label("Calendrier");
        heading.set_level(1);
        let mut table = KitNode::new(KitRole::Table);
        table.set_row_count(2);
        table.set_column_count(1);
        let mut root = KitNode::new(KitRole::Document);
        root.set_children(vec![NodeId(2), NodeId(3)]);
        let subtree = TreeUpdate {
            nodes: vec![(NodeId(1), root), (NodeId(2), heading), (NodeId(3), table)],
            tree: Some(TreeInfo::new(NodeId(1))),
            tree_id: TreeId(Uuid::from_u64_pair(1, 1)),
            focus: NodeId(1),
        };
        let said = said_in_names(Lang::French, &subtree);
        let names: Vec<Option<&str>> = said.nodes.iter().map(|(_, n)| n.label()).collect();
        assert_eq!(
            names,
            [
                None,
                Some("Calendrier, titre de niveau 2"),
                Some("tableau, 2 lignes, 1 colonne")
            ]
        );
        // What AccessKit takes stays: AT-SPI may carry it one day.
        assert_eq!(said.nodes[1].1.level(), Some(1));
        assert_eq!(said.nodes[2].1.row_count(), Some(2));
    }
}
