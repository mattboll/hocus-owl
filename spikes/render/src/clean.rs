//! The one cleaning step every engine gets (decision 0003, "Always"):
//! ammonia for the structure, our CSS step for styles, every URL a renderer
//! could fetch rewritten. Remote images stand as grey boxes of their size,
//! so a newsletter's layout holds while its images stay off; `cid:` parts
//! become `data:` URLs from the message's own bytes.

use crate::css;
use ammonia::{Builder, UrlRelative};
use base64::Engine as _;
use std::borrow::Cow;
use std::collections::{HashMap, HashSet};
use std::sync::{Arc, Mutex};

pub const SCOPE: &str = ".hm";

pub struct Cleaned {
    /// The mail's body, safe to hand to a renderer with no network.
    pub body: String,
    /// The mail's own stylesheets, filtered and scoped to `.hm`.
    pub style: String,
    /// The mail declares its own dark styles (CONT-59).
    pub declares_dark: bool,
    /// What was removed, for the report.
    pub dropped: Vec<String>,
}

/// A 1×1 light grey PNG, stretched to a remote image's declared size.
fn grey_box() -> String {
    let mut out = Vec::new();
    {
        let mut enc = png::Encoder::new(&mut out, 1, 1);
        enc.set_color(png::ColorType::Rgba);
        enc.set_depth(png::BitDepth::Eight);
        let mut w = enc.write_header().unwrap();
        w.write_image_data(&[0xE3, 0xE6, 0xEE, 0xFF]).unwrap();
    }
    format!("data:image/png;base64,{}", base64::engine::general_purpose::STANDARD.encode(out))
}

fn sniff(bytes: &[u8]) -> &'static str {
    match bytes {
        [0x89, b'P', b'N', b'G', ..] => "image/png",
        [0xFF, 0xD8, ..] => "image/jpeg",
        [b'G', b'I', b'F', ..] => "image/gif",
        _ => "application/octet-stream",
    }
}

fn styles_of(raw: &str) -> Vec<String> {
    let lower = raw.to_ascii_lowercase();
    let mut out = Vec::new();
    let mut at = 0;
    while let Some(open) = lower[at..].find("<style") {
        let open = at + open;
        let Some(gt) = lower[open..].find('>') else { break };
        let start = open + gt + 1;
        let Some(close) = lower[start..].find("</style") else { break };
        out.push(raw[start..start + close].to_string());
        at = start + close + 7;
    }
    out
}

pub fn clean(raw: &str, parts: &HashMap<String, Vec<u8>>) -> Cleaned {
    let lower = raw.to_ascii_lowercase();
    let declares_dark = lower.contains("prefers-color-scheme")
        || (lower.contains("color-scheme") && lower.contains("dark"));
    let dropped = Arc::new(Mutex::new(Vec::<String>::new()));

    let mut style = String::new();
    {
        let mut d = dropped.lock().unwrap();
        for s in styles_of(raw) {
            style.push_str(&css::filter_stylesheet(&s, SCOPE, &mut d));
        }
    }

    let grey = grey_box();
    let parts: HashMap<String, String> = parts
        .iter()
        .map(|(k, v)| {
            (k.clone(), format!("data:{};base64,{}", sniff(v), base64::engine::general_purpose::STANDARD.encode(v)))
        })
        .collect();
    let dropped_f = Arc::clone(&dropped);
    let mut b = Builder::default();
    b.add_tags(&["center", "font", "span", "div", "table", "thead", "tbody", "tfoot", "tr", "td", "th",
        "caption", "colgroup", "col", "img", "hr", "big", "small", "u", "s", "strike", "sup", "sub", "h1",
        "h2", "h3", "h4", "h5", "h6", "blockquote", "pre", "code", "ul", "ol", "li", "dl", "dt", "dd"])
        .add_generic_attributes(&["style", "class", "align", "valign", "width", "height", "bgcolor",
            "border", "cellpadding", "cellspacing", "color", "face", "size", "dir", "lang", "colspan",
            "rowspan", "nowrap"])
        .add_tag_attributes("img", &["src", "alt", "width", "height"])
        .add_tag_attributes("a", &["href"])
        .url_schemes(HashSet::from(["http", "https", "mailto", "tel", "cid", "data"]))
        .url_relative(UrlRelative::Deny)
        .add_clean_content_tags(&["title", "form", "iframe", "object", "embed", "audio", "video",
            "svg", "math", "noscript", "xml"])
        .strip_comments(true)
        .attribute_filter(move |element, attribute, value| {
            let mut d = dropped_f.lock().unwrap();
            let v = value.trim();
            let lv = v.to_ascii_lowercase();
            match (element, attribute) {
                (_, "style") => {
                    let f = css::filter_declarations(value, &mut d);
                    (!f.is_empty()).then(|| Cow::Owned(f))
                }
                ("img", "src") => {
                    if let Some(id) = lv.strip_prefix("cid:") {
                        match parts.get(&v[4..]).or_else(|| parts.get(id)) {
                            Some(data) => Some(Cow::Owned(data.clone())),
                            None => {
                                d.push(format!("cid: part missing: {v}"));
                                Some(Cow::Owned(grey.clone()))
                            }
                        }
                    } else if lv.starts_with("data:image/") && !lv.starts_with("data:image/svg") {
                        Some(Cow::Borrowed(value))
                    } else {
                        d.push(format!("remote image: {v}"));
                        Some(Cow::Owned(grey.clone()))
                    }
                }
                ("a", "href") => {
                    if lv.starts_with("http:") || lv.starts_with("https:") || lv.starts_with("mailto:") || lv.starts_with("tel:") {
                        Some(Cow::Borrowed(value))
                    } else {
                        d.push(format!("link scheme: {v}"));
                        None
                    }
                }
                (_, "background") => None,
                _ => Some(Cow::Borrowed(value)),
            }
        });
    let body = b.clean(raw).to_string();
    drop(b);
    let dropped = Arc::try_unwrap(dropped).map(|m| m.into_inner().unwrap()).unwrap_or_default();
    Cleaned { body, style, declares_dark, dropped }
}

