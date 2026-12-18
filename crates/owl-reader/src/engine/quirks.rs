//! A mail laid out in the mode its doctype puts a browser in. Most HTML
//! mail is written for a browser's quirks mode (no doctype) or its
//! limited-quirks mode (XHTML 1.0 Transitional, HTML 4.01 Transitional):
//! its spacing and its text sizes are those a browser draws there. Blitz
//! knows the standards mode only; what changes a mail's text and its
//! lines is put back here (the Quirks Mode standard, the HTML standard's
//! rendering section):
//!
//! - **The line height quirk** (both modes): an inline box holding no
//!   text of its own, its own line box's root included, counts as if its
//!   `line-height` were 0. A cell set to `font-size: 0` around a span of
//!   13 px text on lines of 16 px draws lines of 16 px, not of the cell's
//!   own line height: the mail's spacing, as designed.
//! - **Tables keep no font from around them** (quirks mode): a table's
//!   text starts from the initial size, weight and line height, not from
//!   what its `<body>` sets.
//!
//! Upstream (searched 2026-12-19, open; `main`'s layout reads no quirks
//! mode): the missing quirks mode, both points, in the tracking issue
//! https://github.com/DioxusLabs/blitz/issues/1897; the line height quirk,
//! https://github.com/DioxusLabs/blitz/issues/1812, which shows lines of
//! images only: a comment with the text case above (a root box holding no
//! text of its own) is drafted, not yet posted.

use blitz_dom::{BaseDocument, CopyStyleGetters as _, Node, NodeData, NodeId};
use style::values::computed::LengthPercentage;
use style::values::computed::font::LineHeight;
use style::values::specified::box_::DisplayOutside;

use super::breaks;

/// The mode a doctype puts a browser in.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Mode {
    Standards,
    LimitedQuirks,
    Quirks,
}

/// The public identifiers whose beginning sets the quirks mode (the HTML
/// standard, "the initial insertion mode"), lowercase.
const QUIRKY: &[&str] = &[
    "+//silmaril//dtd html pro v0r11 19970101//",
    "-//as//dtd html 3.0 aswedit + extensions//",
    "-//advasoft ltd//dtd html 3.0 aswedit + extensions//",
    "-//ietf//dtd html 2.0 level 1//",
    "-//ietf//dtd html 2.0 level 2//",
    "-//ietf//dtd html 2.0 strict level 1//",
    "-//ietf//dtd html 2.0 strict level 2//",
    "-//ietf//dtd html 2.0 strict//",
    "-//ietf//dtd html 2.0//",
    "-//ietf//dtd html 2.1e//",
    "-//ietf//dtd html 3.0//",
    "-//ietf//dtd html 3.2 final//",
    "-//ietf//dtd html 3.2//",
    "-//ietf//dtd html 3//",
    "-//ietf//dtd html level 0//",
    "-//ietf//dtd html level 1//",
    "-//ietf//dtd html level 2//",
    "-//ietf//dtd html level 3//",
    "-//ietf//dtd html strict level 0//",
    "-//ietf//dtd html strict level 1//",
    "-//ietf//dtd html strict level 2//",
    "-//ietf//dtd html strict level 3//",
    "-//ietf//dtd html strict//",
    "-//ietf//dtd html//",
    "-//metrius//dtd metrius presentational//",
    "-//microsoft//dtd internet explorer 2.0 html strict//",
    "-//microsoft//dtd internet explorer 2.0 html//",
    "-//microsoft//dtd internet explorer 2.0 tables//",
    "-//microsoft//dtd internet explorer 3.0 html strict//",
    "-//microsoft//dtd internet explorer 3.0 html//",
    "-//microsoft//dtd internet explorer 3.0 tables//",
    "-//netscape comm. corp.//dtd html//",
    "-//netscape comm. corp.//dtd strict html//",
    "-//o'reilly and associates//dtd html 2.0//",
    "-//o'reilly and associates//dtd html extended 1.0//",
    "-//o'reilly and associates//dtd html extended relaxed 1.0//",
    "-//sq//dtd html 2.0 hotmetal + extensions//",
    "-//softquad software//dtd hotmetal pro 6.0::19990601::extensions to html 4.0//",
    "-//softquad//dtd hotmetal pro 4.0::19971010::extensions to html 4.0//",
    "-//spyglass//dtd html 2.0 extended//",
    "-//sun microsystems corp.//dtd hotjava html//",
    "-//sun microsystems corp.//dtd hotjava strict html//",
    "-//w3c//dtd html 3 1995-03-24//",
    "-//w3c//dtd html 3.2 draft//",
    "-//w3c//dtd html 3.2 final//",
    "-//w3c//dtd html 3.2//",
    "-//w3c//dtd html 3.2s draft//",
    "-//w3c//dtd html 4.0 frameset//",
    "-//w3c//dtd html 4.0 transitional//",
    "-//w3c//dtd html experimental 19960712//",
    "-//w3c//dtd html experimental 970421//",
    "-//w3c//dtd w3 html//",
    "-//w3o//dtd w3 html 3.0//",
    "-//webtechs//dtd mozilla html 2.0//",
    "-//webtechs//dtd mozilla html//",
];

