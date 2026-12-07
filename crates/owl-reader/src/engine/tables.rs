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
//!
//! Each is put in the part's own `style`, after the mail's declarations
//! and `!important`: the strongest a mail can set.

use blitz_dom::{BaseDocument, CopyStyleGetters as _, Node, NodeId, local_name};
use style::computed_values::position::T as Position;
use style::values::generics::length::{GenericMaxSize, GenericSize};
use style::values::specified::box_::DisplayInside;

use super::fold;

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

/// Puts back what Blitz would lose of a mail's tables, after a `resolve`,
/// and lays the document out again: whole, as Blitz's incremental layout
/// keeps a table's parts as it first found them. True when a part
/// changed.
pub fn keep_in_tables(doc: &mut BaseDocument) -> bool {
    let mut repairs: Vec<(NodeId, String)> = Vec::new();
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
        let fix = repair(node, &element.name.local, parent);
        let style = element.attr(local_name!("style")).unwrap_or("");
        // Given once already: what still differs (a part the cascade
        // keeps a block whatever its style says) is not given it again.
        if fix.is_empty() || style.ends_with(&fix) {
            continue;
        }
        repairs.push((id, format!("{style}{fix}")));
    }
    if repairs.is_empty() {
        return false;
    }
    let mut m = doc.mutate();
    for (id, style) in repairs {
        // An HTML attribute's name has no namespace.
        m.set_attribute(id, fold::attr_name("style"), &style);
    }
    drop(m);
    let incremental = doc.incremental_layout();
    doc.set_incremental_layout(false);
    doc.resolve(0.0);
    doc.set_incremental_layout(incremental);
    true
}

#[cfg(test)]
mod tests {
    use blitz_dom::DocumentConfig;
    use blitz_html::HtmlDocument;
    use blitz_traits::shell::{ColorScheme, Viewport};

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
        doc.resolve(0.0);
        keep_in_tables(&mut doc);
        assert!(!keep_in_tables(&mut doc), "repaired once");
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
    fn hidden_parts_stay_hidden() {
        let found = places(
            "<table><tr><td style=\"display:none\"><p>Gone</p></td></tr>\
             <tr style=\"display:none\"><td><p>Gone</p></td></tr></table>",
        );
        assert!(found.iter().all(|&(_, h)| h == 0.0), "{found:?}");
    }
}
