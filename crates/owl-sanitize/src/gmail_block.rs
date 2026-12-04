//! The signature Gmail's page or app put in a mail it sent
//! (richer-writing.md, section 2.2).

use html5ever::serialize::{SerializeOpts, TraversalScope};
use html5ever::tendril::TendrilSink;
use html5ever::{ParseOpts, parse_document, serialize};
use markup5ever_rcdom::{Handle, NodeData, RcDom, SerializableHandle};

/// The inside of the first `div.gmail_signature` of a mail's HTML that
/// is outside any quote (not inside a `blockquote` or a
/// `div.gmail_quote`: those hold other people's signatures), as written;
/// `None` when there is none. Raw: `signature::clean` comes next.
pub fn gmail_block(html: &str) -> Option<String> {
    let dom = parse_document(RcDom::default(), ParseOpts::default()).one(html);
    // Depth first, in document order; a quote's subtree is never entered.
    let mut stack: Vec<Handle> = vec![dom.document.clone()];
    while let Some(node) = stack.pop() {
        let tag = name(&node);
        if tag.as_deref() == Some("blockquote") || class_has(&node, "gmail_quote") {
            continue;
        }
        if tag.as_deref() == Some("div") && class_has(&node, "gmail_signature") {
            let mut out = Vec::new();
            let opts = SerializeOpts {
                traversal_scope: TraversalScope::ChildrenOnly(None),
                ..SerializeOpts::default()
            };
            serialize(&mut out, &SerializableHandle::from(node.clone()), opts).ok()?;
            let block = String::from_utf8(out).ok()?;
            return (!block.trim().is_empty()).then_some(block);
        }
        stack.extend(node.children.borrow().iter().rev().cloned());
    }
    None
}

fn class_has(node: &Handle, class: &str) -> bool {
    let NodeData::Element { attrs, .. } = &node.data else {
        return false;
    };
    attrs
        .borrow()
        .iter()
        .any(|a| &*a.name.local == "class" && a.value.split_ascii_whitespace().any(|c| c == class))
}

fn name(node: &Handle) -> Option<String> {
    match &node.data {
        NodeData::Element { name, .. } => Some(name.local.to_string()),
        _ => None,
    }
}

#[cfg(test)]
mod tests {
    use super::gmail_block;

    #[test]
    fn the_block_outside_quotes_only() {
        let quoted = "<div>Merci</div><div class=\"gmail_quote\"><div>Le 2 nov.</div>\
             <blockquote><div class=\"gmail_signature\">Gérard</div></blockquote></div>";
        assert_eq!(gmail_block(quoted), None);
        let both = format!(
            "<div>Voici</div><br><div dir=\"ltr\" class=\"gmail_signature\" \
             data-smartmail=\"gmail_signature\"><b>Ana</b></div>{quoted}"
        );
        assert_eq!(gmail_block(&both).as_deref(), Some("<b>Ana</b>"));
        assert_eq!(
            gmail_block("<blockquote><div class=\"gmail_signature\">x</div></blockquote>"),
            None
        );
    }
}
