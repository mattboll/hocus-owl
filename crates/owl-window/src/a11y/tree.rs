//! The window described for screen readers: nodes with a role, a name,
//! states and actions, built from the model (not from iced, which keeps no
//! tree), and their AccessKit tree. Read from Hocuspanda's `hocus-a11y`
//! (its `tree.rs`) and ported where it holds up; ours adds headings, list
//! boxes with positions, links, and the reader's subtrees grafted under
//! their messages.

use std::collections::HashSet;
use std::fmt::Write as _;

use accesskit::{
    Live, NodeId, TextDecoration, TextDecorationStyle, TextPosition, TextSelection, Toggled,
    TreeId, TreeInfo, TreeUpdate,
};

/// What a node is, in the words screen readers use (AT-SPI's roles).
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub enum Role {
    /// A modal sheet.
    Dialog,
    Button,
    /// A button that stays pressed or not ("Texte brut", "Pas pour les
    /// agents").
    ToggleButton,
    CheckBox,
    /// A setting on or off ("Proposer", an account's address).
    Switch,
    RadioButton,
    RadioGroup,
    TextField,
    PasswordField,
    Label,
    /// The reader's subject, the sheets' groups of keys.
    Heading,
    /// The list: its size, and its rows on screen with their positions.
    ListBox,
    /// A row of the list: a conversation, a fold, a fold's mail.
    Row,
    /// A part of the window (the sidebar, the reader), a message, a fold's
    /// mails, the reader's body (its subtree grafted in).
    Group,
    Toolbar,
    Link,
    /// Said as it comes or changes, politely: a banner, the status line.
    Status,
    /// A grid of cells by rows: the Plus tard chooser's month.
    Grid,
    /// A grid's row: a week.
    GridRow,
    /// A grid's cell: a day, selected when chosen.
    Cell,
    /// A drawing, named by what it shows: the empty inbox's.
    Image,
    /// A stretch of a text field's text in one format (spike 13): its
    /// value, and its [`Style`].
    TextRun,
    /// A sheet's parts, one shown at a time: the settings'.
    TabList,
    /// One of them, selected when shown.
    Tab,
    /// What the part shown holds.
    TabPanel,
}

/// A text run's format, as AT-SPI's text attributes say it.
#[derive(Debug, Clone, Copy, Default, PartialEq)]
pub struct Style {
    pub bold: bool,
    pub italic: bool,
    pub underline: bool,
    /// Its colour (a link's, a palette's), as drawn.
    pub colour: Option<[u8; 3]>,
}

impl Role {
    fn kit(self) -> accesskit::Role {
        use accesskit::Role as R;
        match self {
            Self::Dialog => R::Dialog,
            // A button with a toggled state is AT-SPI's toggle button.
            Self::Button | Self::ToggleButton => R::Button,
            Self::CheckBox => R::CheckBox,
            Self::Switch => R::Switch,
            Self::RadioButton => R::RadioButton,
            Self::RadioGroup => R::RadioGroup,
            Self::TextField => R::TextInput,
            Self::PasswordField => R::PasswordInput,
            Self::Label => R::Label,
            Self::Heading => R::Heading,
            Self::ListBox => R::ListBox,
            Self::Row => R::ListBoxOption,
            Self::Group => R::Group,
            Self::Toolbar => R::Toolbar,
            Self::Link => R::Link,
            Self::Status => R::Status,
            Self::Grid => R::Grid,
            Self::GridRow => R::Row,
            Self::Cell => R::GridCell,
            Self::Image => R::Image,
            Self::TextRun => R::TextRun,
            Self::TabList => R::TabList,
            Self::Tab => R::Tab,
            Self::TabPanel => R::TabPanel,
        }
    }

    /// Its name in the description's text ([`Tree::dump`]).
    pub fn word(self) -> &'static str {
        match self {
            Self::Dialog => "dialog",
            Self::Button => "button",
            Self::ToggleButton => "toggle button",
            Self::CheckBox => "check box",
            Self::Switch => "switch",
            Self::RadioButton => "radio button",
            Self::RadioGroup => "radio group",
            Self::TextField => "text",
            Self::PasswordField => "password text",
            Self::Label => "label",
            Self::Heading => "heading",
            Self::ListBox => "list box",
            Self::Row => "list item",
            Self::Group => "group",
            Self::Toolbar => "tool bar",
            Self::Link => "link",
            Self::Status => "status",
            Self::Grid => "table",
            Self::GridRow => "table row",
            Self::Cell => "table cell",
            Self::Image => "image",
            Self::TextRun => "text run",
            Self::TabList => "page tab list",
            Self::Tab => "page tab",
            // AT-SPI has no panel of a tab: accesskit says a scroll pane.
            Self::TabPanel => "scroll pane",
        }
    }
}

