//! What a person sees of an HTML mail, and what is hidden from them
//! (CONT-18, decision 0005): the index and agents get only the visible
//! text; the hidden text is kept apart, and counted.
//!
//! Spike 11's method (`spikes/mcp/src/visible.rs`), reread and ported: its
//! six ways of hiding hold, as does keeping hidden text out of the visible
//! field. Extended here: declarations come from inline styles and from
//! `<style>` rules (simplecss's selectors: tag, class, id and their
//! combinations), properties are inherited as CSS inherits them (a child
//! can undo a parent's `font-size:0` or `color`, never its
//! `display:none`), and what is left is turned to text by html2text. The
//! renderer's layout replaces this in Sprint 5 (`VISIBLE_VERSION`).

use std::rc::Rc;

use html5ever::tendril::TendrilSink;
use html5ever::{ParseOpts, parse_document, serialize};
use markup5ever_rcdom::{Handle, NodeData, RcDom, SerializableHandle};
use simplecss::{AttributeOperator, Declaration, DeclarationTokenizer, PseudoClass, StyleSheet};

/// Deeper than this, the text is our own walk's, not html2text's, whose
/// rendering recurses.
const MAX_DEPTH: usize = 200;
/// html2text's width: wide, so that sentences stay whole.
const WIDTH: usize = 400;

/// Dropped whole, neither visible nor hidden text.
const DROPPED: [&str; 7] = [
    "head", "script", "style", "template", "title", "noscript", "object",
];
const BLOCKS: [&str; 16] = [
    "p",
    "div",
    "br",
    "tr",
    "li",
    "h1",
    "h2",
    "h3",
    "h4",
    "h5",
    "h6",
    "table",
    "section",
    "blockquote",
    "article",
    "td",
];

/// An HTML part's text, as a reader sees it and as it hides.
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct Visible {
    pub visible: String,
    pub hidden: String,
    /// The links a reader sees, as written: each anchor's visible text and
    /// its `href`. A link hidden whole is not one of them.
    pub links: Vec<(String, String)>,
}

/// The visible and the hidden text of an HTML document.
pub fn visible_text(html: &str) -> Visible {
    let dom = parse_document(RcDom::default(), ParseOpts::default()).one(html);
    let css = style_sheets(&dom.document);
    let mut sheet = StyleSheet::new();
    for text in &css {
        sheet.parse_more(text);
    }
    sheet.rules.retain(|rule| {
        rule.declarations
            .iter()
            .any(|d| PROPERTIES.contains(&d.name.to_ascii_lowercase().as_str()))
    });
    let walked = walk(&dom.document, &sheet);
    for node in &walked.removed {
        detach(node);
    }
    let links = links(&dom.document);
    let visible = if walked.depth <= MAX_DEPTH {
        render(&dom.document).unwrap_or(walked.visible)
    } else {
        walked.visible
    };
    Visible {
        visible: tidy(&visible),
        hidden: tidy(&walked.hidden),
        links,
    }
}

/// Each `<a href>` left once hidden text is gone, with its text, in
/// document order.
fn links(document: &Handle) -> Vec<(String, String)> {
    let mut out = Vec::new();
    let mut stack = vec![document.clone()];
    while let Some(node) = stack.pop() {
        if !matches!(node.data, NodeData::Element { .. } | NodeData::Document) {
            continue;
        }
        if name_of(&node).as_deref() == Some("a")
            && let Some(href) = attribute(&node, "href")
        {
            let mut text = String::new();
            text_of(&node, &mut text);
            let text = text.split_whitespace().collect::<Vec<_>>().join(" ");
            out.push((text, href.trim().to_owned()));
            continue;
        }
        stack.extend(node.children.borrow().iter().rev().cloned());
    }
    out
}

fn render(document: &Handle) -> Option<String> {
    let mut html = Vec::new();
    serialize(
        &mut html,
        &SerializableHandle::from(document.clone()),
        Default::default(),
    )
    .ok()?;
    html2text::config::plain_no_decorate()
        .raw_mode(true)
        .allow_width_overflow()
        .string_from_read(&html[..], WIDTH)
        .ok()
}

