//! A cell's width as a browser takes it in a table laid out by its
//! content (`table-layout: auto`): its least. A browser widens the column
//! to its widest word, which it never breaks. Blitz makes the width of the
//! first row's cell the column's own, whatever its words; and the page's
//! `overflow-wrap: anywhere`, which keeps an address's 300 characters
//! inside the card (CONT-60), lets each word break at any letter: in a
//! header's `width: 24px` cell, "Status" stands one letter a line.
//!
//! Such a cell is widened to the widest word of its column, measured on
//! the laid-out lines, up to `LONGEST_WORD`: past it, a run of characters
//! is a token (an address, a reference), which `anywhere` still breaks.
//!
//! Upstream (searched 2026-12-19, open, `main` still reads the first
//! row's length width as a fixed column): the width as a least,
//! https://github.com/DioxusLabs/blitz/pull/1345; widths from any row,
//! https://github.com/DioxusLabs/blitz/pull/1387; Chromium's column
//! sizing, https://github.com/DioxusLabs/blitz/pull/1700.

use blitz_dom::{BaseDocument, CopyStyleGetters as _, Node, NodeId, local_name};
use parley::PositionedLayoutItem;
use style::computed_values::box_sizing::T as BoxSizing;
use style::computed_values::table_layout::T as TableLayout;
use style::values::generics::length::GenericSize;
use style::values::specified::box_::DisplayInside;

/// The widest word, in CSS pixels, a cell is widened to.
const LONGEST_WORD: f32 = 240.0;

/// The `width` each held cell needs, for every table laid out by its
/// content.
pub fn widen(doc: &BaseDocument) -> Vec<(NodeId, String)> {
    let mut fixes = Vec::new();
    let mut stack: Vec<NodeId> = doc.try_root_element().map(|r| r.id).into_iter().collect();
    while let Some(id) = stack.pop() {
        let Some(node) = doc.get_node(id) else {
            continue;
        };
        stack.extend(node.children.iter().copied());
        if inside(node) == Some(DisplayInside::Table) && by_content(node) {
            fixes.extend(table(doc, node));
        }
    }
    fixes
}

fn inside(node: &Node) -> Option<DisplayInside> {
    Some(node.primary_styles()?.clone_display().inside())
}

/// Blitz's fixed layout, as a browser's, holds each column to its width.
fn by_content(table: &Node) -> bool {
    table.primary_styles().is_some_and(|s| {
        s.clone_table_layout() == TableLayout::Auto
            || matches!(s.get_position().width, GenericSize::Auto)
    })
}

/// A table's rows in Blitz's order: its header groups', its body's, its
/// footer groups'.
fn rows<'a>(doc: &'a BaseDocument, table: &'a Node) -> Vec<&'a Node> {
    let order = |n: &Node| match inside(n) {
        Some(DisplayInside::TableHeaderGroup) => 0,
        Some(DisplayInside::TableFooterGroup) => 2,
        _ => 1,
    };
    let mut rows = Vec::new();
    for pass in 0..3 {
        for child in table.children.iter().filter_map(|&c| doc.get_node(c)) {
            if order(child) != pass {
                continue;
            }
            match inside(child) {
                Some(DisplayInside::TableRow) => rows.push(child),
                Some(
                    DisplayInside::TableRowGroup
                    | DisplayInside::TableHeaderGroup
                    | DisplayInside::TableFooterGroup,
                ) => rows.extend(
                    child
                        .children
                        .iter()
                        .filter_map(|&r| doc.get_node(r))
                        .filter(|r| inside(r) == Some(DisplayInside::TableRow)),
                ),
                _ => {}
            }
        }
    }
    rows
}

/// A row's cells of one column each.
fn cells<'a>(doc: &'a BaseDocument, row: &'a Node) -> impl Iterator<Item = &'a Node> {
    row.children
        .iter()
        .filter_map(|&c| doc.get_node(c))
        .filter(|c| inside(c) == Some(DisplayInside::TableCell))
        .filter(|c| {
            c.attr(local_name!("colspan"))
                .and_then(|v| v.parse::<u32>().ok())
                .unwrap_or(1)
                <= 1
        })
}

