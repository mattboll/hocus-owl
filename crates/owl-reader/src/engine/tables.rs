//! A mail's tables laid out as a browser lays them out, where Blitz does
//! otherwise and a mail's text is lost with it:
//!
//! - a cell, a row or a row group a mail made a block (inline or in a
//!   narrow screen's `@media` rule, to stack its columns; a float does it
//!   too) is wrapped by a browser in an anonymous cell and shown; Blitz
//!   leaves such a child of a table, a row group or a row out of the
//!   layout. It gets its table display back.
//! - a cell's height (`height="1"` on a spacer row's cell that holds text
//!   after all) is its least height in a browser; Blitz holds the cell to
//!   it, and what follows is drawn over its text. It becomes its least.
//! - a cell's width is its least too: a browser widens its column to the
//!   widest word in it. Blitz holds the column to the width of its first
//!   row's cell, and the page's `overflow-wrap: anywhere` (CONT-60) breaks
//!   each word at the letter: that cell is widened to its column's widest
//!   word (`widths`).
//! - a table floated (`align="left"`) and as wide as its cell is placed
//!   by a browser on lines of its own, what follows it below. Blitz finds
//!   room beside it for a table of no width of its own (a spacer table)
//!   and draws that table outside the cell, the page wider than its
//!   mail: such a float stays in the flow, where it lays out the same.
//!
//! Each is put in the part's own `style`, after the mail's declarations
//! and `!important`: the strongest a mail can set.
//!
//! Upstream (searched 2026-12-19), each still open on Blitz's `main`
//! unless said:
//! - the part made a block: https://github.com/DioxusLabs/blitz/issues/1430,
//!   pull requests https://github.com/DioxusLabs/blitz/pull/781 and
//!   https://github.com/DioxusLabs/blitz/pull/783;
//! - the cell's height: https://github.com/DioxusLabs/blitz/issues/1431,
//!   pull request https://github.com/DioxusLabs/blitz/pull/1481;
//! - the cell's width: see `widths`;
//! - the float: https://github.com/DioxusLabs/taffy/issues/1456, fixed by
//!   https://github.com/DioxusLabs/taffy/pull/1457 in taffy 0.17, which
//!   Blitz 0.3.0-beta.8 takes: a Blitz from then on should make this one
//!   needless (not measured).

use blitz_dom::{BaseDocument, CopyStyleGetters as _, Node, NodeId, local_name};
use style::computed_values::float::T as Float;
use style::computed_values::position::T as Position;
use style::values::generics::length::{GenericMaxSize, GenericSize};
use style::values::specified::box_::DisplayInside;

use super::fold;

mod widths;

/// The display a table part has, under the parent it must have.
fn natural(tag: &str, parent: &str) -> Option<(DisplayInside, &'static str)> {
    let group = matches!(parent, "tbody" | "thead" | "tfoot" | "table");
    match tag {
        "td" | "th" if parent == "tr" => Some((DisplayInside::TableCell, "table-cell")),
        "tr" if group => Some((DisplayInside::TableRow, "table-row")),
        "tbody" if parent == "table" => Some((DisplayInside::TableRowGroup, "table-row-group")),
        "thead" if parent == "table" => {
            Some((DisplayInside::TableHeaderGroup, "table-header-group"))
        }
        "tfoot" if parent == "table" => {
            Some((DisplayInside::TableFooterGroup, "table-footer-group"))
        }
        _ => None,
    }
}