/// What a screen reader can do on a node.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub enum Act {
    /// Its default action: what a click does.
    Click,
    Focus,
}

impl Act {
    fn kit(self) -> accesskit::Action {
        match self {
            Self::Click => accesskit::Action::Click,
            Self::Focus => accesskit::Action::Focus,
        }
    }

    pub(crate) fn of(action: accesskit::Action) -> Option<Self> {
        match action {
            accesskit::Action::Click => Some(Self::Click),
            accesskit::Action::Focus => Some(Self::Focus),
            _ => None,
        }
    }

    fn word(self) -> &'static str {
        match self {
            Self::Click => "click",
            Self::Focus => "focus",
        }
    }
}

/// A rectangle in the window's logical pixels.
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct Rect {
    pub x: f32,
    pub y: f32,
    pub width: f32,
    pub height: f32,
}

impl Rect {
    pub fn new(x: f32, y: f32, width: f32, height: f32) -> Self {
        Self {
            x,
            y,
            width,
            height,
        }
    }

    fn kit(self) -> accesskit::Rect {
        accesskit::Rect {
            x0: f64::from(self.x),
            y0: f64::from(self.y),
            x1: f64::from(self.x + self.width),
            y1: f64::from(self.y + self.height),
        }
    }
}

/// One thing shown: a room, a row, a message, a button.
#[derive(Debug, Clone, PartialEq)]
pub struct Node {
    /// Unique in the window, and the same from one description to the
    /// next: what a screen reader's action comes back by.
    pub key: String,
    pub role: Role,
    /// The words drawn, whole.
    pub name: String,
    pub description: Option<String>,
    /// What a field holds.
    pub value: Option<String>,
    /// Checked, ticked or pressed; `None` when it cannot be.
    pub checked: Option<bool>,
    pub selected: Option<bool>,
    /// A fold's mails show.
    pub expanded: Option<bool>,
    pub disabled: bool,
    /// Its place among its kind, from 1, and their number: "3 sur 48 213".
    pub set: Option<(usize, usize)>,
    /// A heading's level, from 1.
    pub level: Option<usize>,
    /// A link's real target.
    pub url: Option<String>,
    pub bounds: Option<Rect>,
    pub acts: Vec<Act>,
    /// Said as it comes or changes, politely.
    pub polite: bool,
    /// Where another tree comes in, whole: a mail's body, from the reader
    /// process, its ids its own. Such a node has no children of ours.
    pub graft: Option<TreeId>,
    /// A text run's format.
    pub style: Option<Style>,
    /// A text field's caret: its run (a child, by its place) and the
    /// character in it.
    pub caret: Option<(usize, usize)>,
    pub children: Vec<Node>,
}

impl Node {
    pub fn new(key: impl Into<String>, role: Role, name: impl Into<String>) -> Self {
        Self {
            key: key.into(),
            role,
            name: name.into(),
            description: None,
            value: None,
            checked: None,
            selected: None,
            expanded: None,
            disabled: false,
            set: None,
            level: None,
            url: None,
            bounds: None,
            acts: Vec::new(),
            polite: false,
            graft: None,
            style: None,
            caret: None,
            children: Vec::new(),
        }
    }

    /// A text run: `value`, in `style`.
    pub fn run(key: impl Into<String>, value: impl Into<String>, style: Style) -> Self {
        Self {
            style: Some(style),
            ..Self::new(key, Role::TextRun, "").value(value)
        }
    }

    /// A text field's caret, in its `run`th child, at its `character`th
    /// character.
    pub fn caret(mut self, run: usize, character: usize) -> Self {
        self.caret = Some((run, character));
        self
    }

    pub fn describe(mut self, description: impl Into<String>) -> Self {
        let description = description.into();
        self.description = (!description.is_empty()).then_some(description);
        self
    }

