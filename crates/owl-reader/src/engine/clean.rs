//! The cleaning step every body goes through (decision 0003, "Always";
//! CONT-06 to CONT-12): ammonia for the structure, the CSS step for styles,
//! every URL a renderer could fetch rewritten. `cid:` images become `data:`
//! URLs from the parts the window sends; remote images stand as grey boxes
//! of their declared shape unless the window sent their bytes; links keep
//! their targets (never loaded here).
//!
//! Spike 4's `clean.rs`, reread and ported: ammonia's lists, the attribute
//! filter, comments stripped (MSO conditionals with them) hold. Added from
//! decision 0003: placeholders keep the declared aspect ratio; the remote
//! images are listed for the window; allowed ones come from the window's
//! bytes.

use std::borrow::Cow;
use std::collections::{HashMap, HashSet};
use std::io::Cursor;
use std::sync::{Arc, Mutex};

use ammonia::{Builder, UrlRelative};
use base64::Engine as _;

use super::css;
use crate::protocol::Theme;

/// The card's class: the mail's own selectors are scoped under it.
pub const SCOPE: &str = ".hm";

/// The grey of a remote image left out.
const PLACEHOLDER: [u8; 4] = [0xE3, 0xE6, 0xEE, 0xFF];

pub struct Cleaned {
    /// The mail's body, safe for an engine with no network.
    pub body: String,
    /// The mail's own stylesheets, filtered and scoped to the card.
    pub style: String,
    /// The mail declares its own dark styles (CONT-59).
    pub declares_dark: bool,
    /// The remote images left out, as the mail wrote their URLs.
    pub remote: Vec<String>,
}

fn data_url(mime: &str, bytes: &[u8]) -> String {
    format!(
        "data:{mime};base64,{}",
        base64::engine::general_purpose::STANDARD.encode(bytes)
    )
}

/// A raster image's type from its bytes; none for anything else (SVG
/// included: it could fetch).
fn sniff(bytes: &[u8]) -> Option<&'static str> {
    match bytes {
        [0x89, b'P', b'N', b'G', ..] => Some("image/png"),
        [0xFF, 0xD8, 0xFF, ..] => Some("image/jpeg"),
        [b'G', b'I', b'F', b'8', ..] => Some("image/gif"),
        [
            b'R',
            b'I',
            b'F',
            b'F',
            _,
            _,
            _,
            _,
            b'W',
            b'E',
            b'B',
            b'P',
            ..,
        ] => Some("image/webp"),
        _ => None,
    }
}

/// A grey PNG of the declared shape, small: `height:auto` then keeps the
/// ratio the mail declared at any width.
fn placeholder(width: Option<u32>, height: Option<u32>) -> String {
    // A width alone is a banner's, as a newsletter's hero most often is:
    // twice as wide as high.
    let (width, height) = match (width, height) {
        (Some(w), None) => (Some(w), Some((w / 2).max(1))),
        other => other,
    };
    let (w, h) = match (width, height) {
        (Some(w), Some(h)) if w > 0 && h > 0 => {
            let long = w.max(h) as f32;
            let k = (64.0 / long).min(1.0);
            (
                ((w as f32 * k).round() as u32).max(1),
                ((h as f32 * k).round() as u32).max(1),
            )
        }
        _ => (1, 1),
    };
    let pixels: Vec<u8> = PLACEHOLDER
        .iter()
        .copied()
        .cycle()
        .take((w * h * 4) as usize)
        .collect();
    let mut png = Vec::new();
    let written = image::RgbaImage::from_raw(w, h, pixels).map(|img| {
        img.write_to(&mut Cursor::new(&mut png), image::ImageFormat::Png)
            .is_ok()
    });
    if written != Some(true) {
        png.clear();
    }
    data_url("image/png", &png)
}

/// The `<style>` elements' text, wherever they are.
fn styles_of(raw: &str) -> Vec<&str> {
    let lower = raw.to_ascii_lowercase();
    let mut out = Vec::new();
    let mut at = 0;
    while let Some(open) = lower[at..].find("<style") {
        let open = at + open;
        let Some(gt) = lower[open..].find('>') else {
            break;
        };
        let start = open + gt + 1;
        let Some(close) = lower[start..].find("</style") else {
            break;
        };
        out.push(&raw[start..start + close]);
        at = start + close + 7;
    }
    out
}

fn dimension(value: Option<&str>) -> Option<u32> {
    value?
        .trim()
        .trim_end_matches("px")
        .parse::<f32>()
        .ok()
        .filter(|v| v.is_finite() && *v > 0.0 && *v < 100_000.0)
        .map(|v| v as u32)
}