/// The declarations a table part needs, empty when it needs none. A part
/// hidden (`display: none`) stays hidden; one placed out of the flow
/// (`position: absolute`), Blitz places as a browser does.
fn repair(node: &Node, tag: &str, parent: &str) -> String {
    let Some((inside, name)) = natural(tag, parent) else {
        return String::new();
    };
    let Some(styles) = node.primary_styles() else {
        return String::new();
    };
    let display = styles.clone_display();
    if display.is_none()
        || matches!(
            styles.clone_position(),
            Position::Absolute | Position::Fixed
        )
    {
        return String::new();
    }
    let mut fix = String::new();
    if display.inside() != inside {
        fix.push_str(&format!(";display:{name} !important;float:none !important"));
    }
    if inside != DisplayInside::TableCell {
        return fix;
    }
    let place = styles.get_position();
    if let GenericSize::LengthPercentage(height) = &place.height {
        // A percentage of the row is no least height Blitz can keep.
        let least = height.0.to_length().map_or(0.0, |l| l.px());
        let own = match &place.min_height {
            GenericSize::LengthPercentage(min) => min.0.to_length().map_or(0.0, |l| l.px()),
            _ => 0.0,
        };
        fix.push_str(&format!(
            ";height:auto !important;min-height:{}px !important",
            least.max(own)
        ));
    }
    // A browser sets no greatest height on a cell.
    if !matches!(place.max_height, GenericMaxSize::None) {
        fix.push_str(";max-height:none !important");
    }
    fix
}

/// True when `node` floats at a width of 100 %: nothing it floats beside
/// can fit beside it.
fn floats_full_width(node: &Node) -> bool {
    let Some(styles) = node.primary_styles() else {
        return false;
    };
    styles.clone_float() != Float::None
        && matches!(&styles.get_position().width,
            GenericSize::LengthPercentage(w) if w.0.to_percentage().is_some_and(|p| p.0 >= 1.0))
}

/// The declarations each table part needs, from its computed styles: its
/// table display and least height (`repair`). Given before the layout
/// they change, they cost none of their own.
pub fn parts(doc: &BaseDocument) -> Vec<(NodeId, String)> {
    let mut repairs = Vec::new();
    let mut stack: Vec<NodeId> = doc.try_root_element().map(|r| r.id).into_iter().collect();
    while let Some(id) = stack.pop() {
        let Some(node) = doc.get_node(id) else {
            continue;
        };
        stack.extend(node.children.iter().copied());
        let Some(element) = node.element_data() else {
            continue;
        };
        let parent = node
            .parent
            .and_then(|p| doc.get_node(p))
            .and_then(|p| p.element_data())
            .map(|p| &*p.name.local)
            .unwrap_or("");
        let mut fix = repair(node, &element.name.local, parent);
        if floats_full_width(node) {
            fix.push_str(";float:none !important");
        }
        if !fix.is_empty() {
            repairs.push((id, fix));
        }
    }
    repairs
}

/// The widths each first-row cell needs (`widths`), measured on the
/// laid-out lines: after a layout with the parts in their tables.
pub fn widths(doc: &BaseDocument) -> Vec<(NodeId, String)> {
    widths::widen(doc)
}

/// Appends each fix to its element's `style`, for the next layout, which
/// must then be whole: Blitz's incremental layout keeps a table's parts
/// as it first found them. A fix given once already is not given again:
/// a part the cascade keeps a block whatever its style says, or a width
/// already widened. True when one was given.
pub(super) fn give(doc: &mut BaseDocument, fixes: Vec<(NodeId, String)>) -> bool {
    let fixes: Vec<(NodeId, String)> = fixes
        .into_iter()
        .filter_map(|(id, fix)| {
            let style = doc.get_node(id)?.attr(local_name!("style")).unwrap_or("");
            (!style.contains(&fix)).then(|| (id, format!("{style}{fix}")))
        })
        .collect();
    if fixes.is_empty() {
        return false;
    }
    let mut m = doc.mutate();
    for (id, style) in fixes {
        // An HTML attribute's name has no namespace.
        m.set_attribute(id, fold::attr_name("style"), &style);
    }
    true
}

#[cfg(test)]
mod tests {
    use blitz_dom::DocumentConfig;
    use blitz_html::HtmlDocument;
    use blitz_traits::shell::{ColorScheme, Viewport};

    use super::super::doc::settle;
    use super::super::quirks::Mode;
    use super::*;