/// Lines trimmed, runs of spaces and of blank lines folded.
fn tidy(text: &str) -> String {
    let mut out = String::new();
    let mut blank = false;
    for line in text.lines() {
        let line = line.split_whitespace().collect::<Vec<_>>().join(" ");
        if line.is_empty() {
            blank = !out.is_empty();
            continue;
        }
        if !out.is_empty() {
            out.push_str(if blank { "\n\n" } else { "\n" });
        }
        blank = false;
        out.push_str(&line);
    }
    out
}

/// The text of every `<style>` element.
fn style_sheets(document: &Handle) -> Vec<String> {
    let mut out = Vec::new();
    let mut stack = vec![document.clone()];
    while let Some(node) = stack.pop() {
        if name_of(&node).as_deref() == Some("style") {
            let mut text = String::new();
            for child in node.children.borrow().iter() {
                if let NodeData::Text { contents } = &child.data {
                    text.push_str(&contents.borrow());
                }
            }
            out.push(text);
            continue;
        }
        stack.extend(node.children.borrow().iter().cloned());
    }
    out
}

/// The properties that can hide text.
const PROPERTIES: [&str; 15] = [
    "display",
    "visibility",
    "font-size",
    "opacity",
    "color",
    "background",
    "background-color",
    "max-height",
    "height",
    "overflow",
    "position",
    "left",
    "top",
    "text-indent",
    "clip",
];

/// What an element inherits that decides whether its text is seen.
#[derive(Debug, Clone)]
struct Seen {
    /// `display:none`, `opacity:0`, off screen or clipped: nothing under
    /// it shows, whatever it says.
    gone: bool,
    /// Inherited, and undone by `visibility:visible`.
    invisible: bool,
    /// Inherited, and undone by an absolute size.
    font_zero: bool,
    /// The text's colour and what it is painted on, normalised.
    color: Option<String>,
    background: String,
    depth: usize,
}

struct Walked {
    visible: String,
    hidden: String,
    /// Hidden text nodes and the elements that hide all they hold.
    removed: Vec<Handle>,
    depth: usize,
}

enum Visit {
    Enter(Handle, Seen),
    Leave(bool),
}

fn walk(document: &Handle, sheet: &StyleSheet<'_>) -> Walked {
    let mut out = Walked {
        visible: String::new(),
        hidden: String::new(),
        removed: Vec::new(),
        depth: 0,
    };
    let root = Seen {
        gone: false,
        invisible: false,
        font_zero: false,
        color: None,
        background: "#ffffff".to_owned(),
        depth: 0,
    };
    let mut stack = vec![Visit::Enter(document.clone(), root)];
    while let Some(visit) = stack.pop() {
        let (node, seen) = match visit {
            Visit::Leave(block) => {
                if block {
                    out.visible.push('\n');
                }
                continue;
            }
            Visit::Enter(node, seen) => (node, seen),
        };
        out.depth = out.depth.max(seen.depth);
        let seen = match &node.data {
            NodeData::Text { contents } => {
                let text = contents.borrow();
                let hidden = seen.gone
                    || seen.invisible
                    || seen.font_zero
                    || seen
                        .color
                        .as_deref()
                        .is_some_and(|c| c == "transparent" || c == seen.background);
                if hidden {
                    if !text.trim().is_empty() {
                        out.hidden.push_str(&text);
                        out.hidden.push(' ');
                    }
                    out.removed.push(node.clone());
                } else {
                    out.visible.push_str(&text);
                }
                continue;
            }
            NodeData::Element { .. } => {
                let name = name_of(&node).unwrap_or_default();
                if DROPPED.contains(&name.as_str()) {
                    out.removed.push(node.clone());
                    continue;
                }
                let seen = styled(&node, sheet, seen);
                if seen.gone {
                    // Its text is collected as hidden on the way down.
                    out.removed.push(node.clone());
                }
                stack.push(Visit::Leave(BLOCKS.contains(&name.as_str())));
                if seen.gone {
                    text_of(&node, &mut out.hidden);
                    continue;
                }
                seen
            }
            NodeData::Document => seen,
            _ => continue,
        };
        let children = node.children.borrow();
        for child in children.iter().rev() {
            let mut inner = seen.clone();
            inner.depth += 1;
            stack.push(Visit::Enter(child.clone(), inner));
        }
    }
    out
}