    /// The key that does the same, after its description: "raccourci : f"
    /// (daily-use.md, section 9).
    pub fn shortcut(mut self, lang: owl_words::Lang, key: &str) -> Self {
        let said = owl_words::a11y::shortcut(lang, key);
        self.description = Some(match self.description.take() {
            Some(before) => super::join(&[&before, &said]),
            None => said,
        });
        self
    }

    pub fn value(mut self, value: impl Into<String>) -> Self {
        self.value = Some(value.into());
        self
    }

    pub fn checked(mut self, checked: bool) -> Self {
        self.checked = Some(checked);
        self
    }

    pub fn selected(mut self, selected: bool) -> Self {
        self.selected = Some(selected);
        self
    }

    pub fn expanded(mut self, expanded: bool) -> Self {
        self.expanded = Some(expanded);
        self
    }

    pub fn disabled(mut self, disabled: bool) -> Self {
        self.disabled = disabled;
        self
    }

    /// `position` from 1, of `size`.
    pub fn set(mut self, position: usize, size: usize) -> Self {
        self.set = Some((position, size));
        self
    }

    /// `level` from 1, as HTML's `h1`.
    pub fn level(mut self, level: usize) -> Self {
        self.level = Some(level);
        self
    }

    pub fn url(mut self, url: impl Into<String>) -> Self {
        self.url = Some(url.into());
        self
    }

    pub fn bounds(mut self, bounds: Option<Rect>) -> Self {
        self.bounds = bounds;
        self
    }

    pub fn act(mut self, act: Act) -> Self {
        if !self.acts.contains(&act) {
            self.acts.push(act);
        }
        self
    }

    pub fn polite(mut self) -> Self {
        self.polite = true;
        self
    }

    pub fn graft(mut self, tree: TreeId) -> Self {
        self.graft = Some(tree);
        self
    }

    pub fn child(mut self, child: Node) -> Self {
        self.children.push(child);
        self
    }

    pub fn children(mut self, children: impl IntoIterator<Item = Node>) -> Self {
        self.children.extend(children);
        self
    }

    /// The node of `key` here or under it.
    pub fn find(&self, key: &str) -> Option<&Node> {
        if self.key == key {
            return Some(self);
        }
        self.children.iter().find_map(|c| c.find(key))
    }

    /// The size its children's places share, when they share one: the
    /// container's, which AccessKit's AT-SPI adapter reads them from.
    fn shared_size(&self) -> Option<usize> {
        let mut sizes = self
            .children
            .iter()
            .filter_map(|c| c.set.map(|(_, size)| size));
        let first = sizes.next()?;
        sizes.all(|size| size == first).then_some(first)
    }

    fn kit(&self, children: Vec<NodeId>) -> accesskit::Node {
        let mut node = accesskit::Node::new(self.role.kit());
        node.set_label(self.name.clone());
        // A label's name is its value, to AccessKit.
        if self.role == Role::Label && self.value.is_none() {
            node.set_value(self.name.clone());
        }
        if let Some(description) = &self.description {
            node.set_description(description.clone());
        }
        if let Some(value) = &self.value {
            node.set_value(value.clone());
        }
        match (self.role, self.checked) {
            (_, Some(checked)) => node.set_toggled(Toggled::from(checked)),
            (Role::ToggleButton, None) => node.set_toggled(Toggled::False),
            _ => {}
        }
        if let Some(selected) = self.selected {
            node.set_selected(selected);
        }
        if let Some(expanded) = self.expanded {
            node.set_expanded(expanded);
        }
        if self.disabled {
            node.set_disabled();
        }
        // AccessKit counts positions from 0; AT-SPI says them from 1.
        if let Some((position, size)) = self.set {
            node.set_position_in_set(position.saturating_sub(1));
            node.set_size_of_set(size);
        }
        if let Some(size) = self.shared_size() {
            node.set_size_of_set(size);
        }
        // From 0 too: an `h1` is level 0.
        if let Some(level) = self.level {
            node.set_level(level.saturating_sub(1));
        }
        if let Some(url) = &self.url {
            node.set_url(url.clone());
        }
        if let Some(bounds) = self.bounds {
            node.set_bounds(bounds.kit());
        }
        for act in &self.acts {
            node.add_action(act.kit());
        }
        if self.polite {
            node.set_live(Live::Polite);
        }
        if self.role == Role::Dialog {
            node.set_modal();
        }
        if self.role == Role::TextRun {
            let value = self.value.as_deref().unwrap_or_default();
            node.set_character_lengths(
                value
                    .chars()
                    .map(|c| u8::try_from(c.len_utf8()).unwrap_or(1))
                    .collect::<Vec<u8>>(),
            );
        }
        if let Some(style) = self.style {
            if style.bold {
                node.set_font_weight(700.0);
            }
            if style.italic {
                node.set_italic();
            }
            let colour = style.colour.map(|[red, green, blue]| accesskit::Color {
                red,
                green,
                blue,
                alpha: 255,
            });
            if let Some(colour) = colour {
                node.set_foreground_color(colour);
            }
            if style.underline {
                node.set_underline(TextDecoration {
                    style: TextDecorationStyle::Solid,
                    color: colour.unwrap_or(accesskit::Color {
                        red: 0,
                        green: 0,
                        blue: 0,
                        alpha: 255,
                    }),
                });
            }
        }
        if let Some(tree) = self.graft {
            node.set_tree_id(tree);
        } else {
            node.set_children(children);
        }
        node
    }

