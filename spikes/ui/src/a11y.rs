//! Spike 3: the list and a reader described for screen readers. iced has
//! no accessibility tree, so we build one with AccessKit and hand it to
//! AT-SPI through `accesskit_unix`, the way Hocuspanda's `hocus-a11y` does
//! (its bridge.rs; nothing copied but the approach).

use std::sync::{Arc, Mutex};

use accesskit::{
    Action, ActionHandler, ActionRequest, ActivationHandler, DeactivationHandler, Node, NodeId,
    Rect, Role, TreeId, TreeInfo, TreeUpdate,
};

use crate::data::Conv;

const WINDOW: NodeId = NodeId(1);
const LIST: NodeId = NodeId(2);
const READER: NodeId = NodeId(3);
const H1: NodeId = NodeId(4);
const LINK: NodeId = NodeId(5);
const TABLE: NodeId = NodeId(6);
const IMAGE: NodeId = NodeId(7);
const PARA: NodeId = NodeId(8);
/// Rows of the table: 10, 11; cells: 20..24.
const ROW0: u64 = 10;
const CELL0: u64 = 20;
/// Conversation rows: 1000 + their index in the whole list.
const CONV0: u64 = 1000;

/// What the tree shows: the rows on screen, the selected one, where the
/// focus is.
#[derive(Clone, Default)]
pub struct View {
    /// (index in the list, its label, its top on screen)
    pub rows: Vec<(usize, String, f64)>,
    pub selected: usize,
    pub total: usize,
    pub focus_link: bool,
    pub row_height: f64,
    pub list_width: f64,
}

pub fn row_label(c: &Conv) -> String {
    if let Some(n) = c.fold {
        return format!("{}, {n} mails repliés", c.sender);
    }
    let mut s = format!("{}, {}", c.sender, c.subject);
    if c.unread {
        s.push_str(", non lu");
    }
    if c.important {
        s.push_str(", important");
    }
    s.push_str(&format!(", {}", c.time));
    s
}

fn tree(v: &View) -> TreeUpdate {
    let mut nodes = Vec::new();
    let mut window = Node::new(Role::Window);
    window.set_label("hocus-owl, spike 3");
    window.set_children(vec![LIST, READER]);
    nodes.push((WINDOW, window));

    let mut list = Node::new(Role::ListBox);
    list.set_label(format!("Boîte de réception, Travail, {} conversations", v.total));
    list.set_bounds(Rect { x0: 0.0, y0: 0.0, x1: v.list_width, y1: 1000.0 });
    let mut kids = Vec::new();
    for (i, label, top) in &v.rows {
        let id = NodeId(CONV0 + *i as u64);
        let mut row = Node::new(Role::ListBoxOption);
        row.set_label(label.as_str());
        row.set_selected(*i == v.selected);
        row.set_bounds(Rect { x0: 0.0, y0: *top, x1: v.list_width, y1: *top + v.row_height });
        row.add_action(Action::Focus);
        row.add_action(Action::Click);
        kids.push(id);
        nodes.push((id, row));
    }
    list.set_children(kids);
    nodes.push((LIST, list));

    // The reader: CONT-63's fixture, an h1, a link, a 2×2 table, an image.
    let mut reader = Node::new(Role::Document);
    reader.set_label("Re: Devis pour la refonte du portail client");
    reader.set_bounds(Rect { x0: v.list_width, y0: 0.0, x1: 1600.0, y1: 1000.0 });
    reader.set_children(vec![H1, PARA, LINK, TABLE, IMAGE]);
    nodes.push((READER, reader));
    let mut h1 = Node::new(Role::Heading);
    h1.set_level(1);
    h1.set_label("Re: Devis pour la refonte du portail client");
    nodes.push((H1, h1));
    let mut p = Node::new(Role::Paragraph);
    p.set_label("Merci pour la v2, elle nous convient sur le fond.");
    nodes.push((PARA, p));
    let mut link = Node::new(Role::Link);
    link.set_label("le devis signé");
    link.set_url("https://example.com/devis-v2.pdf");
    link.add_action(Action::Focus);
    link.add_action(Action::Click);
    nodes.push((LINK, link));
    let mut table = Node::new(Role::Table);
    table.set_label("Calendrier");
    table.set_row_count(2);
    table.set_column_count(2);
    table.set_children(vec![NodeId(ROW0), NodeId(ROW0 + 1)]);
    nodes.push((TABLE, table));
    let cells = [["Étape", "Date"], ["Maquettes", "15 décembre"]];
    for (r, line) in cells.iter().enumerate() {
        let mut row = Node::new(Role::Row);
        row.set_row_index(r);
        let mut ids = Vec::new();
        for (c, t) in line.iter().enumerate() {
            let id = NodeId(CELL0 + (r * 2 + c) as u64);
            let mut cell = Node::new(if r == 0 { Role::ColumnHeader } else { Role::Cell });
            cell.set_label(*t);
            cell.set_row_index(r);
            cell.set_column_index(c);
            ids.push(id);
            nodes.push((id, cell));
        }
        row.set_children(ids);
        nodes.push((NodeId(ROW0 + r as u64), row));
    }
    let mut img = Node::new(Role::Image);
    img.set_label("Plan des trois boutiques");
    nodes.push((IMAGE, img));

    let focus = if v.focus_link {
        LINK
    } else if v.rows.iter().any(|(i, _, _)| *i == v.selected) {
        NodeId(CONV0 + v.selected as u64)
    } else {
        LIST
    };
    TreeUpdate {
        nodes,
        tree: Some(TreeInfo::new(WINDOW)),
        tree_id: TreeId::ROOT,
        focus,
    }
}

type Shared = Arc<Mutex<(View, bool)>>;

struct Activate(Shared);
impl ActivationHandler for Activate {
    fn request_initial_tree(&mut self) -> Option<TreeUpdate> {
        let mut g = self.0.lock().unwrap();
        g.1 = true;
        eprintln!("a11y: an assistive technology asked for the tree");
        Some(tree(&g.0))
    }
}
struct Act;
impl ActionHandler for Act {
    fn do_action(&mut self, request: ActionRequest) {
        eprintln!("a11y: asked {:?} on {:?}", request.action, request.target_node);
    }
}
struct Deactivate(Shared);
impl DeactivationHandler for Deactivate {
    fn deactivate_accessibility(&mut self) {
        self.0.lock().unwrap().1 = false;
    }
}

/// The window's adapter: the tree is built only while something listens.
pub struct Bridge {
    adapter: accesskit_unix::Adapter,
    shared: Shared,
}

impl Bridge {
    pub fn new(view: View) -> Self {
        let shared: Shared = Arc::new(Mutex::new((view, false)));
        let mut adapter = accesskit_unix::Adapter::new(
            Activate(shared.clone()),
            Act,
            Deactivate(shared.clone()),
        );
        adapter.update_window_focus_state(true);
        Self { adapter, shared }
    }

    pub fn show(&mut self, view: View) {
        let mut g = self.shared.lock().unwrap();
        g.0 = view;
        if g.1 {
            let t = tree(&g.0);
            drop(g);
            self.adapter.update_if_active(|| t);
        }
    }
}