/// The text of a subtree, scripts and styles left out: all of it hidden
/// when nothing of it shows, all of it seen once the hidden is detached.
fn text_of(node: &Handle, out: &mut String) {
    let mut stack = vec![node.clone()];
    while let Some(node) = stack.pop() {
        match &node.data {
            NodeData::Text { contents } => {
                let text = contents.borrow();
                if !text.trim().is_empty() {
                    out.push_str(&text);
                    out.push(' ');
                }
            }
            NodeData::Element { .. } => {
                let name = name_of(&node).unwrap_or_default();
                if DROPPED.contains(&name.as_str()) {
                    continue;
                }
                if BLOCKS.contains(&name.as_str()) {
                    out.push('\n');
                }
                stack.extend(node.children.borrow().iter().rev().cloned());
            }
            _ => {}
        }
    }
}

/// What `node` inherits, with its own declarations applied: the style
/// sheets' (sorted by specificity), then its inline style, important ones
/// last.
fn styled(node: &Handle, sheet: &StyleSheet<'_>, mut seen: Seen) -> Seen {
    let element = El(node.clone());
    let inline = attribute(node, "style").unwrap_or_default();
    let mut declarations: Vec<Declaration<'_>> = Vec::new();
    for rule in &sheet.rules {
        if rule.selector.matches(&element) {
            declarations.extend(rule.declarations.iter().copied());
        }
    }
    declarations.extend(DeclarationTokenizer::from(inline.as_str()));
    let (important, normal): (Vec<_>, Vec<_>) = declarations.into_iter().partition(|d| d.important);
    let mut style = Style::default();
    for d in normal.iter().chain(important.iter()) {
        style.set(&d.name.to_ascii_lowercase(), &d.value.to_ascii_lowercase());
    }
    if attribute(node, "hidden").is_some() {
        style.display = Some("none".to_owned());
    }

    if style.display.as_deref() == Some("none")
        || style.opacity.as_deref().is_some_and(zero)
        || (style.overflow.as_deref() == Some("hidden")
            && (style.max_height.as_deref().is_some_and(zero)
                || style.height.as_deref().is_some_and(zero)))
        || (matches!(style.position.as_deref(), Some("absolute" | "fixed"))
            && [&style.left, &style.top]
                .into_iter()
                .any(|v| v.as_deref().is_some_and(far_off)))
        || style.text_indent.as_deref().is_some_and(far_off)
        || style.clip.as_deref().is_some_and(|c| {
            c.replace(' ', "") == "rect(0,0,0,0)" || c.replace(' ', "") == "rect(0000)"
        })
    {
        seen.gone = true;
    }
    match style.visibility.as_deref() {
        Some("hidden" | "collapse") => seen.invisible = true,
        Some("visible") => seen.invisible = false,
        _ => {}
    }
    if let Some(size) = &style.font_size {
        if zero(size) {
            seen.font_zero = true;
        } else if !relative(size) {
            seen.font_zero = false;
        }
    }
    if let Some(background) = style.background.as_deref().and_then(colour) {
        seen.background = background;
    }
    if let Some(color) = style.color.as_deref().and_then(colour) {
        seen.color = Some(color);
    }
    seen
}

/// The declarations that matter, last one winning.
#[derive(Debug, Default)]
struct Style {
    display: Option<String>,
    visibility: Option<String>,
    font_size: Option<String>,
    opacity: Option<String>,
    color: Option<String>,
    background: Option<String>,
    max_height: Option<String>,
    height: Option<String>,
    overflow: Option<String>,
    position: Option<String>,
    left: Option<String>,
    top: Option<String>,
    text_indent: Option<String>,
    clip: Option<String>,
}

impl Style {
    fn set(&mut self, name: &str, value: &str) {
        let value = Some(value.trim().to_owned());
        match name {
            "display" => self.display = value,
            "visibility" => self.visibility = value,
            "font-size" => self.font_size = value,
            "opacity" => self.opacity = value,
            "color" => self.color = value,
            "background" | "background-color" => self.background = value,
            "max-height" => self.max_height = value,
            "height" => self.height = value,
            "overflow" | "overflow-y" => self.overflow = value,
            "position" => self.position = value,
            "left" => self.left = value,
            "top" => self.top = value,
            "text-indent" => self.text_indent = value,
            "clip" => self.clip = value,
            _ => {}
        }
    }
}

fn number(value: &str) -> Option<f32> {
    let v = value.trim();
    let end = v
        .find(|c: char| !(c.is_ascii_digit() || matches!(c, '.' | '-' | '+')))
        .unwrap_or(v.len());
    v[..end].parse().ok()
}