    fn dump(&self, depth: usize, out: &mut String) {
        let _ = write!(
            out,
            "{:indent$}{} \"{}\"",
            "",
            self.role.word(),
            self.name,
            indent = depth * 2
        );
        if let Some(level) = self.level {
            let _ = write!(out, " level {level}");
        }
        if let Some(value) = &self.value {
            let _ = write!(out, " = \"{value}\"");
        }
        if let Some(url) = &self.url {
            let _ = write!(out, " -> {url}");
        }
        if let Some(description) = &self.description {
            let _ = write!(out, " — \"{description}\"");
        }
        let mut states = Vec::new();
        match self.checked {
            Some(true) if self.role == Role::ToggleButton => states.push("pressed"),
            Some(true) => states.push("checked"),
            Some(false) if self.role == Role::ToggleButton => states.push("not pressed"),
            Some(false) => states.push("not checked"),
            None => {}
        }
        if self.selected == Some(true) {
            states.push("selected");
        }
        match self.expanded {
            Some(true) => states.push("expanded"),
            Some(false) => states.push("collapsed"),
            None => {}
        }
        if self.disabled {
            states.push("disabled");
        }
        if self.polite {
            states.push("polite");
        }
        if self.role == Role::Dialog {
            states.push("modal");
        }
        if !states.is_empty() {
            let _ = write!(out, " [{}]", states.join(", "));
        }
        if let Some((position, size)) = self.set {
            let _ = write!(out, " {position}/{size}");
        }
        if !self.acts.is_empty() {
            let acts: Vec<&str> = self.acts.iter().map(|a| a.word()).collect();
            let _ = write!(out, " <{}>", acts.join(", "));
        }
        if let Some(tree) = self.graft {
            let _ = write!(out, " graft {}", tree.0);
        }
        out.push('\n');
        for child in &self.children {
            child.dump(depth + 1, out);
        }
    }
}

/// The window, as screen readers get it: our nodes, and the reader's
/// subtrees their grafts name.
#[derive(Debug, Clone, PartialEq)]
pub struct Tree {
    pub name: String,
    pub nodes: Vec<Node>,
    /// The node holding the keyboard, by its key.
    pub focus: Option<String>,
    /// The window's size.
    pub size: Option<(f32, f32)>,
    /// Each graft's tree, as the reader process gave it.
    pub subtrees: Vec<TreeUpdate>,
}

impl Tree {
    pub fn new(name: impl Into<String>) -> Self {
        Self {
            name: name.into(),
            nodes: Vec::new(),
            focus: None,
            size: None,
            subtrees: Vec::new(),
        }
    }

    /// The node of `key`, wherever it is.
    pub fn find(&self, key: &str) -> Option<&Node> {
        self.nodes.iter().find_map(|n| n.find(key))
    }

