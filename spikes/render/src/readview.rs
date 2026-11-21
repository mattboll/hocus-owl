//! Our plain reading view: the cleaned mail reduced to headings,
//! paragraphs, lists, quotes and links, in the client's own typography.
//! In the product it would be drawn by iced's rich text; for the bake-off
//! it is emitted as minimal HTML and drawn by Blitz, which shows the same
//! structure and type.
//!
//! Text an inline style hides (display:none, visibility:hidden, font-size:0,
//! opacity:0) is left out, as CONT-18 asks of what an agent reads.

use html5ever::tendril::TendrilSink;
use html5ever::{parse_document, ParseOpts};
use markup5ever_rcdom::{Handle, NodeData, RcDom};

#[derive(Default)]
struct Out {
    html: String,
    line: String,
}

fn esc(s: &str) -> String {
    s.replace('&', "&amp;").replace('<', "&lt;").replace('>', "&gt;")
}

fn hidden(style: &str) -> bool {
    let s: String = style.to_ascii_lowercase().chars().filter(|c| !c.is_whitespace()).collect();
    s.contains("display:none") || s.contains("visibility:hidden") || s.contains("font-size:0")
        || s.contains("opacity:0;") || s.ends_with("opacity:0") || s.contains("max-height:0")
}

impl Out {
    fn flush(&mut self, tag: &str) {
        let t = self.line.trim();
        if !t.is_empty() {
            self.html.push_str(&format!("<{tag}>{t}</{tag}>"));
        }
        self.line.clear();
    }
}

fn walk(h: &Handle, out: &mut Out, quote: bool) {
    let para = if quote { "blockquote" } else { "p" };
    match &h.data {
        NodeData::Text { contents } => {
            let t = contents.borrow();
            let t = t.split_whitespace().collect::<Vec<_>>().join(" ");
            if !t.is_empty() {
                if !out.line.is_empty() && !out.line.ends_with(' ') {
                    out.line.push(' ');
                }
                out.line.push_str(&esc(&t));
            }
        }
        NodeData::Element { name, attrs, .. } => {
            let tag: &str = &name.local;
            let attr = |n: &str| attrs.borrow().iter().find(|a| &*a.name.local == n).map(|a| a.value.to_string());
            if attr("style").is_some_and(|s| hidden(&s)) {
                return;
            }
            match tag {
                "h1" | "h2" | "h3" | "h4" => {
                    out.flush(para);
                    for c in h.children.borrow().iter() {
                        walk(c, out, quote);
                    }
                    let level = if tag == "h1" { "h2" } else { "h3" };
                    out.flush(level);
                }
                "a" => {
                    let mut inner = Out::default();
                    for c in h.children.borrow().iter() {
                        walk(c, &mut inner, quote);
                    }
                    inner.html.push_str(&inner.line);
                    let text = inner.html.trim().to_string();
                    if !text.is_empty() {
                        let href = attr("href").unwrap_or_default();
                        out.line.push_str(&format!(" <a href=\"{}\">{text}</a> ", esc(&href)));
                    }
                }
                "img" => {
                    let alt = attr("alt").unwrap_or_default();
                    if !alt.trim().is_empty() {
                        out.line.push_str(&format!(" <span class=\"img\">[{}]</span> ", esc(alt.trim())));
                    }
                }
                "br" => out.line.push_str("<br>"),
                "b" | "strong" => {
                    out.line.push_str("<b>");
                    for c in h.children.borrow().iter() {
                        walk(c, out, quote);
                    }
                    out.line.push_str("</b>");
                }
                "li" => {
                    out.flush(para);
                    out.line.push_str("• ");
                    for c in h.children.borrow().iter() {
                        walk(c, out, quote);
                    }
                    out.flush(para);
                }
                "blockquote" => {
                    out.flush(para);
                    for c in h.children.borrow().iter() {
                        walk(c, out, true);
                    }
                    out.flush("blockquote");
                }
                "td" | "th" => {
                    for c in h.children.borrow().iter() {
                        walk(c, out, quote);
                    }
                    if !out.line.trim().is_empty() && !out.line.ends_with(" · ") {
                        out.line.push_str(" · ");
                    }
                }
                "p" | "div" | "tr" | "table" | "ul" | "ol" | "center" | "hr" | "pre" | "dl" | "dd" | "dt" | "h5" | "h6" => {
                    out.flush(para);
                    for c in h.children.borrow().iter() {
                        walk(c, out, quote);
                    }
                    if out.line.ends_with(" · ") {
                        let n = out.line.len() - 3;
                        out.line.truncate(n);
                    }
                    out.flush(para);
                }
                _ => {
                    for c in h.children.borrow().iter() {
                        walk(c, out, quote);
                    }
                }
            }
        }
        _ => {
            for c in h.children.borrow().iter() {
                walk(c, out, quote);
            }
        }
    }
}

const READ_CSS: &str = "html,body{margin:0;padding:0;background:BG}\
.rv{width:WIDTHpx;box-sizing:border-box;padding:16px 20px;font-family:Literata,'DejaVu Serif',Georgia,serif;\
font-size:16px;line-height:1.65;color:FG;overflow-wrap:anywhere}\
.rv h2{font-size:21px;line-height:1.3;margin:18px 0 6px}.rv h3{font-size:17px;margin:14px 0 4px}\
.rv p{margin:0 0 10px}.rv blockquote{margin:0 0 10px;padding-left:12px;border-left:3px solid LINE;color:DIM}\
.rv a{color:LINK}.rv .img{color:DIM;font-size:13px}";

/// The reading view's page for the cleaned body.
pub fn page(cleaned_body: &str, dark: bool, width: u32) -> String {
    let dom = parse_document(RcDom::default(), ParseOpts::default())
        .from_utf8()
        .read_from(&mut cleaned_body.as_bytes())
        .unwrap();
    let mut out = Out::default();
    walk(&dom.document, &mut out, false);
    out.flush("p");
    let (bg, fg, dim, line, link) = if dark {
        ("#161a26", "#e7e9f0", "#a3a9bc", "#3a4157", "#8fb3ff")
    } else {
        ("#ffffff", "#1d2230", "#5d6478", "#d5d9e3", "#2f5bd3")
    };
    let css = READ_CSS.replace("BG", bg).replace("FG", fg).replace("DIM", dim).replace("LINE", line)
        .replace("LINK", link).replace("WIDTH", &width.to_string());
    format!("<!doctype html><html><head><meta charset=\"utf-8\"><style>{css}</style></head><body><div class=\"rv\">{}</div></body></html>", out.html)
}
