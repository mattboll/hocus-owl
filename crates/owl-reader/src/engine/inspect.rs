//! What a laid-out page shows, read from its layout (CONT-18, CONT-63): the
//! text a person sees, the characters hidden from them (counted for
//! display only: the index keeps Sprint 3's visible text), the links they
//! see with their real targets, and the body's AccessKit subtree.
//!
//! Text is hidden when its box is never painted: under `display:none`,
//! `visibility:hidden`, an opacity near 0, a font size under a pixel, a
//! colour that does not stand out from its background, or outside every
//! box that clips it (the card included: off-screen positioning, a box of
//! no height with its overflow hidden).

use std::collections::{HashMap, HashSet};

use accesskit::{Node as A11yNode, NodeId as A11yId, Rect, Role, TreeId, TreeInfo, TreeUpdate};
use blitz_dom::util::ToColorColor;
use blitz_dom::{BaseDocument, BoundingRect, CopyStyleGetters as _, Node, NodeData};
use blitz_traits::node_id::NodeId;
use owl_sanitize::escape_text;

use super::fold::Folded;
use style::computed_values::overflow_x::T as Overflow;
use style::computed_values::visibility::T as Visibility;

/// Under this contrast ratio, text does not stand out (white on white is 1).
const MIN_CONTRAST: f32 = 1.2;
/// Under this opacity, nothing shows.
const MIN_OPACITY: f32 = 0.05;
/// A font size under this is not read.
const MIN_FONT_PX: f32 = 1.0;

/// Elements that hold no text a person reads.
const SKIPPED: [&str; 6] = ["head", "script", "style", "title", "template", "noscript"];
/// Elements kept in the plain view's HTML for html2text's layout.
const STRUCTURE: [&str; 21] = [
    "p",
    "div",
    "h1",
    "h2",
    "h3",
    "h4",
    "h5",
    "h6",
    "ul",
    "ol",
    "li",
    "table",
    "thead",
    "tbody",
    "tfoot",
    "tr",
    "td",
    "th",
    "blockquote",
    "pre",
    "hr",
];

/// Where links' numbers come from.
#[derive(Clone, Copy, PartialEq, Eq)]
pub enum Numbering {
    /// A mail's: the links a person sees, in the page's order.
    Seen,
    /// A page we generated: each anchor's `data-link`.
    Marked,
}

pub struct Inspection {
    pub hidden_chars: usize,
    /// Each link's visible text and target, by number.
    pub links: Vec<(String, String)>,
    /// Each link's anchors.
    pub anchors: Vec<Vec<NodeId>>,
    /// The anchor elements, to their link's number.
    pub link_of: HashMap<NodeId, usize>,
    pub tree: TreeUpdate,
    /// The visible content as HTML, a link's number after its text: what
    /// the plain view hands html2text.
    pub visible_html: String,
    /// The boxes whose lines hold visible text, in reading order: where a
    /// press beside the text finds the nearest.
    pub text_roots: Vec<NodeId>,
    /// The links before the fold's line, in the page's order.
    pub fold_after: usize,
    /// The elements whose own text is hidden: the find skips it
    /// (gmail-misses.md, section 3.3).
    pub hidden_in: HashSet<NodeId>,
}

#[derive(Clone, Copy)]
struct Ctx {
    /// Under `display:none`, or unstyled.
    gone: bool,
    opacity: f32,
    /// The intersection of the boxes that clip, in CSS pixels.
    clip: Option<Area>,
    /// The nearest opaque background, sRGB.
    background: [f32; 3],
}

#[derive(Clone, Copy, Debug)]
struct Area {
    x0: f64,
    y0: f64,
    x1: f64,
    y1: f64,
}

impl Area {
    fn of(r: &BoundingRect) -> Area {
        Area {
            x0: r.x,
            y0: r.y,
            x1: r.x + r.width,
            y1: r.y + r.height,
        }
    }
    fn meet(self, other: Area) -> Area {
        Area {
            x0: self.x0.max(other.x0),
            y0: self.y0.max(other.y0),
            x1: self.x1.min(other.x1),
            y1: self.y1.min(other.y1),
        }
    }
    fn is_empty(self) -> bool {
        self.x1 - self.x0 < 0.5 || self.y1 - self.y0 < 0.5
    }
}

struct Candidate {
    text: String,
    target: String,
    anchor: NodeId,
    mark: Option<usize>,
    a11y: usize,
}

