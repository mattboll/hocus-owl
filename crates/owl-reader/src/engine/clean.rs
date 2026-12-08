//! The cleaning step every body goes through (decision 0003, "Always";
//! CONT-06 to CONT-12): the sanitizer (`owl-sanitize`: ammonia's lists,
//! the CSS step), every URL a renderer could fetch rewritten. `cid:` images become `data:`
//! URLs from the parts the window sends; remote images stand as grey boxes
//! of their declared shape unless the window sent their bytes, and so do
//! backgrounds' `url()`s (inline or in a `<style>`), dropped unless sent;
//! links keep their targets (never loaded here).
//!
//! Spike 4's `clean.rs`, reread and ported: ammonia's lists, the attribute
//! filter, comments stripped (MSO conditionals with them) hold. Added from
//! decision 0003: placeholders keep the declared aspect ratio; the remote
//! images are listed for the window; allowed ones come from the window's
//! bytes.

use std::borrow::Cow;
use std::collections::HashMap;
use std::io::Cursor;
use std::sync::{Arc, Mutex};

use base64::Engine as _;

use super::colour::{self, Rgba};
use super::fold;
use super::quirks::{self, Mode};
use super::sort::{Facts, Kind, Paint, Palette};
use crate::protocol::{MEASURE, Theme};
use owl_sanitize::{self as sanitize, css};

/// The card's class: the mail's own selectors are scoped under it.
pub const SCOPE: &str = ".hm";

/// A remote image's placeholder ends `#owl-remote-<n>`, `n` its place in
/// [`Cleaned::remote`]: the fold finds those of a folded history, which
/// are not fetched until it unfolds (smoothness.md, section 6.3).
pub const REMOTE_MARK: &str = "owl-remote-";
/// An inline style's remote backgrounds, by their places in
/// [`Cleaned::remote`]: a custom property, which draws nothing.
pub const STYLE_MARK: &str = "--owl-remote";

/// The grey of a remote image left out.
const PLACEHOLDER: [u8; 4] = [0xE3, 0xE6, 0xEE, 0xFF];
/// An image's pixels, at most: Blitz decodes each whole, in a process
/// limited to 2 GiB; one beyond is left out and said, never half drawn.
const MOST_PIXELS: u64 = 40_000_000;

pub struct Cleaned {
    /// The mail's body, safe for an engine with no network.
    pub body: String,
    /// The mail's own stylesheets, filtered and scoped to the card.
    pub style: String,
    /// What it is, for its colours (CONT-59).
    pub kind: Kind,
    /// Its `<body>`'s own colours and style, which the fragment loses.
    pub own: Own,
    /// The remote images left out, as the mail wrote their URLs.
    pub remote: Vec<String>,
    /// The mode its doctype puts a browser in.
    pub mode: Mode,
}

/// A mail's `<body>`'s own `bgcolor`, `text`, `link` and `style`: put on
/// the card's box.
#[derive(Debug, Default)]
pub struct Own {
    pub bgcolor: Option<Rgba>,
    pub text: Option<Rgba>,
    pub link: Option<Rgba>,
    /// Filtered, without what would move or open the card's box.
    pub style: String,
}

/// What a body's `style` may not set on the card: its box, its clip.
const BOX: &[&str] = &[
    "margin",
    "margin-top",
    "margin-right",
    "margin-bottom",
    "margin-left",
    "padding",
    "padding-top",
    "padding-right",
    "padding-bottom",
    "padding-left",
    "border",
    "border-top",
    "border-right",
    "border-bottom",
    "border-left",
    "border-color",
    "border-style",
    "border-width",
    "border-radius",
    "width",
    "height",
    "min-width",
    "max-width",
    "min-height",
    "max-height",
    "display",
    "float",
    "clear",
    "position",
    "top",
    "right",
    "bottom",
    "left",
    "z-index",
    "overflow",
    "overflow-x",
    "overflow-y",
    "box-sizing",
    "visibility",
    "opacity",
];

fn data_url(mime: &str, bytes: &[u8]) -> String {
    format!(
        "data:{mime};base64,{}",
        base64::engine::general_purpose::STANDARD.encode(bytes)
    )
}

/// A raster image's type from its bytes; none for anything else (SVG
/// included: it could fetch), for a head that does not read, or for one
/// of more pixels than [`MOST_PIXELS`].
fn sniff(bytes: &[u8]) -> Option<&'static str> {
    let mime = magic(bytes)?;
    let (w, h) = image::ImageReader::new(Cursor::new(bytes))
        .with_guessed_format()
        .ok()?
        .into_dimensions()
        .ok()?;
    (w > 0 && h > 0 && u64::from(w) * u64::from(h) <= MOST_PIXELS).then_some(mime)
}

