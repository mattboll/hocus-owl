//! The message's two parts from the text and its formats (section 4.5):
//! our own short HTML (a `div` per paragraph, `b`, `i`, `u`, a palette
//! colour, `ul`, `ol`, `li`, `a href`, `blockquote` with Gmail's quote
//! style; no class, no font, a colour only where one was chosen), and the
//! plain part, which reads alone.

use owl_sanitize::escape;

use super::lists::prefix_len;
use super::{Formats, Kind, Marks};
use crate::body::{linked, spaced};

/// Gmail's quote style, inline (section 4.5).
pub(super) const QUOTE_STYLE: &str =
    "margin:0 0 0 .8ex;border-left:1px solid #ccc;padding-left:1ex";

/// The text's pieces from byte `from` of `line`, each with its marks.
fn pieces<'a>(line: &'a str, from: usize, f: &'a Formats, l: usize) -> Vec<(&'a str, Marks)> {
    let mut out = Vec::new();
    let mut x = from;
    let runs = f.lines.get(l).map_or(&[][..], |l| &l.runs[..]);
    for r in runs {
        let (s, e) = (r.range.start.max(from), r.range.end.min(line.len()));
        if s >= e || !line.is_char_boundary(s) || !line.is_char_boundary(e) {
            continue;
        }
        if s > x {
            out.push((&line[x..s], Marks::default()));
        }
        out.push((&line[s..e], r.marks.clone()));
        x = e;
    }
    if x < line.len() {
        out.push((&line[x..], Marks::default()));
    }
    out
}

/// The plain part of the text: a bullet's `•` as `-`, a link as
/// `texte <https://…>` (the address alone when it is the text), no colour.
pub fn plain(text: &str, f: &Formats) -> String {
    let mut out = String::with_capacity(text.len() + 16);
    for (l, line) in text.split('\n').enumerate() {
        if l > 0 {
            out.push('\n');
        }
        let kind = f.lines.get(l).map_or(Kind::Para, |l| l.kind);
        let p = prefix_len(kind, line);
        match kind {
            Kind::Bullet(_) if p > 0 => out.push_str(&line[..p].replace('•', "-")),
            _ => out.push_str(&line[..p]),
        }
        for (piece, marks) in pieces(line, p, f, l) {
            out.push_str(piece);
            if let Some(address) = &marks.link {
                let shown = address.strip_prefix("mailto:").unwrap_or(address);
                if piece != address && piece != shown {
                    out.push_str(&format!(" <{address}>"));
                }
            }
        }
    }
    out
}

/// One line's text as HTML, its marks as tags.
fn inline(line: &str, from: usize, f: &Formats, l: usize) -> String {
    let mut out = String::new();
    let mut space_before = true;
    for (piece, marks) in pieces(line, from, f, l) {
        // One space after a word stays a space, not `&nbsp;`.
        let (lead, rest) = match piece.strip_prefix(' ') {
            Some(rest) if !space_before => (" ", rest),
            _ => ("", piece),
        };
        space_before = piece.ends_with([' ', '\t']);
        let mut s = if marks.link.is_some() {
            format!("{lead}{}", spaced(rest))
        } else {
            // An address typed in the text becomes a link (Sprint 7).
            format!("{lead}{}", linked(rest))
        };
        if marks.underline {
            s = format!("<u>{s}</u>");
        }
        if marks.italic {
            s = format!("<i>{s}</i>");
        }
        if marks.bold {
            s = format!("<b>{s}</b>");
        }
        if let Some(colour) = marks.colour {
            s = format!("<span style=\"color:{}\">{s}</span>", colour.hex());
        }
        if let Some(address) = &marks.link {
            s = format!("<a href=\"{}\">{s}</a>", escape(address));
        }
        out.push_str(&s);
    }
    if out.is_empty() {
        out.push_str("<br>");
    }
    out
}

/// The text as our HTML, without its `<div dir="ltr">`.
pub fn html(text: &str, f: &Formats) -> String {
    let text = text.strip_suffix('\n').unwrap_or(text);
    let mut out = String::with_capacity(text.len() * 5 / 4 + 32);
    // The lists open, innermost last.
    let mut lists: Vec<&str> = Vec::new();
    let mut quote = false;
    for (l, line) in text.split('\n').enumerate() {
        let kind = f.lines.get(l).map_or(Kind::Para, |l| l.kind);
        let p = prefix_len(kind, line);
        // A list or quote's mark that was edited away: a paragraph.
        let kind = if p == 0 { Kind::Para } else { kind };
        let item = match kind {
            Kind::Bullet(d) => Some(("ul", usize::from(d))),
            Kind::Numbered(d) => Some(("ol", usize::from(d))),
            _ => None,
        };
        let keep = item.map_or(0, |(_, d)| d + 1);
        while lists.len() > keep {
            close(&mut out, &mut lists);
        }
        if let Some((tag, d)) = item
            && lists.len() == d + 1
            && lists.last() != Some(&tag)
        {
            close(&mut out, &mut lists);
        }
        if quote && kind != Kind::Quote {
            out.push_str("</blockquote>");
            quote = false;
        }
        match kind {
            Kind::Bullet(_) | Kind::Numbered(_) => {
                let (tag, d) = item.unwrap_or(("ul", 0));
                while lists.len() < d + 1 {
                    out.push_str(&format!("<{tag}>"));
                    lists.push(tag);
                }
                out.push_str("<li>");
                out.push_str(&inline(line, p, f, l));
                out.push_str("</li>");
            }
            Kind::Quote => {
                if !quote {
                    out.push_str(&format!("<blockquote style=\"{QUOTE_STYLE}\">"));
                    quote = true;
                }
                out.push_str("<div>");
                out.push_str(&inline(line, p, f, l));
                out.push_str("</div>");
            }
            Kind::Para => {
                out.push_str("<div>");
                out.push_str(&inline(line, 0, f, l));
                out.push_str("</div>");
            }
        }
    }
    while !lists.is_empty() {
        close(&mut out, &mut lists);
    }
    if quote {
        out.push_str("</blockquote>");
    }
    out
}

fn close(out: &mut String, lists: &mut Vec<&str>) {
    if let Some(tag) = lists.pop() {
        out.push_str(&format!("</{tag}>"));
    }
}
