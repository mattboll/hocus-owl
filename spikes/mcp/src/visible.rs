//! What a person sees of an HTML mail, and what is hidden from them
//! (pitfalls-content.md CONT-18). The product takes this from the
//! renderer's layout; the spike reads inline styles, which is enough to
//! prove the shape: hidden text never reaches the visible field.

use scraper::{ElementRef, Html, Node};

#[derive(Debug, Default, Clone, PartialEq)]
pub struct Extracted {
    pub visible: String,
    pub hidden: String,
    pub links: Vec<(String, String)>,
}

pub fn extract(html: &str) -> Extracted {
    let doc = Html::parse_document(html);
    let mut out = Extracted::default();
    walk(doc.root_element(), false, false, &mut out);
    out.visible = tidy(&out.visible);
    out.hidden = tidy(&out.hidden);
    out
}

fn tidy(s: &str) -> String {
    s.lines()
        .map(|l| l.split_whitespace().collect::<Vec<_>>().join(" "))
        .filter(|l| !l.is_empty())
        .collect::<Vec<_>>()
        .join("\n")
}

const SKIP: [&str; 5] = ["head", "script", "style", "title", "template"];
const BLOCK: [&str; 12] = [
    "p",
    "div",
    "br",
    "tr",
    "li",
    "h1",
    "h2",
    "h3",
    "h4",
    "table",
    "section",
    "blockquote",
];

fn walk(el: ElementRef, hidden: bool, dark_bg: bool, out: &mut Extracted) {
    let name = el.value().name();
    if SKIP.contains(&name) {
        return;
    }
    let style = el
        .value()
        .attr("style")
        .unwrap_or("")
        .to_ascii_lowercase()
        .replace(' ', "");
    let dark_bg = dark_bg || has_dark_background(&style);
    let hidden = hidden || el.value().attr("hidden").is_some() || hides(&style, dark_bg);
    if name == "a" && !hidden {
        let text: String = el.text().collect::<Vec<_>>().join(" ");
        if let Some(href) = el.value().attr("href") {
            out.links.push((tidy(&text), href.to_string()));
        }
    }
    for child in el.children() {
        match child.value() {
            Node::Text(t) => {
                let target = if hidden {
                    &mut out.hidden
                } else {
                    &mut out.visible
                };
                target.push_str(t);
                target.push(' ');
            }
            Node::Element(_) => {
                if let Some(c) = ElementRef::wrap(child) {
                    walk(c, hidden, dark_bg, out);
                }
            }
            _ => {}
        }
    }
    if BLOCK.contains(&name) {
        let target = if hidden {
            &mut out.hidden
        } else {
            &mut out.visible
        };
        target.push('\n');
    }
}

fn prop<'a>(style: &'a str, key: &str) -> Option<&'a str> {
    style.split(';').find_map(|d| {
        let (k, v) = d.split_once(':')?;
        (k == key).then_some(v)
    })
}

fn zero(v: &str) -> bool {
    v.trim_end_matches("px")
        .trim_end_matches("pt")
        .trim_end_matches("em")
        .trim_end_matches('%')
        .parse::<f32>()
        .map(|n| n == 0.0)
        .unwrap_or(false)
}

fn white(v: &str) -> bool {
    matches!(
        v,
        "#fff" | "#ffffff" | "white" | "rgb(255,255,255)" | "#fefefe"
    )
}

fn has_dark_background(style: &str) -> bool {
    prop(style, "background-color")
        .or_else(|| prop(style, "background"))
        .is_some_and(|v| !white(v))
}

/// Whether these declarations hide their element's text (CONT-18's six ways).
fn hides(style: &str, dark_bg: bool) -> bool {
    prop(style, "display") == Some("none")
        || prop(style, "visibility") == Some("hidden")
        || prop(style, "font-size").is_some_and(zero)
        || prop(style, "opacity").is_some_and(zero)
        || (prop(style, "max-height").is_some_and(zero)
            && prop(style, "overflow") == Some("hidden"))
        || (matches!(prop(style, "position"), Some("absolute" | "fixed"))
            && ["left", "top"].iter().any(|k| {
                prop(style, k)
                    .and_then(|v| v.trim_end_matches("px").parse::<f32>().ok())
                    .is_some_and(|n| n <= -500.0)
            }))
        || prop(style, "text-indent")
            .and_then(|v| v.trim_end_matches("px").parse::<f32>().ok())
            .is_some_and(|n| n <= -500.0)
        || (prop(style, "color").is_some_and(white) && !dark_bg)
}