/// The type its first bytes name.
fn magic(bytes: &[u8]) -> Option<&'static str> {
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
    let remote = Arc::new(Mutex::new(Vec::<String>::new()));
    let allowed: HashMap<String, String> = images
        .iter()
        .filter_map(|(url, bytes)| Some((url.clone(), data_url(sniff(bytes)?, bytes))))
        .collect();
    let allowed = Arc::new(allowed);
    // A background's remote image: its bytes, or listed for the window.
    let background = {
        let (remote, allowed) = (Arc::clone(&remote), Arc::clone(&allowed));
        move |url: &str| -> Option<String> {
            let found = allowed.get(url).cloned();
            if found.is_none()
                && let Ok(mut list) = remote.lock()
            {
                list.push(url.to_owned());
            }
            found
        }
    };
    let style: String = styles_of(raw)
        .into_iter()
        .map(|s| css::filter_stylesheet_with(s, SCOPE, &mut background.clone()))
        .collect();
    let mut facts = Facts::default();
    facts.sheet(&style);
    for scheme in metas(raw) {
        facts.scheme(&scheme);
    }
    let own = body_own(raw, &mut facts);

    // An image's declared size is read before its `src` is rewritten:
    // ammonia filters attributes one at a time.
    let sizes = Arc::new(image_sizes(raw));
    let parts: HashMap<String, String> = parts
        .iter()
        .filter_map(|(cid, bytes)| Some((cid.clone(), data_url(sniff(bytes)?, bytes))))
        .collect();
    // Each attribute as it is kept, read for the sort.
    let read = Arc::new(Mutex::new(facts));
    let (remote_f, sizes_f, read_f) = (Arc::clone(&remote), Arc::clone(&sizes), Arc::clone(&read));
    let mut builder = sanitize::builder();
    builder.attribute_filter(move |element, attribute, value| {
        let v = value.trim();
        let lv = v.to_ascii_lowercase();
        match (element, attribute) {
            (_, "style") => {
                let listed = || remote_f.lock().map(|l| l.len()).unwrap_or(0);
                let before = listed();
                let mut kept = css::filter_declarations_with(value, &mut background.clone());
                if let Ok(mut facts) = read_f.lock() {
                    for (name, value) in css::declarations(&kept) {
                        facts.declaration(&name, value);
                    }
                }
                let marks: Vec<String> = (before..listed()).map(|n| n.to_string()).collect();
                if !marks.is_empty() {
                    kept = format!("{kept};{STYLE_MARK}:{}", marks.join(" "));
                }
                (!kept.is_empty()).then_some(Cow::Owned(kept))
            }
            (_, "bgcolor") => {
                if let Ok(mut facts) = read_f.lock() {
                    facts.bgcolor(value);
                }
                Some(Cow::Borrowed(value))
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
                    let grey = placeholder(size.0, size.1);
                    let Ok(mut list) = remote_f.lock() else {
                        return Some(Cow::Owned(grey));
                    };
                    list.push(v.to_owned());
                    Some(Cow::Owned(format!(
                        "{grey}#{REMOTE_MARK}{}",
                        list.len() - 1
                    )))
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
            // Kept only as the quote markers the fold reads (CONT-33):
            // a mail's other ids and types stay out.
            ("div", "id") => (v == fold::OUTLOOK_REPLY).then_some(Cow::Borrowed(value)),
            ("blockquote", "type") => (lv == "cite").then_some(Cow::Borrowed(value)),
            _ => Some(Cow::Borrowed(value)),
        }
    });
    builder
        .add_tag_attributes("div", &["id"])
        .add_tag_attributes("blockquote", &["type"]);
    let body = builder.clean(raw).to_string();
    drop(builder);
    let remote = remote.lock().map(|l| l.clone()).unwrap_or_default();
    let kind = read.lock().map(|f| f.kind()).unwrap_or(Kind::Designed);
    Cleaned {
        body,
        style,
        kind,
        own,
        remote,
        mode: quirks::mode(raw),
    }
}

/// The `color-scheme` the mail's `<meta>` declare (Apple's older
/// `supported-color-schemes` with them).
fn metas(raw: &str) -> Vec<String> {
    let lower = raw.to_ascii_lowercase();
    let mut out = Vec::new();
    let mut at = 0;
    while let Some(found) = lower[at..].find("<meta") {
        let start = at + found + 5;
        let (attrs, used) = attributes(&raw[start..]);
        at = start + used.max(1);
        let get = |name: &str| attrs.iter().find(|(n, _)| n == name).map(|(_, v)| v);
        let named = get("name").map(|n| n.trim().to_ascii_lowercase());
        if matches!(
            named.as_deref(),
            Some("color-scheme" | "supported-color-schemes")
        ) && let Some(content) = get("content")
        {
            out.push(content.clone());
        }
    }
    out
}