    /// Every node, depth first.
    pub fn all(&self) -> Vec<&Node> {
        fn walk<'a>(node: &'a Node, out: &mut Vec<&'a Node>) {
            out.push(node);
            for child in &node.children {
                walk(child, out);
            }
        }
        let mut out = Vec::new();
        for node in &self.nodes {
            walk(node, &mut out);
        }
        out
    }

    /// Its own tree for AccessKit (not the subtrees: [`Tree::subtrees`]),
    /// every node with an id made from its key: a key that comes twice
    /// gets a second one, so that the tree is always one AccessKit takes.
    /// The focus goes to a graft only with `graft_focus`, once its
    /// subtree is there (AccessKit panics otherwise).
    pub fn update(&self, graft_focus: bool) -> TreeUpdate {
        let root = id_of("");
        let mut taken = HashSet::from([root]);
        let mut nodes = Vec::new();
        let mut focus = None;
        let children: Vec<NodeId> = self
            .nodes
            .iter()
            .map(|n| self.add(n, graft_focus, &mut taken, &mut nodes, &mut focus))
            .collect();
        let mut window = accesskit::Node::new(accesskit::Role::Window);
        window.set_label(self.name.clone());
        if let Some((width, height)) = self.size {
            window.set_bounds(Rect::new(0.0, 0.0, width, height).kit());
        }
        window.set_children(children);
        nodes.push((root, window));
        TreeUpdate {
            nodes,
            tree: Some(TreeInfo {
                root,
                toolkit_name: Some("hocus-owl".to_owned()),
                toolkit_version: Some(env!("CARGO_PKG_VERSION").to_owned()),
            }),
            tree_id: TreeId::ROOT,
            focus: focus.unwrap_or(root),
        }
    }

    fn add(
        &self,
        node: &Node,
        graft_focus: bool,
        taken: &mut HashSet<NodeId>,
        nodes: &mut Vec<(NodeId, accesskit::Node)>,
        focus: &mut Option<NodeId>,
    ) -> NodeId {
        let id = free_id(&node.key, taken);
        if self.focus.as_deref() == Some(node.key.as_str())
            && focus.is_none()
            && (node.graft.is_none() || graft_focus)
        {
            *focus = Some(id);
        }
        let mut children = Vec::new();
        if node.graft.is_none() {
            let mut before: Option<(&Node, usize)> = None;
            for child in &node.children {
                let child_id = self.add(child, graft_focus, taken, nodes, focus);
                let at = nodes.len() - 1;
                // The runs of one line are linked, or a screen reader takes
                // each run for a line (spike 13).
                if let Some((previous, p)) = before
                    && child.role == Role::TextRun
                    && previous.role == Role::TextRun
                    && !previous
                        .value
                        .as_deref()
                        .unwrap_or_default()
                        .ends_with('\n')
                {
                    let previous_id = nodes[p].0;
                    nodes[p].1.set_next_on_line(child_id);
                    nodes[at].1.set_previous_on_line(previous_id);
                }
                before = Some((child, at));
                children.push(child_id);
            }
        }
        let caret = node
            .caret
            .and_then(|(run, character)| Some((*children.get(run)?, character)));
        let mut kit = node.kit(children);
        if let Some((run, character_index)) = caret {
            let at = TextPosition {
                node: run,
                character_index,
            };
            kit.set_text_selection(TextSelection {
                anchor: at,
                focus: at,
            });
        }
        nodes.push((id, kit));
        id
    }

    /// The same without its polite nodes: a first tree says nothing on its
    /// own (see `Bridge::show`).
    pub(crate) fn quiet(&self) -> Self {
        fn quiet(nodes: &[Node]) -> Vec<Node> {
            nodes
                .iter()
                .filter(|n| !n.polite)
                .map(|n| Node {
                    children: quiet(&n.children),
                    ..n.clone()
                })
                .collect()
        }
        Self {
            nodes: quiet(&self.nodes),
            ..self.clone()
        }
    }

    /// The keys of its nodes by their AccessKit ids, as [`Tree::update`]
    /// gives them: what a screen reader's action names.
    pub(crate) fn keys(&self) -> Vec<(NodeId, String)> {
        let mut taken = HashSet::from([id_of("")]);
        let mut out = Vec::new();
        fn walk(node: &Node, taken: &mut HashSet<NodeId>, out: &mut Vec<(NodeId, String)>) {
            out.push((free_id(&node.key, taken), node.key.clone()));
            if node.graft.is_none() {
                for child in &node.children {
                    walk(child, taken, out);
                }
            }
        }
        for node in &self.nodes {
            walk(node, &mut taken, &mut out);
        }
        out
    }

    /// The tree as text, one node a line: role, name, level, value,
    /// target, states, place among its kind and actions; the focused node
    /// named. The subtrees by their roots.
    pub fn dump(&self) -> String {
        let mut out = format!("window \"{}\"", self.name);
        if let Some(focus) = &self.focus {
            let _ = write!(out, " focus={focus}");
        }
        out.push('\n');
        for node in &self.nodes {
            node.dump(1, &mut out);
        }
        for subtree in &self.subtrees {
            let _ = writeln!(
                out,
                "subtree {} ({} nodes)",
                subtree.tree_id.0,
                subtree.nodes.len()
            );
        }
        out
    }
}