/// The mode `raw`'s doctype sets, as a browser decides it: none (or one
/// after the first element) is the quirks mode.
pub fn mode(raw: &str) -> Mode {
    let Some(doctype) = doctype(raw) else {
        return Mode::Quirks;
    };
    let lower = doctype.to_ascii_lowercase();
    let mut words = lower.split_ascii_whitespace();
    if words.next() != Some("html") {
        return Mode::Quirks;
    }
    let (public, system) = identifiers(&lower);
    let public = public.unwrap_or_default();
    let starts = |prefix: &str| public.starts_with(prefix);
    let html401 = starts("-//w3c//dtd html 4.01 frameset//")
        || starts("-//w3c//dtd html 4.01 transitional//");
    if public == "-//w3o//dtd w3 html strict 3.0//en//"
        || public == "-/w3c/dtd html 4.0 transitional/en"
        || public == "html"
        || system.as_deref() == Some("http://www.ibm.com/data/dtd/v11/ibmxhtml1-transitional.dtd")
        || QUIRKY.iter().any(|q| starts(q))
        || (html401 && system.is_none())
    {
        Mode::Quirks
    } else if starts("-//w3c//dtd xhtml 1.0 frameset//")
        || starts("-//w3c//dtd xhtml 1.0 transitional//")
        || html401
    {
        Mode::LimitedQuirks
    } else {
        Mode::Standards
    }
}

/// What follows `<!doctype`, up to its `>`, when it comes before any
/// element: comments and an XML declaration may precede it.
fn doctype(raw: &str) -> Option<&str> {
    let mut rest = raw.trim_start_matches('\u{feff}');
    loop {
        rest = rest.trim_start();
        if let Some(after) = rest.strip_prefix("<!--") {
            rest = &after[after.find("-->")? + 3..];
        } else if rest.starts_with("<?") {
            rest = &rest[rest.find('>')? + 1..];
        } else {
            break;
        }
    }
    let head = rest.get(..9)?;
    if !head.eq_ignore_ascii_case("<!doctype") {
        return None;
    }
    let rest = &rest[9..];
    Some(&rest[..rest.find('>')?])
}

/// The public and system identifiers of a lowercase doctype, unquoted.
fn identifiers(doctype: &str) -> (Option<String>, Option<String>) {
    let quoted = |s: &str| -> Option<(String, usize)> {
        let s_trim = s.trim_start();
        let skipped = s.len() - s_trim.len();
        let quote = s_trim.chars().next().filter(|c| *c == '"' || *c == '\'')?;
        let end = s_trim[1..].find(quote)?;
        Some((s_trim[1..1 + end].to_owned(), skipped + end + 2))
    };
    if let Some(at) = doctype.find("public") {
        let rest = &doctype[at + "public".len()..];
        let Some((public, used)) = quoted(rest) else {
            return (None, None);
        };
        let system = quoted(&rest[used..]).map(|(s, _)| s);
        (Some(public), system)
    } else if let Some(at) = doctype.find("system") {
        (
            None,
            quoted(&doctype[at + "system".len()..]).map(|(s, _)| s),
        )
    } else {
        (None, None)
    }
}

/// The quirks mode's own rule for tables, as weak as a mail's weakest
/// (`:where`), and before the mail's sheets: any rule of the mail wins.
pub const TABLES: &str = ":where(.hm) table{font-weight:initial;font-style:initial;\
     font-variant:initial;font-size:initial;line-height:initial;white-space:initial;\
     text-align:initial}";