/// The `<body>`'s own colours and style, which the fragment the sanitizer
/// keeps loses; read for the sort too.
fn body_own(raw: &str, facts: &mut Facts) -> Own {
    let lower = raw.to_ascii_lowercase();
    let Some(found) = lower.find("<body") else {
        return Own::default();
    };
    let rest = &raw[found + 5..];
    if !rest.starts_with(|c: char| c.is_ascii_whitespace() || c == '>' || c == '/') {
        return Own::default();
    }
    let (attrs, _) = attributes(rest);
    let get = |name: &str| {
        attrs
            .iter()
            .find(|(n, _)| n == name)
            .map(|(_, v)| entities(v))
    };
    let colour = |name: &str| get(name).as_deref().and_then(colour::attribute);
    if let Some(bgcolor) = get("bgcolor") {
        facts.bgcolor(&bgcolor);
    }
    let style = get("style")
        .map(|s| css::filter_declarations_except(&s, BOX))
        .unwrap_or_default();
    for (name, value) in css::declarations(&style) {
        facts.declaration(&name, value);
    }
    Own {
        bgcolor: colour("bgcolor"),
        text: colour("text"),
        link: colour("link"),
        style,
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

/// The theme's colours around a mail: the reading pane's (the mockup's
/// `--paper`), its text, its links.
fn colours(theme: Theme) -> (Rgba, Rgba, &'static str) {
    match theme {
        Theme::Light => (colour::WHITE, Rgba::rgb8(0x1d, 0x22, 0x30), "#2f5bd3"),
        Theme::Dark => (DARK.background, DARK.text, "#8fb3ff"),
    }
}

/// The dark theme's page and text.
pub const DARK: Palette = Palette {
    background: Rgba::rgb8(0x18, 0x1d, 0x2b),
    text: Rgba::rgb8(0xe7, 0xe9, 0xf0),
};

/// The engine's own grey for an `<hr>`.
const HR: Rgba = Rgba::rgb8(0x80, 0x80, 0x80);

/// The page an HTML mail is drawn on, as its kind says (section 6,
/// "Colours"; CONT-59). Dark styles and designed mail on a card: paper in
/// both themes, but a mail's dark styles in the dark theme; its rim the
/// mockup's `--rim`. Text mail on the pane, within plain mail's margins,
/// in the theme's colours where it sets none, its own kept at their
/// contrast in the dark theme, its images on the white they were made
/// for. Its `<body>`'s colours where its `<body>` put them; clipped to its
/// box (CONT-12); `table align=center` centred, as HTML says and Blitz
/// does not. Images and tables never wider than the body (CONT-60); text
/// mail's only from the body's whole `width` on: under it, what is wider
/// than text's measure widens the page.
pub fn page(cleaned: &Cleaned, theme: Theme, width: u32) -> String {
    let (around, fg, link) = colours(theme);
    let rim = match theme {
        Theme::Light => "rgba(20,25,38,.09)",
        Theme::Dark => "rgba(255,255,255,.07)",
    };
    let kind = cleaned.kind;
    let paint = match (kind, theme) {
        (Kind::Text, Theme::Dark) => Paint::Dark(DARK),
        _ => Paint::AsAuthored,
    };
    let card = match (kind, theme) {
        (Kind::Text, _) => format!(
            "background:transparent;color:{};padding:16px 20px;",
            fg.css()
        ),
        (Kind::DarkStyles, Theme::Dark) => format!(
            "background:transparent;color:{};border:1px solid {rim};border-radius:10px;padding:8px;",
            DARK.text.css()
        ),
        (Kind::Designed, Theme::Dark) => format!(
            "background:#f7f7f5;color:#1d2230;border:1px solid {rim};border-radius:10px;padding:8px;"
        ),
        _ => format!(
            "background:#ffffff;color:#1d2230;border:1px solid {rim};border-radius:10px;padding:8px;"
        ),
    };
    let fit = ".hm img{max-width:100%}.hm table{max-width:100%}";
    let fit = if kind == Kind::Text && width > MEASURE {
        format!("@media (min-width:{}px){{{fit}}}", width as f32 - 0.5)
    } else {
        fit.to_owned()
    };
    let mut rules = String::new();
    if kind == Kind::Text {
        rules.push_str(&format!(".hm a{{color:{link}}}"));
    }
    if let Paint::Dark(_) = paint {
        rules.push_str(&format!(
            ".hm img{{background:#ffffff}}.hm hr{{color:{}}}",
            paint.colour(HR).css()
        ));
    }
    // The body's attributes, as hints: the mail's own rules still win.
    let own = &cleaned.own;
    let mut hints = String::new();
    if let Some(bg) = own
        .bgcolor
        .filter(|c| !(c.is_white() && kind == Kind::Text))
    {
        hints.push_str(&format!("background-color:{};", bg.css()));
    }
    if let Some(text) = own.text {
        hints.push_str(&format!("color:{};", paint.colour(text).css()));
    }
    if !hints.is_empty() {
        rules.push_str(&format!(".hm{{{hints}}}"));
    }
    if let Some(l) = own.link {
        rules.push_str(&format!(".hm a{{color:{}}}", paint.colour(l).css()));
    }
    if cleaned.mode == Mode::Quirks {
        rules.push_str(quirks::TABLES);
    }
    let scheme = match (kind, theme) {
        (Kind::DarkStyles, _) => "light dark",
        (Kind::Text, Theme::Dark) => "dark",
        _ => "light",
    };
    let inline = paint.declarations(&own.style);
    let inline = if inline.is_empty() {
        String::new()
    } else {
        format!(
            " style=\"{}\"",
            inline.replace('&', "&amp;").replace('"', "&quot;")
        )
    };
    format!(
        "<!doctype html><html><head><meta charset=\"utf-8\">\
         <meta name=\"color-scheme\" content=\"{scheme}\"><style>\
         html,body{{margin:0;padding:0;background:{around}}}\
         .hm{{{card}box-sizing:border-box;overflow:hidden;position:relative;\
         font-family:sans-serif;font-size:16px;line-height:normal;overflow-wrap:anywhere}}\
         .hm img{{height:auto}}{fit}\
         .hm table[align=\"center\" i]{{margin-left:auto;margin-right:auto}}{rules}\
         </style><style>{}</style></head><body><div class=\"hm\"{inline}>{}</div></body></html>",
        paint.sheet(&cleaned.style),
        paint.body(&cleaned.body),
        around = around.css(),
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
        parts.insert("logo@x".to_owned(), picture(image::ImageFormat::Png));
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
            picture(image::ImageFormat::Jpeg),
        );
        let c = clean(raw, &parts, &allowed);
        assert!(c.remote.is_empty());
        assert!(c.body.contains("data:image/jpeg"), "{}", c.body);
    }

    /// A 3×2 image in `format`.
    fn picture(format: image::ImageFormat) -> Vec<u8> {
        let mut out = Vec::new();
        image::RgbImage::from_pixel(3, 2, image::Rgb([200, 120, 40]))
            .write_to(&mut Cursor::new(&mut out), format)
            .unwrap();
        out
    }

    #[test]
    fn backgrounds_are_listed_and_come_with_their_bytes() {
        let raw = "<style>.hero{background-image:url(https://img.example.com/hero.png)}</style>\
                   <table><tr><td class=\"hero\" style=\"color:#333;\
                   background:#0b3d5c url('https://img.example.com/band.jpg') no-repeat\">\
                   Hi</td></tr></table>";
        let c = clean(raw, &HashMap::new(), &HashMap::new());
        assert_eq!(
            c.remote,
            [
                "https://img.example.com/hero.png",
                "https://img.example.com/band.jpg"
            ]
        );
        assert!(!c.body.contains("example.com") && !c.style.contains("example.com"));
        let allowed = HashMap::from([
            (
                "https://img.example.com/hero.png".to_owned(),
                picture(image::ImageFormat::Png),
            ),
            (
                "https://img.example.com/band.jpg".to_owned(),
                picture(image::ImageFormat::Jpeg),
            ),
        ]);
        let c = clean(raw, &HashMap::new(), &allowed);
        assert!(c.remote.is_empty(), "{:?}", c.remote);
        assert!(
            c.style.contains("url(\"data:image/png;base64,"),
            "{}",
            c.style
        );
        assert!(
            c.body.contains("url(&quot;data:image/jpeg;base64,"),
            "{}",
            c.body
        );
    }

    #[test]
    fn an_answer_that_is_not_a_drawable_image_stays_out() {
        let raw = "<img src=\"https://img.example.com/a.png\">\
                   <img src=\"https://img.example.com/b.png\">\
                   <img src=\"https://img.example.com/c.avif\">";
        let allowed = HashMap::from([
            // A page where an image was asked; the head of a PNG and no
            // more; a type the reader does not decode.
            (
                "https://img.example.com/a.png".to_owned(),
                b"<html><body>Not found</body></html>".to_vec(),
            ),
            (
                "https://img.example.com/b.png".to_owned(),
                b"\x89PNG\r\n\x1a\n....".to_vec(),
            ),
            (
                "https://img.example.com/c.avif".to_owned(),
                b"\0\0\0\x1cftypavif".to_vec(),
            ),
        ]);
        let c = clean(raw, &HashMap::new(), &allowed);
        assert_eq!(c.remote.len(), 3, "{:?}", c.remote);
        assert!(!c.body.contains("example.com"));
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
