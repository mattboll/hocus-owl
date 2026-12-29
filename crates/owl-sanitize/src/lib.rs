//! The sanitizer every mail's HTML goes through (decision 0003, "Always";
//! CONT-06 to CONT-12): ammonia's lists for the structure, the CSS step
//! for styles. The reader's engine adds its own treatment of URLs (images
//! as `data:` or placeholders); a reply's quote, in owl-compose, adds its
//! own (writing.md, section 5, CONT-33, CONT-34): each sets the builder's
//! attribute filter. Its own crate so that the composer, in the background
//! process, takes neither Blitz nor the reader's client.

mod colour;
pub mod css;
mod escape;
mod gmail_block;
pub mod signature;

pub use colour::colour;
pub use escape::{escape, escape_text};
pub use gmail_block::gmail_block;

use std::collections::HashSet;

use ammonia::{Builder, UrlRelative};

/// Ammonia with the reader's lists: the tags and attributes mail uses,
/// the URL schemes a mail may name, relative URLs refused, the content of
/// what could run or fetch dropped, comments (MSO conditionals with them)
/// stripped. Without an attribute filter: the caller sets its own.
pub fn builder() -> Builder<'static> {
    let mut builder = Builder::default();
    builder
        .add_tags(&[
            "center",
            "font",
            "span",
            "div",
            "table",
            "thead",
            "tbody",
            "tfoot",
            "tr",
            "td",
            "th",
            "caption",
            "colgroup",
            "col",
            "img",
            "hr",
            "big",
            "small",
            "u",
            "s",
            "strike",
            "sup",
            "sub",
            "h1",
            "h2",
            "h3",
            "h4",
            "h5",
            "h6",
            "blockquote",
            "pre",
            "code",
            "ul",
            "ol",
            "li",
            "dl",
            "dt",
            "dd",
        ])
        .add_generic_attributes(&[
            "style",
            "class",
            "align",
            "valign",
            "width",
            "height",
            "bgcolor",
            "border",
            "cellpadding",
            "cellspacing",
            "color",
            "face",
            "size",
            "dir",
            "lang",
            "colspan",
            "rowspan",
            "nowrap",
        ])
        .add_tag_attributes("img", &["src", "alt", "width", "height"])
        .add_tag_attributes("a", &["href"])
        .url_schemes(HashSet::from([
            "http", "https", "mailto", "tel", "cid", "data",
        ]))
        .url_relative(UrlRelative::Deny)
        .add_clean_content_tags(&[
            "title", "form", "iframe", "object", "embed", "audio", "video", "svg", "math",
            "noscript", "xml",
        ])
        .strip_comments(true);
    builder
}

/// Each `<img>` left without a `src` replaced by its `alt` text. The input
/// is html5ever's serialization (ammonia's): attributes double-quoted,
/// `"` and `&` escaped in them, `<` escaped everywhere in text, so a tag
/// is found by `<img` and ends at the first `>` outside quotes.
pub fn images_to_text(html: &str) -> String {
    let mut out = String::with_capacity(html.len());
    let mut rest = html;
    while let Some(at) = rest.find("<img") {
        out.push_str(&rest[..at]);
        let tag = &rest[at..];
        let mut quoted = false;
        let end = tag
            .char_indices()
            .find(|&(_, c)| {
                if c == '"' {
                    quoted = !quoted;
                }
                c == '>' && !quoted
            })
            .map_or(tag.len(), |(i, _)| i + 1);
        let (tag, after) = tag.split_at(end);
        if attribute(tag, "src").is_some() {
            out.push_str(tag);
        } else if let Some(alt) = attribute(tag, "alt") {
            // Escaped for an attribute already (`&`, `"`); `<` and `>` are
            // not, in an attribute.
            out.push_str(&alt.replace('<', "&lt;").replace('>', "&gt;"));
        }
        rest = after;
    }
    out.push_str(rest);
    out
}

/// A serialized tag's attribute value, as written.
fn attribute<'t>(tag: &'t str, name: &str) -> Option<&'t str> {
    let needle = format!(" {name}=\"");
    let start = tag.find(&needle)? + needle.len();
    let len = tag[start..].find('"')?;
    Some(&tag[start..start + len])
}

#[cfg(test)]
mod tests {
    use super::images_to_text;

    #[test]
    fn images_without_their_source_become_their_text() {
        assert_eq!(
            images_to_text(
                "<p>a<img alt=\"Logo &amp; co <x>\" width=\"3\">b\
                 <img src=\"cid:x\" alt=\"kept\">c<img width=\"1\"></p>"
            ),
            "<p>aLogo &amp; co &lt;x&gt;b<img src=\"cid:x\" alt=\"kept\">c</p>"
        );
    }
}