/// The declarations the line height quirk needs, after a `resolve`, under
/// `root` (the card): an inline box or a block's line holding no text
/// of its own and no break gets a line height of 0; each child that took
/// its line height from it keeps it, set on its own.
pub fn line_heights(doc: &BaseDocument, root: NodeId) -> Vec<(NodeId, String)> {
    let mut fixes = Vec::new();
    let mut stack = vec![root];
    while let Some(id) = stack.pop() {
        let Some(node) = doc.get_node(id) else {
            continue;
        };
        stack.extend(node.children.iter().copied());
        if !holds_inline_without_text(doc, node) {
            continue;
        }
        let Some(own) = node.primary_styles().map(|s| s.get_font().line_height) else {
            continue;
        };
        if matches!(own, LineHeight::Length(l) if l.px() == 0.0) {
            continue;
        }
        fixes.push((id, ";line-height:0 !important".to_owned()));
        for child in node.children.iter().filter_map(|c| doc.get_node(*c)) {
            if child.element_data().is_none() {
                continue;
            }
            let Some(styles) = child.primary_styles() else {
                continue;
            };
            if styles.get_font().line_height == own {
                fixes.push((child.id, format!(";line-height:{}", css(&own))));
            }
        }
    }
    fixes
}

fn css(line_height: &LineHeight) -> String {
    match line_height {
        LineHeight::Normal => "normal".to_owned(),
        LineHeight::Number(n) => format!("{}", n.0),
        LineHeight::Length(l) => format!("{}px", l.px()),
    }
}

/// True when `node` lays out inline content (an inline child) but holds
/// no text and no `<br>` of its own, and, if it is an inline box itself,
/// no vertical padding or border: what the quirk zeroes.
fn holds_inline_without_text(doc: &BaseDocument, node: &Node) -> bool {
    let Some(styles) = node.primary_styles() else {
        return false;
    };
    let display = styles.clone_display();
    if display.is_none() || node.element_data().is_none() {
        return false;
    }
    if display.outside() == DisplayOutside::Inline {
        let (padding, border) = (styles.get_padding(), styles.get_border());
        let zero = |l: &LengthPercentage| l.to_length().is_some_and(|l| l.px() == 0.0);
        if !zero(&padding.padding_top.0)
            || !zero(&padding.padding_bottom.0)
            || border.border_top_width.0.to_f32_px() > 0.0
            || border.border_bottom_width.0.to_f32_px() > 0.0
        {
            return false;
        }
    }
    let mut inline = false;
    for child in node.children.iter().filter_map(|c| doc.get_node(*c)) {
        match &child.data {
            NodeData::Text(t) => {
                if !t.content.trim_ascii().is_empty() {
                    return false;
                }
            }
            NodeData::Element(e) => {
                if matches!(&*e.name.local, "br" | breaks::HOLDER) {
                    return false;
                }
                inline |= child.primary_styles().is_some_and(|s| {
                    let d = s.clone_display();
                    !d.is_none() && d.outside() == DisplayOutside::Inline
                });
            }
            _ => {}
        }
    }
    inline
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_doctype_sets_the_mode_a_browser_sets() {
        let xhtml = "<!DOCTYPE html PUBLIC \"-//W3C//DTD XHTML 1.0 Transitional//EN\" \
                     \"http://www.w3.org/TR/xhtml1/DTD/xhtml1-transitional.dtd\"><html>";
        assert_eq!(mode(xhtml), Mode::LimitedQuirks);
        assert_eq!(mode("<html><body>Hi"), Mode::Quirks);
        assert_eq!(mode("<p>Hi</p><!DOCTYPE html>"), Mode::Quirks);
        assert_eq!(mode("<!-- a --> <!doctype html><p>"), Mode::Standards);
        assert_eq!(
            mode("<?xml version=\"1.0\"?>\n<!DOCTYPE html>"),
            Mode::Standards
        );
        assert_eq!(
            mode("<!DOCTYPE HTML PUBLIC \"-//W3C//DTD HTML 4.01 Transitional//EN\">"),
            Mode::Quirks
        );
        assert_eq!(
            mode(
                "<!DOCTYPE HTML PUBLIC \"-//W3C//DTD HTML 4.01 Transitional//EN\" \
                 \"http://www.w3.org/TR/html4/loose.dtd\">"
            ),
            Mode::LimitedQuirks
        );
        assert_eq!(
            mode("<!DOCTYPE html PUBLIC '-//W3C//DTD XHTML 1.0 Strict//EN' 'x'>"),
            Mode::Standards
        );
        assert_eq!(
            mode("<!DOCTYPE HTML PUBLIC \"-//W3C//DTD HTML 3.2 Final//EN\">"),
            Mode::Quirks
        );
        assert_eq!(mode("<!DOCTYPE svg>"), Mode::Quirks);
    }
}