/// An id of `key`'s, not taken yet.
fn free_id(key: &str, taken: &mut HashSet<NodeId>) -> NodeId {
    let mut id = id_of(key);
    let mut again = 1u32;
    while !taken.insert(id) {
        id = id_of(&format!("{key}#{again}"));
        again += 1;
    }
    id
}

/// A node's id, from its key: FNV-1a, never 0's.
fn id_of(key: &str) -> NodeId {
    let mut hash: u64 = 0xcbf2_9ce4_8422_2325;
    for byte in key.bytes() {
        hash ^= u64::from(byte);
        hash = hash.wrapping_mul(0x0000_0100_0000_01b3);
    }
    NodeId(hash.max(1))
}

#[cfg(test)]
mod tests {
    use super::*;

    fn tree() -> Tree {
        let mut tree = Tree::new("Hocus Owl, Travail");
        tree.nodes =
            vec![
                Node::new("list", Role::ListBox, "Boîte de réception, Travail").children([
                    Node::new("row:1", Role::Row, "Léa Vidal, Re: Lunch, non lu, 8:59")
                        .selected(true)
                        .set(3, 48_213)
                        .act(Act::Click),
                ]),
                Node::new("reader", Role::Group, "Lecture").children([
                    Node::new("subject", Role::Heading, "Re: Lunch").level(1),
                    Node::new("body:7", Role::Group, "Léa Vidal")
                        .graft(TreeId(accesskit::Uuid::from_u64_pair(1, 7)))
                        .child(Node::new("never", Role::Label, "never")),
                ]),
            ];
        tree.focus = Some("row:1".to_owned());
        tree
    }

    #[test]
    fn positions_and_levels_reach_accesskit_from_zero() {
        let update = tree().update(false);
        let row = update
            .nodes
            .iter()
            .find(|(_, n)| n.role() == accesskit::Role::ListBoxOption)
            .map(|(_, n)| n)
            .expect("the row");
        assert_eq!(row.position_in_set(), Some(2));
        assert_eq!(row.size_of_set(), Some(48_213));
        assert_eq!(row.is_selected(), Some(true));
        let heading = update
            .nodes
            .iter()
            .find(|(_, n)| n.role() == accesskit::Role::Heading)
            .map(|(_, n)| n)
            .expect("the heading");
        assert_eq!(heading.level(), Some(0));
        // The size on the list box too: AT-SPI's adapter reads it there.
        let list = update
            .nodes
            .iter()
            .find(|(_, n)| n.role() == accesskit::Role::ListBox)
            .map(|(_, n)| n)
            .expect("the list");
        assert_eq!(list.size_of_set(), Some(48_213));
    }

    fn graft_id(update: &TreeUpdate) -> Option<NodeId> {
        update
            .nodes
            .iter()
            .find(|(_, n)| n.tree_id().is_some())
            .map(|(id, _)| *id)
    }

    #[test]
    fn a_graft_holds_no_child_of_ours_and_the_focus_once_asked() {
        let mut t = tree();
        let update = t.update(false);
        let graft = update
            .nodes
            .iter()
            .find(|(_, n)| n.tree_id().is_some())
            .map(|(_, n)| n)
            .expect("the graft");
        assert!(graft.children().is_empty());
        assert!(!update.nodes.iter().any(|(_, n)| n.label() == Some("never")));
        assert_eq!(t.keys().len(), update.nodes.len() - 1);
        t.focus = Some("body:7".to_owned());
        let update = t.update(false);
        assert_eq!(Some(update.focus), update.tree.map(|i| i.root));
        let update = t.update(true);
        assert_eq!(Some(update.focus), graft_id(&update));
    }

    #[test]
    fn the_dump_says_roles_names_states_and_places() {
        let dump = tree().dump();
        assert!(
            dump.contains(
                "list item \"Léa Vidal, Re: Lunch, non lu, 8:59\" [selected] 3/48213 <click>"
            ),
            "{dump}"
        );
        assert!(dump.contains("heading \"Re: Lunch\" level 1"), "{dump}");
        assert!(dump.contains("focus=row:1"), "{dump}");
    }
}