/// Cleans a mail's HTML. `parts` are its own parts by Content-ID, `images`
/// the remote images the user allowed, by URL.
pub fn clean(
    raw: &str,
    parts: &HashMap<String, Vec<u8>>,
    images: &HashMap<String, Vec<u8>>,
) -> Cleaned {
    let lower = raw.to_ascii_lowercase();
    let declares_dark = lower.contains("prefers-color-scheme")
        || (lower.contains("color-scheme") && lower.contains("dark"));
    let style: String = styles_of(raw)
        .into_iter()
        .map(|s| css::filter_stylesheet(s, SCOPE))
        .collect();

    // An image's declared size is read before its `src` is rewritten:
    // ammonia filters attributes one at a time.
    let sizes = Arc::new(image_sizes(raw));
    let remote = Arc::new(Mutex::new(Vec::<String>::new()));
    let parts: HashMap<String, String> = parts
        .iter()
        .filter_map(|(cid, bytes)| Some((cid.clone(), data_url(sniff(bytes)?, bytes))))
        .collect();
    let allowed: HashMap<String, String> = images
        .iter()
        .filter_map(|(url, bytes)| Some((url.clone(), data_url(sniff(bytes)?, bytes))))
        .collect();
    let (remote_f, sizes_f) = (Arc::clone(&remote), Arc::clone(&sizes));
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
        .strip_comments(true)
        .attribute_filter(move |element, attribute, value| {
            let v = value.trim();
            let lv = v.to_ascii_lowercase();
            match (element, attribute) {
                (_, "style") => {
                    let kept = css::filter_declarations(value);
                    (!kept.is_empty()).then_some(Cow::Owned(kept))
                }
                ("img", "src") => {
                    let size = sizes_f.get(v).copied().unwrap_or((None, None));
                    if let Some(cid) = lv.strip_prefix("cid:") {
                        let found = parts.get(&v[4..]).or_else(|| parts.get(cid));
                        Some(Cow::Owned(
                            found
                                .cloned()
                                .unwrap_or_else(|| placeholder(size.0, size.1)),
                        ))
                    } else if lv.starts_with("data:image/") && !lv.starts_with("data:image/svg") {
                        Some(Cow::Borrowed(value))
                    } else if lv.starts_with("http:") || lv.starts_with("https:") {
                        if let Some(bytes) = allowed.get(v) {
                            return Some(Cow::Owned(bytes.clone()));
                        }
                        if let Ok(mut list) = remote_f.lock() {
                            list.push(v.to_owned());
                        }
                        Some(Cow::Owned(placeholder(size.0, size.1)))
                    } else {
                        Some(Cow::Owned(placeholder(size.0, size.1)))
                    }
                }
                ("a", "href") => {
                    let web = ["http:", "https:", "mailto:", "tel:"];
                    web.iter()
                        .any(|s| lv.starts_with(s))
                        .then_some(Cow::Borrowed(value))
                }
                (_, "background") => None,
                _ => Some(Cow::Borrowed(value)),
            }
        });
    let body = builder.clean(raw).to_string();
    drop(builder);
    let remote = remote.lock().map(|l| l.clone()).unwrap_or_default();
    Cleaned {
        body,
        style,
        declares_dark,
        remote,
    }
}

/// Each image's declared width and height, by its `src`. A light scan of
/// the raw text rather than a second parse: a wrong guess only shapes a
/// grey box.
fn image_sizes(raw: &str) -> HashMap<String, (Option<u32>, Option<u32>)> {
    // ASCII lowercasing keeps every byte where it was.
    let lower = raw.to_ascii_lowercase();
    let mut out = HashMap::new();
    let mut at = 0;
    while let Some(found) = lower[at..].find("<img") {
        let start = at + found + 4;
        let (attrs, used) = attributes(&raw[start..]);
        at = start + used.max(1);
        let get = |name: &str| {
            attrs
                .iter()
                .find(|(n, _)| n == name)
                .map(|(_, v)| v.as_str())
        };
        let Some(src) = get("src") else {
            continue;
        };
        let style = get("style").unwrap_or("").to_ascii_lowercase();
        let from_style = |prop: &str| {
            style.split(';').find_map(|d| {
                let (k, v) = d.split_once(':')?;
                (k.trim() == prop).then(|| dimension(Some(v)))?
            })
        };
        let w = dimension(get("width")).or_else(|| from_style("width"));
        let h = dimension(get("height")).or_else(|| from_style("height"));
        out.insert(entities(src.trim()), (w, h));
    }
    out
}

/// A tag's attributes up to its `>`, names lowercased, and the bytes read.
fn attributes(text: &str) -> (Vec<(String, String)>, usize) {
    let bytes = text.as_bytes();
    let mut attrs = Vec::new();
    let mut i = 0;
    let skip_space = |i: &mut usize| {
        while *i < bytes.len() && (bytes[*i].is_ascii_whitespace() || bytes[*i] == b'/') {
            *i += 1;
        }
    };
    loop {
        skip_space(&mut i);
        if i >= bytes.len() || bytes[i] == b'>' {
            return (attrs, (i + 1).min(bytes.len()));
        }
        let name_start = i;
        while i < bytes.len()
            && !matches!(bytes[i], b'=' | b'>' | b'/')
            && !bytes[i].is_ascii_whitespace()
        {
            i += 1;
        }
        let name = text[name_start..i].to_ascii_lowercase();
        while i < bytes.len() && bytes[i].is_ascii_whitespace() {
            i += 1;
        }
        let mut value = String::new();
        if i < bytes.len() && bytes[i] == b'=' {
            i += 1;
            while i < bytes.len() && bytes[i].is_ascii_whitespace() {
                i += 1;
            }
            if i < bytes.len() && (bytes[i] == b'"' || bytes[i] == b'\'') {
                let quote = bytes[i];
                let value_start = i + 1;
                i = value_start;
                while i < bytes.len() && bytes[i] != quote {
                    i += 1;
                }
                value = text[value_start..i].to_owned();
                i = (i + 1).min(bytes.len());
            } else {
                let value_start = i;
                while i < bytes.len() && bytes[i] != b'>' && !bytes[i].is_ascii_whitespace() {
                    i += 1;
                }
                value = text[value_start..i].to_owned();
            }
        }
        if !name.is_empty() {
            attrs.push((name, value));
        }
    }
}