struct Item {
    id: u64,
    role: Role,
    label: String,
    value: Option<String>,
    url: Option<String>,
    level: Option<usize>,
    bounds: Option<Rect>,
    children: Vec<usize>,
    /// Row and column indices, set on tables' rows and cells.
    row: Option<usize>,
    column: Option<usize>,
    rows: Option<usize>,
    columns: Option<usize>,
    expanded: Option<bool>,
}

struct Walker<'a> {
    doc: &'a BaseDocument,
    zoom: f64,
    numbering: Numbering,
    hidden: usize,
    candidates: Vec<Candidate>,
    open: Vec<usize>,
    items: Vec<Item>,
    html: String,
    text_roots: Vec<NodeId>,
    hidden_in: HashSet<NodeId>,
    fold: Option<&'a Folded>,
    fold_after: usize,
}

fn luminance(c: [f32; 3]) -> f32 {
    let lin = |v: f32| {
        if v <= 0.04045 {
            v / 12.92
        } else {
            ((v + 0.055) / 1.055).powf(2.4)
        }
    };
    0.2126 * lin(c[0]) + 0.7152 * lin(c[1]) + 0.0722 * lin(c[2])
}

fn contrast(a: [f32; 3], b: [f32; 3]) -> f32 {
    let (la, lb) = (luminance(a), luminance(b));
    (la.max(lb) + 0.05) / (la.min(lb) + 0.05)
}

fn collapse(text: &str) -> String {
    text.split_whitespace().collect::<Vec<_>>().join(" ")
}

fn join(into: &mut String, text: &str) {
    if text.is_empty() {
        return;
    }
    if !into.is_empty() && !into.ends_with(' ') {
        into.push(' ');
    }
    into.push_str(text);
}

/// The marker standing for link `n`'s number in the visible HTML until the
/// links are numbered.
fn marker(candidate: usize) -> String {
    format!("\u{E000}{candidate}\u{E001}")
}

