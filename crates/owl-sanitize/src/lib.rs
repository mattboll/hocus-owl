//! The sanitizer every mail's HTML goes through (decision 0003, "Always";
//! CONT-06 to CONT-12): ammonia's lists for the structure, the CSS step
//! for styles. The reader's engine adds its own treatment of URLs (images
//! as `data:` or placeholders); a reply's quote, in owl-compose, adds its
//! own (writing.md, section 5, CONT-33, CONT-34): each sets the builder's
//! attribute filter. Its own crate so that the composer, in the background
//! process, takes neither Blitz nor the reader's client.

pub mod css;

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
