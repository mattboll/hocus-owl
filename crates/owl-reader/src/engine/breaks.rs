//! A `<br>` on its line's baseline. Blitz lays a `<br>` out as a newline
//! in a span copied from its parent's style, `vertical-align` included,
//! though that property is not inherited and the line's root box has
//! none. A table cell is `vertical-align: middle` (the user agent's sheet,
//! there to centre the cell's content): each newline in it was set off
//! the baseline, and each line after the first grew by a pixel or two
//! (#222). Such a `<br>` is put in an element of its own, on the baseline:
//! its newline then takes that element's alignment, as a browser's does.
//! Blitz's pull request 1701 (open) mends the cell's case at its root: a
//! Blitz with it makes this needless there.

use blitz_dom::{BaseDocument, Node, NodeData};
use style::values::computed::{AlignmentBaseline, BaselineShift};

use super::fold::{attr, qual};

/// The element a `<br>` is put in: a name no mail can use, the sanitizer
/// keeping none it does not know.
pub const HOLDER: &str = "owl-br";

/// Puts each `<br>` whose parent is not on the baseline in a holder of
/// its own, after a `resolve`. True when one was.
pub fn hold(doc: &mut BaseDocument) -> bool {
    let mut breaks = Vec::new();
    let mut stack = vec![doc.root_node().id];
    while let Some(id) = stack.pop() {
        let Some(node) = doc.get_node(id) else {
            continue;
        };
        stack.extend(node.children.iter().copied());
        if is_br(node)
            && node
                .parent
                .and_then(|p| doc.get_node(p))
                .is_some_and(off_baseline)
        {
            breaks.push(id);
        }
    }
    if breaks.is_empty() {
        return false;
    }
    let mut m = doc.mutate();
    for br in breaks {
        let holder = m.create_element(
            qual(HOLDER),
            vec![attr("style", "vertical-align:baseline!important")],
        );
        m.insert_nodes_before(br, &[holder]);
        m.append_children(holder, &[br]);
    }
    drop(m);
    let incremental = doc.incremental_layout();
    doc.set_incremental_layout(false);
    doc.resolve(0.0);
    doc.set_incremental_layout(incremental);
    true
}

fn is_br(node: &Node) -> bool {
    matches!(&node.data, NodeData::Element(e) if &*e.name.local == "br")
}

/// True when `node`'s own `vertical-align` is not `baseline`.
fn off_baseline(node: &Node) -> bool {
    node.primary_styles().is_some_and(|s| {
        let b = s.get_box();
        b.slow_clone_alignment_baseline() != AlignmentBaseline::Baseline
            || *b.get_baseline_shift() != BaselineShift::zero()
    })
}