#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub enum Theme {
    Light,
    Dark,
}

/// The page a renderer draws: the mail on its "paper" card inside the
/// client's background, clipped to its box (CONT-12). By default the card
/// stays light in the dark theme (CONT-59); a mail that declares its own
/// dark styles gets them, on no card colour of ours.
pub fn page(c: &Cleaned, theme: Theme, width: u32) -> String {
    let ui_bg = match theme {
        Theme::Light => "#f4f5f8",
        Theme::Dark => "#161a26",
    };
    let card = if c.declares_dark {
        match theme {
            Theme::Light => "background:#ffffff;color:#1d2230;",
            Theme::Dark => "background:transparent;color:#e7e9f0;",
        }
    } else {
        "background:#ffffff;color:#1d2230;"
    };
    let scheme = if c.declares_dark { "light dark" } else { "light" };
    format!(
        "<!doctype html><html><head><meta charset=\"utf-8\"><meta name=\"color-scheme\" content=\"{scheme}\">\
<style>html,body{{margin:0;padding:0;background:{ui_bg}}}\
.hm{{{card}width:{width}px;box-sizing:border-box;padding:16px;overflow:hidden;position:relative;\
font-family:sans-serif;font-size:14px;line-height:1.4;overflow-wrap:anywhere}}\
.hm img{{max-width:100%}}.hm img:not([src=\"{grey}\"]){{height:auto}}\
.hm table{{max-width:100%}}</style>\
<style>{}</style></head><body><div class=\"hm\">{}</div></body></html>",
        c.style, c.body, grey = grey_box()
    )
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn remote_vectors_leave_nothing_fetchable() {
        let raw = std::fs::read_to_string(concat!(env!("CARGO_MANIFEST_DIR"), "/corpus/ours/20-remote-vectors.html")).unwrap();
        let c = clean(&raw, &HashMap::new());
        let page = page(&c, Theme::Light, 656);
        // Links may point anywhere (they are never loaded); nothing else may.
        let without_links: String = {
            let mut s = page.clone();
            while let Some(i) = s.find("href=\"") {
                let end = s[i + 6..].find('"').map(|e| i + 6 + e + 1).unwrap_or(s.len());
                s.replace_range(i..end, "");
            }
            s
        };
        assert!(!without_links.contains("127.0.0.1"), "{without_links}");
        assert!(!without_links.contains("tracker.example"), "{without_links}");
        assert!(!page.contains("ping="), "{page}");
    }
}