fn zero(value: &str) -> bool {
    number(value).is_some_and(|n| n == 0.0)
}

fn relative(value: &str) -> bool {
    let v = value.trim();
    v.ends_with("em") && !v.ends_with("rem") || v.ends_with('%') || v == "smaller" || v == "inherit"
}

/// Placed out of any screen: 500 pixels or more to the left or the top.
fn far_off(value: &str) -> bool {
    number(value).is_some_and(|n| n <= -500.0)
}

/// A colour normalised to `#rrggbb` (or `transparent`), from a colour or a
/// `background` shorthand; `None` when there is none to read.
fn colour(value: &str) -> Option<String> {
    for token in value.split_whitespace() {
        let token = token.trim_end_matches(';');
        let named = match token {
            "white" => Some("#ffffff"),
            "black" => Some("#000000"),
            "transparent" => Some("transparent"),
            _ => None,
        };
        if let Some(named) = named {
            return Some(named.to_owned());
        }
        if let Some(hex) = token.strip_prefix('#') {
            let full: String = match hex.len() {
                3 => hex.chars().flat_map(|c| [c, c]).collect(),
                6 => hex.to_owned(),
                _ => continue,
            };
            if full.chars().all(|c| c.is_ascii_hexdigit()) {
                return Some(format!("#{full}"));
            }
        }
    }
    let compact = value.replace(' ', "");
    let inner = compact
        .strip_prefix("rgb(")
        .or_else(|| compact.strip_prefix("rgba("))?;
    let inner = inner.split(')').next()?;
    let parts: Vec<&str> = inner.split(',').collect();
    if let &[_, _, _, alpha] = parts.as_slice()
        && zero(alpha)
    {
        return Some("transparent".to_owned());
    }
    let rgb: Vec<u8> = parts
        .iter()
        .take(3)
        .filter_map(|p| p.parse::<u8>().ok())
        .collect();
    let [r, g, b] = <[u8; 3]>::try_from(rgb).ok()?;
    Some(format!("#{r:02x}{g:02x}{b:02x}"))
}

fn name_of(node: &Handle) -> Option<String> {
    match &node.data {
        NodeData::Element { name, .. } => Some((*name.local).to_ascii_lowercase()),
        _ => None,
    }
}

fn attribute(node: &Handle, name: &str) -> Option<String> {
    match &node.data {
        NodeData::Element { attrs, .. } => attrs
            .borrow()
            .iter()
            .find(|a| (*a.name.local).eq_ignore_ascii_case(name))
            .map(|a| a.value.to_string()),
        _ => None,
    }
}

fn parent(node: &Handle) -> Option<Handle> {
    let weak = node.parent.take();
    let parent = weak.as_ref().and_then(|w| w.upgrade());
    node.parent.set(weak);
    parent
}

fn detach(node: &Handle) {
    if let Some(parent) = parent(node) {
        parent
            .children
            .borrow_mut()
            .retain(|child| !Rc::ptr_eq(child, node));
    }
}

/// An element, as simplecss's selectors see it.
struct El(Handle);

impl simplecss::Element for El {
    fn parent_element(&self) -> Option<Self> {
        parent(&self.0)
            .filter(|p| matches!(p.data, NodeData::Element { .. }))
            .map(El)
    }

    fn prev_sibling_element(&self) -> Option<Self> {
        let parent = parent(&self.0)?;
        let children = parent.children.borrow();
        let at = children.iter().position(|c| Rc::ptr_eq(c, &self.0))?;
        children
            .get(..at)?
            .iter()
            .rev()
            .find(|c| matches!(c.data, NodeData::Element { .. }))
            .cloned()
            .map(El)
    }

    fn has_local_name(&self, name: &str) -> bool {
        name_of(&self.0).is_some_and(|n| n.eq_ignore_ascii_case(name))
    }

    fn attribute_matches(&self, local_name: &str, operator: AttributeOperator<'_>) -> bool {
        attribute(&self.0, local_name).is_some_and(|v| operator.matches(&v))
    }

    fn pseudo_class_matches(&self, class: PseudoClass<'_>) -> bool {
        match class {
            PseudoClass::FirstChild => self.prev_sibling_element().is_none(),
            _ => false,
        }
    }
}