/// The entities a URL attribute holds most often, decoded as the parser
/// decodes them for ammonia's filter.
fn entities(value: &str) -> String {
    value
        .replace("&quot;", "\"")
        .replace("&#39;", "'")
        .replace("&lt;", "<")
        .replace("&gt;", ">")
        .replace("&amp;", "&")
}

/// The page an HTML mail is drawn on: on a light "paper" card in both
/// themes (CONT-59), unless it declares its own dark styles, then in the
/// theme's colours; clipped to its card (CONT-12); images and tables never
/// wider than it (CONT-60). Around the card, the window's reading pane's
/// own colour (the mockup's `--paper`); the card's rim is its `--rim`.
pub fn page(cleaned: &Cleaned, theme: Theme) -> String {
    let (around, rim) = match theme {
        Theme::Light => ("#ffffff", "rgba(20,25,38,.09)"),
        Theme::Dark => ("#181d2b", "rgba(255,255,255,.07)"),
    };
    let card = match (cleaned.declares_dark, theme) {
        (true, Theme::Dark) => "background:transparent;color:#e7e9f0;".to_owned(),
        (false, Theme::Dark) => "background:#f7f7f5;color:#1d2230;".to_owned(),
        _ => "background:#ffffff;color:#1d2230;".to_owned(),
    };
    let card = format!("{card}border:1px solid {rim};border-radius:10px;");
    let scheme = if cleaned.declares_dark {
        "light dark"
    } else {
        "light"
    };
    format!(
        "<!doctype html><html><head><meta charset=\"utf-8\">\
         <meta name=\"color-scheme\" content=\"{scheme}\"><style>\
         html,body{{margin:0;padding:0;background:{around}}}\
         .hm{{{card}box-sizing:border-box;padding:16px;overflow:hidden;position:relative;\
         font-family:sans-serif;font-size:14px;line-height:1.4;overflow-wrap:anywhere}}\
         .hm img{{max-width:100%;height:auto}}.hm table{{max-width:100%}}\
         </style><style>{}</style></head><body><div class=\"hm\">{}</div></body></html>",
        cleaned.style, cleaned.body
    )
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn remote_images_are_listed_and_left_out() {
        let raw = "<p>Hi</p><img src=\"https://t.example/a.png\" width=\"600\" height=\"300\">\
                   <img src=\"cid:logo@x\"><img srcset=\"https://t.example/b.png 1x\">";
        let mut parts = HashMap::new();
        parts.insert("logo@x".to_owned(), b"\x89PNG\r\n\x1a\n....".to_vec());
        let c = clean(raw, &parts, &HashMap::new());
        assert_eq!(c.remote, vec!["https://t.example/a.png".to_owned()]);
        assert!(!c.body.contains("t.example"), "{}", c.body);
        assert!(
            c.body.contains("data:image/png;base64,iVBORw0KGgo"),
            "{}",
            c.body
        );
        let mut allowed = HashMap::new();
        allowed.insert(
            "https://t.example/a.png".to_owned(),
            b"\xFF\xD8\xFF\xE0....".to_vec(),
        );
        let c = clean(raw, &parts, &allowed);
        assert!(c.remote.is_empty());
        assert!(c.body.contains("data:image/jpeg"), "{}", c.body);
    }

    #[test]
    fn declared_sizes_are_read_from_the_tags() {
        let sizes = image_sizes(
            "<p><IMG Width=600 src='https://t.example/a.png?x=1&amp;y=2' height=\"300\"/>\
             <img alt=\"a > b\" style=\"width: 120px; height:40px\" src=\"cid:x\">",
        );
        assert_eq!(
            sizes.get("https://t.example/a.png?x=1&y=2"),
            Some(&(Some(600), Some(300)))
        );
        assert_eq!(sizes.get("cid:x"), Some(&(Some(120), Some(40))));
    }

    #[test]
    fn a_placeholder_keeps_the_declared_ratio() {
        let url = placeholder(Some(600), Some(300));
        let bytes = base64::engine::general_purpose::STANDARD
            .decode(url.trim_start_matches("data:image/png;base64,"))
            .unwrap();
        let img = image::load_from_memory(&bytes).unwrap();
        assert_eq!((img.width(), img.height()), (64, 32));
    }
}