impl Walker<'_> {
    fn rect(&self, r: &BoundingRect) -> Rect {
        Rect {
            x0: r.x * self.zoom,
            y0: r.y * self.zoom,
            x1: (r.x + r.width) * self.zoom,
            y1: (r.y + r.height) * self.zoom,
        }
    }

    fn push(&mut self, parent: usize, id: NodeId, role: Role, bounds: Option<Rect>) -> usize {
        let index = self.items.len();
        self.items.push(Item {
            id: id.as_u64() + 1,
            role,
            label: String::new(),
            value: None,
            url: None,
            level: None,
            bounds,
            children: Vec::new(),
            row: None,
            column: None,
            rows: None,
            columns: None,
            expanded: None,
        });
        self.items[parent].children.push(index);
        index
    }

    /// The boxes of an element's own text: its line fragments when it is
    /// an inline, else its box.
    fn boxes(&self, node: &Node) -> Vec<BoundingRect> {
        self.doc.node_client_rects(node.id)
    }

    fn walk(&mut self, id: NodeId, ctx: Ctx, parent: usize) -> String {
        let Some(node) = self.doc.get_node(id) else {
            return String::new();
        };
        match &node.data {
            NodeData::Text(text) => self.text(node, &text.content, ctx, parent),
            NodeData::Element(_) => self.element(node, ctx, parent),
            NodeData::Document(_) => self.children(node, ctx, parent),
            _ => String::new(),
        }
    }

    fn children(&mut self, node: &Node, ctx: Ctx, parent: usize) -> String {
        let mut text = String::new();
        for child in node.children.iter() {
            let t = self.walk(*child, ctx, parent);
            join(&mut text, &t);
        }
        text
    }

    fn text(&mut self, node: &Node, content: &str, ctx: Ctx, parent: usize) -> String {
        let text = collapse(content);
        if text.is_empty() {
            return String::new();
        }
        let element = node.parent.and_then(|p| self.doc.get_node(p));
        if ctx.gone || element.is_none_or(|e| self.hides_text(e, ctx)) {
            self.hidden += text.chars().count();
            self.hidden_in.extend(element.map(|e| e.id));
            return String::new();
        }
        let bounds = element
            .and_then(|e| self.doc.get_client_bounding_rect(e.id))
            .map(|r| self.rect(&r));
        // From the text itself: mixed with blocks, its lines are an
        // anonymous box's, not its element's.
        if let Some(root) = node.inline_root_ancestor()
            && !self.text_roots.contains(&root.id)
        {
            self.text_roots.push(root.id);
        }
        let run = self.push(parent, node.id, Role::TextRun, bounds);
        self.items[run].value = Some(text.clone());
        for open in &self.open {
            join(&mut self.candidates[*open].text, &text);
        }
        self.html.push_str(&escape_text(&text));
        self.html.push(' ');
        text
    }

    /// Whether `element`'s box is never seen: hidden, transparent, or
    /// outside what clips it.
    fn hides_box(&self, element: &Node, ctx: Ctx) -> bool {
        let Some(styles) = element.primary_styles() else {
            return true;
        };
        if matches!(
            styles.clone_visibility(),
            Visibility::Hidden | Visibility::Collapse
        ) || ctx.opacity < MIN_OPACITY
        {
            return true;
        }
        ctx.clip.is_some_and(|clip| {
            self.boxes(element)
                .iter()
                .all(|b| Area::of(b).meet(clip).is_empty())
        })
    }

    /// Whether `element` hides the text it holds directly: its box, or
    /// glyphs too small or the colour of their background.
    fn hides_text(&self, element: &Node, ctx: Ctx) -> bool {
        if self.hides_box(element, ctx) {
            return true;
        }
        let Some(styles) = element.primary_styles() else {
            return true;
        };
        if styles.get_font().font_size.computed_size().px() < MIN_FONT_PX {
            return true;
        }
        let color = styles.clone_color().as_color_color().components;
        color[3] * ctx.opacity < 0.1
            || contrast([color[0], color[1], color[2]], ctx.background) < MIN_CONTRAST
    }

    fn element(&mut self, node: &Node, mut ctx: Ctx, parent: usize) -> String {
        let Some(data) = node.element_data() else {
            return String::new();
        };
        let tag = data.name.local.to_string();
        if SKIPPED.contains(&tag.as_str()) {
            return String::new();
        }
        // The quoted history folded is not hidden text: the line says it
        // is there. The line is a button, named by its words.
        if let Some(fold) = self.fold {
            if node.id == fold.wrapper && !fold.open {
                return String::new();
            }
            if node.id == fold.line {
                let bounds = self
                    .doc
                    .get_client_bounding_rect(node.id)
                    .map(|r| self.rect(&r));
                let item = self.push(parent, node.id, Role::Button, bounds);
                self.items[item].label = fold.label.clone();
                self.items[item].expanded = Some(fold.open);
                self.fold_after = self.candidates.len();
                return String::new();
            }
        }
        match node.primary_styles() {
            None => ctx.gone = true,
            Some(styles) => {
                if styles.clone_display().is_none() {
                    ctx.gone = true;
                }
                ctx.opacity *= styles.get_effects().opacity;
                let current = styles.clone_color();
                let bg = styles
                    .get_background()
                    .background_color
                    .resolve_to_absolute(&current)
                    .as_color_color()
                    .components;
                if bg[3] >= 0.5 {
                    ctx.background = [bg[0], bg[1], bg[2]];
                }
                let clips = |o: Overflow| !matches!(o, Overflow::Visible);
                if !ctx.gone
                    && (clips(styles.clone_overflow_x()) || clips(styles.clone_overflow_y()))
                    && let Some(own) = self.doc.get_client_bounding_rect(node.id)
                {
                    let own = Area::of(&own);
                    ctx.clip = Some(ctx.clip.map_or(own, |c| c.meet(own)));
                }
            }
        }
        if ctx.gone {
            // Its text is counted, nothing else of it kept.
            let text = node.text_content();
            self.hidden += collapse(&text).chars().count();
            return String::new();
        }

        let bounds = self
            .doc
            .get_client_bounding_rect(node.id)
            .map(|r| self.rect(&r));
        let role = match tag.as_str() {
            "h1" | "h2" | "h3" | "h4" | "h5" | "h6" => Some(Role::Heading),
            "p" => Some(Role::Paragraph),
            "a" if data.attr(blitz_dom::local_name!("href")).is_some() => Some(Role::Link),
            "table" => Some(Role::Table),
            "tr" => Some(Role::Row),
            "td" => Some(Role::Cell),
            "th" => Some(Role::ColumnHeader),
            "ul" | "ol" => Some(Role::List),
            "li" => Some(Role::ListItem),
            "blockquote" => Some(Role::Blockquote),
            "img" => Some(Role::Image),
            _ => None,
        };

        if tag == "img" {
            let alt = collapse(data.attr(blitz_dom::local_name!("alt")).unwrap_or(""));
            if alt.is_empty() || self.hides_box(node, ctx) {
                return String::new();
            }
            let item = self.push(parent, node.id, Role::Image, bounds);
            self.items[item].label = alt.clone();
            for open in &self.open {
                if self.candidates[*open].text.is_empty() {
                    self.candidates[*open].text = alt.clone();
                }
            }
            self.html.push_str(&format!("[{}] ", escape_text(&alt)));
            // An image's text names it; it is not text the mail shows.
            return String::new();
        }
        if tag == "br" {
            self.html.push_str("<br>");
            return String::new();
        }

        let item = match role {
            Some(role) => self.push(parent, node.id, role, bounds),
            None => parent,
        };
        if role == Some(Role::Heading) {
            // AccessKit counts levels from 0: an `h1` is 0.
            self.items[item].level = tag[1..].parse::<usize>().ok().map(|l| l.saturating_sub(1));
        }
        // Headings as paragraphs: html2text would mark them with `#`.
        let structural =
            STRUCTURE
                .contains(&tag.as_str())
                .then_some(if role == Some(Role::Heading) {
                    "p"
                } else {
                    tag.as_str()
                });
        if let Some(tag) = structural {
            self.html.push_str(&format!("<{tag}>"));
        }
        let candidate = if role == Some(Role::Link) {
            let target = data
                .attr(blitz_dom::local_name!("href"))
                .unwrap_or("")
                .trim()
                .to_owned();
            let mark = data
                .attrs()
                .iter()
                .find(|a| &*a.name.local == "data-link")
                .and_then(|a| a.value.parse().ok());
            self.items[item].url = Some(target.clone());
            self.candidates.push(Candidate {
                text: String::new(),
                target,
                anchor: node.id,
                mark,
                a11y: item,
            });
            self.open.push(self.candidates.len() - 1);
            Some(self.candidates.len() - 1)
        } else {
            None
        };

        let text = self.children(node, ctx, item);

        if let Some(candidate) = candidate {
            self.open.pop();
            if self.numbering == Numbering::Seen {
                self.html.push_str(&marker(candidate));
            }
        }
        if let Some(tag) = structural {
            self.html.push_str(&format!("</{tag}>"));
        }
        // Named by their text, as spike 3's tree was for Orca; a table or a
        // list is named by its rows and items instead.
        if item != parent
            && matches!(
                role,
                Some(
                    Role::Heading
                        | Role::Paragraph
                        | Role::Cell
                        | Role::ColumnHeader
                        | Role::ListItem
                )
            )
        {
            self.items[item].label = text.clone();
        }
        text
    }

    /// Numbers the links, fills tables' counts, and builds the tree.
    fn finish(mut self, root: usize, tree_id: TreeId) -> Inspection {
        let mut links: Vec<(String, String)> = Vec::new();
        let mut anchors: Vec<Vec<NodeId>> = Vec::new();
        let mut link_of = HashMap::new();
        let mut numbers: HashMap<usize, usize> = HashMap::new();
        for (i, c) in self.candidates.iter().enumerate() {
            let number = match self.numbering {
                Numbering::Seen if !c.text.is_empty() => {
                    links.push((c.text.clone(), c.target.clone()));
                    anchors.push(Vec::new());
                    Some(links.len() - 1)
                }
                Numbering::Marked => c.mark.filter(|_| !c.text.is_empty()).inspect(|&n| {
                    while links.len() <= n {
                        links.push((String::new(), String::new()));
                        anchors.push(Vec::new());
                    }
                    links[n] = (c.text.clone(), c.target.clone());
                }),
                Numbering::Seen => None,
            };
            if let Some(n) = number {
                anchors[n].push(c.anchor);
                link_of.insert(c.anchor, n);
                numbers.insert(i, n);
                self.items[c.a11y].label = c.text.clone();
            } else {
                // A link hidden whole is not one: its node stays as text.
                self.items[c.a11y].role = Role::GenericContainer;
                self.items[c.a11y].url = None;
            }
        }
        let mut html = String::with_capacity(self.html.len());
        let mut rest = self.html.as_str();
        while let Some(start) = rest.find('\u{E000}') {
            html.push_str(&rest[..start]);
            let after = &rest[start + '\u{E000}'.len_utf8()..];
            let Some(end) = after.find('\u{E001}') else {
                break;
            };
            if let Some(n) = after[..end].parse().ok().and_then(|c| numbers.get(&c)) {
                html.push_str(&format!(" [{}]", n + 1));
            }
            rest = &after[end + '\u{E001}'.len_utf8()..];
        }
        html.push_str(rest);

        self.count_tables();
        let nodes = self
            .items
            .iter()
            .map(|item| {
                let mut node = A11yNode::new(item.role);
                if !item.label.is_empty() {
                    node.set_label(item.label.as_str());
                }
                if let Some(value) = &item.value {
                    node.set_value(value.as_str());
                }
                if let Some(url) = &item.url {
                    node.set_url(url.as_str());
                }
                if let Some(level) = item.level {
                    node.set_level(level);
                }
                if let Some(bounds) = item.bounds {
                    node.set_bounds(bounds);
                }
                if let Some(expanded) = item.expanded {
                    node.set_expanded(expanded);
                }
                if let Some(rows) = item.rows {
                    node.set_row_count(rows);
                }
                if let Some(columns) = item.columns {
                    node.set_column_count(columns);
                }
                if let Some(row) = item.row {
                    node.set_row_index(row);
                }
                if let Some(column) = item.column {
                    node.set_column_index(column);
                }
                node.set_children(
                    item.children
                        .iter()
                        .map(|c| A11yId(self.items[*c].id))
                        .collect::<Vec<_>>(),
                );
                (A11yId(item.id), node)
            })
            .collect();
        Inspection {
            hidden_chars: self.hidden,
            links,
            anchors,
            link_of,
            tree: TreeUpdate {
                tree_id,
                nodes,
                tree: Some(TreeInfo::new(A11yId(self.items[root].id))),
                focus: A11yId(self.items[root].id),
            },
            visible_html: html,
            text_roots: self.text_roots,
            hidden_in: self.hidden_in,
            fold_after: self.fold_after,
        }
    }

    /// Each table's rows and columns (CONT-63), rows and cells numbered.
    fn count_tables(&mut self) {
        for t in 0..self.items.len() {
            if self.items[t].role != Role::Table {
                continue;
            }
            let rows = self.rows_of(t);
            let mut columns = 0;
            for (r, row) in rows.iter().enumerate() {
                self.items[*row].row = Some(r);
                let cells: Vec<usize> = self.items[*row]
                    .children
                    .iter()
                    .copied()
                    .filter(|c| matches!(self.items[*c].role, Role::Cell | Role::ColumnHeader))
                    .collect();
                for (c, cell) in cells.iter().enumerate() {
                    self.items[*cell].row = Some(r);
                    self.items[*cell].column = Some(c);
                }
                columns = columns.max(cells.len());
            }
            self.items[t].rows = Some(rows.len());
            self.items[t].columns = Some(columns);
        }
    }

    /// A table's rows, not those of the tables inside it.
    fn rows_of(&self, item: usize) -> Vec<usize> {
        let mut rows = Vec::new();
        for c in &self.items[item].children {
            match self.items[*c].role {
                Role::Row => rows.push(*c),
                Role::Table => {}
                _ => rows.extend(self.rows_of(*c)),
            }
        }
        rows
    }
}