/// The cells of a table's first row that a width holds, each widened to
/// its column's widest word where that is wider.
fn table(doc: &BaseDocument, table: &Node) -> Vec<(NodeId, String)> {
    let rows = rows(doc, table);
    let Some(first) = rows.first() else {
        return Vec::new();
    };
    let mut fixes = Vec::new();
    for cell in cells(doc, first) {
        let Some(styles) = cell.primary_styles() else {
            continue;
        };
        let place = styles.get_position();
        let held = match &place.width {
            GenericSize::LengthPercentage(width) => width.0.to_length().is_some(),
            _ => false,
        };
        let Some(rect) = doc.get_client_bounding_rect(cell.id).filter(|_| held) else {
            continue;
        };
        // The column's cells: those laid out where the first row's is,
        // each with its own padding and border.
        let needed = rows
            .iter()
            .flat_map(|r| cells(doc, r))
            .filter(|c| {
                doc.get_client_bounding_rect(c.id)
                    .is_some_and(|r| (r.x - rect.x).abs() < 0.5)
            })
            .map(|c| words(doc, c) + edges(c))
            .fold(0.0, f32::max);
        if needed <= rect.width as f32 + 0.5 {
            continue;
        }
        let width = match place.box_sizing {
            BoxSizing::ContentBox => needed - edges(cell),
            BoxSizing::BorderBox => needed,
        };
        fixes.push((cell.id, format!(";width:{}px !important", width.ceil())));
    }
    fixes
}

/// A box's horizontal padding and border.
fn edges(node: &Node) -> f32 {
    let l = node.final_layout();
    l.padding.left + l.padding.right + l.border.left + l.border.right
}

/// The width a cell's content box needs for its widest word: the word,
/// and what is around the lines holding it inside the cell.
fn words(doc: &BaseDocument, cell: &Node) -> f32 {
    let Some((left, right)) = content_box(doc, cell) else {
        return 0.0;
    };
    let mut needed: f32 = 0.0;
    let mut stack: Vec<NodeId> = vec![cell.id];
    while let Some(id) = stack.pop() {
        let Some(node) = doc.get_node(id) else {
            continue;
        };
        stack.extend(node.children.iter().copied());
        let Some(lines) = node
            .element_data()
            .and_then(|e| e.inline_layout_data.as_ref())
        else {
            continue;
        };
        let Some((l, r)) = content_box(doc, node) else {
            continue;
        };
        let around = (l - left).max(0.0) + (right - r).max(0.0);
        needed = needed.max(widest(&lines.text, &lines.layout) + around);
    }
    needed
}

/// Where a box's content starts and ends, in CSS pixels.
fn content_box(doc: &BaseDocument, node: &Node) -> Option<(f32, f32)> {
    let rect = doc.get_client_bounding_rect(node.id)?;
    let l = node.final_layout();
    let left = rect.x as f32 + l.border.left + l.padding.left;
    let right = (rect.x + rect.width) as f32 - l.border.right - l.padding.right;
    Some((left, right))
}

/// The widest word of a box's lines, in CSS pixels, up to
/// `LONGEST_WORD`. A word ends at a space, after a hyphen or a dash and
/// at an inline box, where a browser may break a line; the lines'
/// own breaks (anywhere) do not end it.
fn widest<B: parley::Brush>(text: &str, layout: &parley::Layout<B>) -> f32 {
    let scale = layout.scale().max(f32::EPSILON);
    let (mut widest, mut word): (f32, f32) = (0.0, 0.0);
    for line in layout.lines() {
        for item in line.items() {
            match item {
                PositionedLayoutItem::GlyphRun(run) => {
                    for cluster in run.run().clusters() {
                        let chars = text.get(cluster.text_range()).unwrap_or("");
                        if chars.chars().any(spaces) {
                            widest = widest.max(word);
                            word = 0.0;
                            continue;
                        }
                        word += cluster.advance() / scale;
                        if chars.ends_with(['-', '\u{2010}', '\u{2013}', '\u{2014}', '/']) {
                            widest = widest.max(word);
                            word = 0.0;
                        }
                    }
                }
                PositionedLayoutItem::InlineBox(b) => {
                    widest = widest.max(word).max(b.width / scale);
                    word = 0.0;
                }
            }
        }
    }
    widest.max(word).min(LONGEST_WORD)
}

/// A space a line may break at: not a no-break one.
fn spaces(c: char) -> bool {
    (c.is_whitespace() || c == '\u{200B}') && !matches!(c, '\u{A0}' | '\u{202F}' | '\u{2007}')
}