    /// Where each `p` is laid out, top and height, styles settled as the
    /// reader settles them.
    fn places(html: &str) -> Vec<(f32, f32)> {
        let mut doc = HtmlDocument::from_html(
            html,
            DocumentConfig {
                viewport: Some(Viewport::new(600, 800, 1.0, ColorScheme::Light)),
                ..Default::default()
            },
        );
        settle(&mut doc, Mode::Standards);
        let again = parts(&doc);
        assert!(!give(&mut doc, again), "repaired once");
        let again = widths(&doc);
        assert!(!give(&mut doc, again), "widened once");
        let ps = doc.query_selector_all("p").unwrap_or_default();
        ps.iter()
            .map(|&p| {
                let r = doc.get_client_bounding_rect(p).expect("laid out");
                (r.y as f32, r.height as f32)
            })
            .collect()
    }

    /// The `p` in each table's cell as tall as the same `p` in a plain
    /// cell, and laid out below the one before it.
    fn shown(cases: &[&str]) {
        let plain = "<table><tr><td><p>Words</p></td></tr></table>";
        let page: String = std::iter::once(plain)
            .chain(cases.iter().copied())
            .collect();
        let found = places(&page);
        assert_eq!(found.len(), cases.len() + 1);
        let height = found[0].1;
        assert!(height > 0.0);
        for (n, pair) in found.windows(2).enumerate() {
            assert_eq!(pair[1].1, height, "{}", cases[n]);
            assert!(pair[1].0 >= pair[0].0 + height, "{}", cases[n]);
        }
    }

    #[test]
    fn table_parts_made_blocks_stay_in_their_table() {
        shown(&[
            "<table><tr><td>a</td><td style=\"display:block\"><p>Words</p></td></tr></table>",
            "<table><tr><td style=\"display:inline-block\"><p>Words</p></td></tr></table>",
            "<table><tr><td style=\"float:left\"><p>Words</p></td></tr></table>",
            "<table><tr style=\"display:block\"><td><p>Words</p></td></tr></table>",
            "<table><tbody style=\"display:block\"><tr><td><p>Words</p></td></tr></tbody></table>",
            "<style>.c{display:block !important}</style>\
             <table><tr><td class=\"c\"><p>Words</p></td></tr></table>",
        ]);
    }

    #[test]
    fn a_cells_height_is_its_least() {
        shown(&[
            "<table><tr><td height=\"1\"><p>Words</p></td></tr></table>",
            "<table><tr><td style=\"height:2px;max-height:2px\"><p>Words</p></td></tr></table>",
        ]);
        // Taller than its text, a cell keeps its height.
        let found =
            places("<table><tr><td height=\"90\"><p>Words</p></td></tr></table><p>Next</p>");
        assert!(found[1].0 >= 90.0, "{found:?}");
    }

    #[test]
    fn a_cells_width_is_its_least() {
        // The page's `overflow-wrap: anywhere` would break the word at
        // each letter in a cell held to its width.
        let words = "<table style=\"overflow-wrap:anywhere\"><tr>\
                     <td width=\"10\"><p>Words</p></td><td>x</td></tr></table>";
        shown(&[
            words,
            "<table style=\"overflow-wrap:anywhere\"><thead><tr>\
             <th style=\"width:4px;padding:0 0 0 8px;box-sizing:border-box\">a</th>\
             <th>b</th></tr></thead>\
             <tr><td><p>Words</p></td><td>x</td></tr></table>",
        ]);
        // A table laid out by its columns' widths holds them, as a
        // browser does.
        let fixed = words.replace("anywhere", "anywhere;table-layout:fixed;width:300px");
        let found = places(&format!("{words}{fixed}"));
        assert!(found[1].1 > 2.0 * found[0].1, "{found:?}");
    }

    #[test]
    fn hidden_parts_stay_hidden() {
        let found = places(
            "<table><tr><td style=\"display:none\"><p>Gone</p></td></tr>\
             <tr style=\"display:none\"><td><p>Gone</p></td></tr></table>",
        );
        assert!(found.iter().all(|&(_, h)| h == 0.0), "{found:?}");
    }
}
