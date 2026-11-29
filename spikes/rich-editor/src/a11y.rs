//! What a screen reader can be given of the editor. iced 0.14 has no
//! accessibility tree (spike 3), so the window describes the editor itself
//! with AccessKit: a multi-line text input whose children are text runs,
//! one per stretch of a line with the same marks, each carrying them
//! (weight, italic, underline, colour) — what `accesskit_unix` turns into
//! AT-SPI text attributes.
use std::sync::{Arc, Mutex};

use accesskit::{
    ActionHandler, ActionRequest, ActivationHandler, Color, DeactivationHandler, Node, NodeId, Role,
    TextDecoration, TextDecorationStyle, TextPosition, TextSelection, TreeId, TreeInfo, TreeUpdate,
};

use crate::hl::{LINK, PALETTE};
use crate::model::{Formats, Marks};

const WINDOW: NodeId = NodeId(1);
const EDITOR: NodeId = NodeId(2);

pub struct View {
    pub lines: Vec<String>,
    pub formats: Formats,
    /// Line and byte column of the caret.
    pub caret: (usize, usize),
}

fn kit_color(c: iced::Color) -> Color {
    let [r, g, b, a] = c.into_rgba8();
    Color { red: r, green: g, blue: b, alpha: a }
}

pub fn tree(v: &View) -> TreeUpdate {
    let mut nodes: Vec<(NodeId, Node)> = Vec::new();
    let mut runs = Vec::new();
    let mut caret = TextPosition { node: EDITOR, character_index: 0 };
    let mut next = 1000u64;
    for (i, text) in v.lines.iter().enumerate() {
        let fl = v.formats.lines.get(i);
        // Cut points: every run's edges.
        let mut cuts = vec![0, text.len()];
        if let Some(fl) = fl {
            for r in &fl.runs {
                cuts.push(r.range.start.min(text.len()));
                cuts.push(r.range.end.min(text.len()));
            }
        }
        cuts.sort();
        cuts.dedup();
        let pieces: Vec<(usize, usize)> = if text.is_empty() { vec![(0, 0)] } else { cuts.windows(2).map(|w| (w[0], w[1])).collect() };
        let last_piece = pieces.len() - 1;
        // Runs of one line are linked, or a reader takes each run for a line.
        let mut prev: Option<usize> = None;
        for (k, (a, b)) in pieces.into_iter().enumerate() {
            let marks = fl
                .and_then(|fl| fl.runs.iter().find(|r| r.range.start <= a && b <= r.range.end && a < b))
                .map(|r| r.marks)
                .unwrap_or_default();
            let mut value = text[a..b].to_string();
            if k == last_piece && i + 1 < v.lines.len() {
                value.push('\n');
            }
            let id = NodeId(next);
            next += 1;
            let lens: Vec<u8> = value.chars().map(|c| c.len_utf8() as u8).collect();
            if v.caret.0 == i && a <= v.caret.1 && (v.caret.1 < b || (k == last_piece && v.caret.1 <= b)) {
                let idx = text[a..v.caret.1.min(b)].chars().count();
                caret = TextPosition { node: id, character_index: idx };
            }
            let mut node = Node::new(Role::TextRun);
            node.set_value(value);
            node.set_character_lengths(lens);
            style(&mut node, &marks);
            if let Some(p) = prev {
                node.set_previous_on_line(nodes[p].0);
                nodes[p].1.set_next_on_line(id);
            }
            prev = Some(nodes.len());
            runs.push(id);
            nodes.push((id, node));
        }
    }
    let mut editor = Node::new(Role::MultilineTextInput);
    editor.set_label("Message");
    editor.set_children(runs);
    editor.set_text_selection(TextSelection { anchor: caret, focus: caret });
    let mut window = Node::new(Role::Window);
    window.set_label("hocus-owl spike 104");
    window.set_children(vec![EDITOR]);
    nodes.push((EDITOR, editor));
    nodes.push((WINDOW, window));
    TreeUpdate { nodes, tree: Some(TreeInfo::new(WINDOW)), tree_id: TreeId::ROOT, focus: EDITOR }
}

fn style(node: &mut Node, m: &Marks) {
    if m.bold {
        node.set_font_weight(700.0);
    }
    if m.italic {
        node.set_italic();
    }
    let color = if m.link { Some(LINK) } else { m.color.map(|i| PALETTE[i as usize]) };
    if let Some(c) = color {
        node.set_foreground_color(kit_color(c));
    }
    if m.underline || m.link {
        node.set_underline(TextDecoration {
            style: TextDecorationStyle::Solid,
            color: kit_color(color.unwrap_or(iced::Color::BLACK)),
        });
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

pub struct Bridge {
    adapter: accesskit_unix::Adapter,
    shared: Shared,
}

impl Bridge {
    pub fn new(view: View) -> Self {
        let shared: Shared = Arc::new(Mutex::new((view, false)));
        let mut adapter = accesskit_unix::Adapter::new(Activate(shared.clone()), Act, Deactivate(shared.clone()));
        adapter.update_window_focus_state(true);
        Self { adapter, shared }
    }

    /// Returns how long building the tree took, when something listens.
    pub fn show(&mut self, view: View) -> Option<std::time::Duration> {
        let mut g = self.shared.lock().unwrap();
        g.0 = view;
        if g.1 {
            let t0 = std::time::Instant::now();
            let t = tree(&g.0);
            let took = t0.elapsed();
            drop(g);
            self.adapter.update_if_active(|| t);
            Some(took)
        } else {
            None
        }
    }
}