/// Reads a laid-out page. `zoom` turns CSS pixels into the window's;
/// `tree_id` names this mail's subtree.
pub fn inspect(
    doc: &BaseDocument,
    numbering: Numbering,
    zoom: f32,
    tree_id: TreeId,
    fold: Option<&Folded>,
) -> Inspection {
    let mut walker = Walker {
        doc,
        zoom: f64::from(zoom),
        numbering,
        hidden: 0,
        candidates: Vec::new(),
        open: Vec::new(),
        items: Vec::new(),
        html: String::new(),
        text_roots: Vec::new(),
        hidden_in: HashSet::new(),
        fold,
        fold_after: 0,
    };
    let root_node = doc.root_node();
    walker.items.push(Item {
        id: 0,
        role: Role::Document,
        label: String::new(),
        value: None,
        url: None,
        level: None,
        bounds: doc
            .try_root_element()
            .and_then(|e| doc.get_client_bounding_rect(e.id))
            .map(|r| walker.rect(&r)),
        children: Vec::new(),
        row: None,
        column: None,
        rows: None,
        columns: None,
        expanded: None,
    });
    let ctx = Ctx {
        gone: false,
        opacity: 1.0,
        clip: None,
        background: [1.0, 1.0, 1.0],
    };
    walker.children(root_node, ctx, 0);
    walker.finish(0, tree_id)
}
