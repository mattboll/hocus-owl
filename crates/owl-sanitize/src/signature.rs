//! A signature's HTML (richer-writing.md, sections 2.4 and 2.6): the
//! reader's lists with the quote's rules and a signature's own (no form,
//! script, event attribute, frame, `meta` or `base`, CONT-08; links
//! `http`, `https` and `mailto` only, CONT-14; a short CSS allowlist),
//! what was removed counted for the words, the remote images named, and
//! the plain-text version the plain part carries.
//!
//! What is kept is always the output of [`builder`]'s `clean`, never a
//! string edited after it (CONT-10): [`keep`] runs the whole cleaning
//! again with the images' new sources.

use std::borrow::Cow;
use std::cell::RefCell;

use html5ever::tokenizer::states::RawKind;
use html5ever::tokenizer::{
    BufferQueue, TagKind, Token, TokenSink, TokenSinkResult, Tokenizer, TokenizerOpts,
};

use crate::{builder, css};

/// Gmail's own limit for a signature, in characters.
pub const MAX_HTML: usize = 10_000;

/// What the cleaning took out of a pasted or imported signature, by kind:
/// the words say each count before anything is kept (section 2.3).
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct Removed {
    pub scripts: usize,
    pub forms: usize,
    /// `iframe`, `object`, `embed`, `frame`, `applet`, `svg`, `math`,
    /// `audio`, `video`.
    pub frames: usize,
    /// `on…` attributes.
    pub events: usize,
    /// `<style>` and `<link>`.
    pub styles: usize,
    /// `<meta>` and `<base>`.
    pub metas: usize,
    /// Links to anything but `http`, `https` or `mailto` (`javascript:`).
    pub links: usize,
    /// Images of another kind than PNG, JPEG or GIF, or without a source
    /// that can be embedded: left as their `alt` text.
    pub images: usize,
}

impl Removed {
    pub fn is_empty(&self) -> bool {
        *self == Removed::default()
    }
}

/// An image the signature names on another server: named, never fetched
/// before the user keeps it (sections 2.2 and 2.7).
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Remote {
    /// As written in the HTML.
    pub url: String,
    /// Its file name, the URL's last segment ("logo.png"), for the words.
    pub name: String,
    /// "cdn.example".
    pub host: String,
}

/// A signature's HTML cleaned for the preview: images `cid:`, `data:`
/// (PNG, JPEG, GIF) and `https` still named by their source, the last
/// listed in `remote`.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Cleaned {
    pub html: String,
    pub removed: Removed,
    pub remote: Vec<Remote>,
}

/// Why a signature is refused before anything is kept.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum TooLong {
    Html { chars: usize },
}

/// `raw` cleaned; refused over [`MAX_HTML`] characters.
pub fn clean(raw: &str) -> Result<Cleaned, TooLong> {
    let chars = raw.chars().count();
    if chars > MAX_HTML {
        return Err(TooLong::Html { chars });
    }
    let mut removed = count(raw);
    let mut remote = Vec::new();
    let html = run(raw, &|src| match source(src) {
        Source::Cid | Source::Data => Some(src.to_owned()),
        Source::Remote => Some(src.to_owned()),
        Source::Other => None,
    });
    // Named from the cleaned HTML: only what survives is offered.
    for src in image_sources(&html) {
        if source(&src) == Source::Remote && !remote.iter().any(|r: &Remote| r.url == src) {
            remote.push(remote_of(&src));
        }
    }
    removed.images = image_sources(raw)
        .iter()
        .filter(|s| source(s) == Source::Other)
        .count();
    Ok(Cleaned {
        html,
        removed,
        remote,
    })
}

/// The HTML kept: cleaned again with each image's source given by `cid`
/// (an image's source as [`clean`] left it, to its `cid:…` reference, or
/// `None` to leave the image out as its `alt` text; a `cid:` source it
/// gives `None` stays as it is). Every image left is a `cid:` one.
pub fn keep(cleaned: &str, cid: &dyn Fn(&str) -> Option<String>) -> String {
    run(cleaned, &|src| {
        // A `cid:` source the caller renames ("Image…"'s file, named by
        // the window before its bytes have a hash) takes its new name.
        let to = cid(src).or_else(|| (source(src) == Source::Cid).then(|| src.to_owned()));
        to.filter(|t| source(t) == Source::Cid)
    })
}

/// The cleaned HTML, cleaned again with each image's source given by
/// `to` (`None` leaves the image out as its `alt` text): a `cid:` image
/// shown from its part as `data:` in a preview. A source [`clean`] would
/// not keep is left out too.
pub fn resolve(cleaned: &str, to: &dyn Fn(&str) -> Option<String>) -> String {
    run(cleaned, &|src| {
        to(src).filter(|t| source(t) != Source::Other)
    })
}

/// Every `<img>`'s source, in order, as the tokenizer reads them.
pub fn image_sources(html: &str) -> Vec<String> {
    let sink = Scan::default();
    tokenize(html, &sink);
    sink.images.into_inner()
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum Source {
    Cid,
    Data,
    Remote,
    Other,
}

fn source(src: &str) -> Source {
    let lower = src.trim().to_ascii_lowercase();
    if lower.starts_with("cid:") {
        Source::Cid
    } else if ["data:image/png", "data:image/jpeg", "data:image/gif"]
        .iter()
        .any(|p| lower.starts_with(p))
    {
        Source::Data
    } else if lower.starts_with("https://") || lower.starts_with("http://") {
        Source::Remote
    } else {
        Source::Other
    }
}

fn remote_of(url: &str) -> Remote {
    let rest = url.split_once("://").map_or(url, |(_, r)| r);
    let (host, path) = rest.split_once('/').unwrap_or((rest, ""));
    let host = host.rsplit('@').next().unwrap_or(host);
    let host = host.split(':').next().unwrap_or(host).to_ascii_lowercase();
    let path = path.split(['?', '#']).next().unwrap_or("");
    let name = path.rsplit('/').find(|s| !s.is_empty()).unwrap_or("image");
    Remote {
        url: url.to_owned(),
        name: name.to_owned(),
        host,
    }
}

/// The quote's rules plus a signature's, images through `image`.
fn run(raw: &str, image: &dyn Fn(&str) -> Option<String>) -> String {
    // The filter must own what it reads: each source's fate, decided now.
    let images: std::collections::HashMap<String, Option<String>> = image_sources(raw)
        .into_iter()
        .map(|src| {
            let to = image(&src);
            (src, to)
        })
        .collect();
    let mut builder = builder();
    // Not in a signature: what could post, fetch or restyle the reader.
    builder.rm_tags(["center", "font"].iter().copied());
    builder.add_clean_content_tags(&["frame", "applet"]);
    builder.attribute_filter(move |element, attribute, value| {
        let lower = value.trim().to_ascii_lowercase();
        match (element, attribute) {
            (_, "style") => {
                let kept = style(value, element == "img");
                (!kept.is_empty()).then_some(Cow::Owned(kept))
            }
            ("img", "src") => images.get(value.trim()).cloned().flatten().map(Cow::Owned),
            ("a", "href") => ["http:", "https:", "mailto:"]
                .iter()
                .any(|s| lower.starts_with(s))
                .then_some(Cow::Borrowed(value)),
            // Gmail's markers belong to its quote and to our own block.
            (_, "class") | (_, "background") => None,
            ("img", "width" | "height") => Some(Cow::Borrowed(value)),
            (_, "width" | "height") if element != "td" && element != "table" => None,
            _ => Some(Cow::Borrowed(value)),
        }
    });
    crate::images_to_text(&builder.clean(raw).to_string())
}

/// A `style` value filtered by the reader's rules, then the signature's
/// allowlist: colour, font weight, style and size (10 to 24 px), text
/// decoration, margins and padding, borders, a background colour,
/// alignment, and an image's width and height.
fn style(value: &str, image: bool) -> String {
    let filtered = css::filter_declarations(value);
    css::declarations(&filtered)
        .into_iter()
        .filter(|(name, value)| {
            let name = name.as_str();
            match name {
                "color" | "font-weight" | "font-style" | "text-decoration" | "text-align"
                | "vertical-align" | "background-color" => true,
                "font-size" => font_px(value).is_some_and(|px| (10.0..=24.0).contains(&px)),
                "width" | "height" | "max-width" => image,
                _ => ["margin", "padding", "border"]
                    .iter()
                    .any(|p| name.starts_with(p)),
            }
        })
        .map(|(name, value)| format!("{name}:{value}"))
        .collect::<Vec<_>>()
        .join(";")
}

/// A font size in pixels, from `px` or `pt`.
fn font_px(value: &str) -> Option<f32> {
    let v = value.trim().to_ascii_lowercase();
    if let Some(n) = v.strip_suffix("px") {
        n.trim().parse().ok()
    } else if let Some(n) = v.strip_suffix("pt") {
        n.trim().parse::<f32>().ok().map(|pt| pt * 4.0 / 3.0)
    } else {
        None
    }
}

fn tokenize<S: TokenSink<Handle = ()>>(html: &str, sink: S) {
    let tokenizer = Tokenizer::new(sink, TokenizerOpts::default());
    let input = BufferQueue::default();
    input.push_back(html.into());
    let _ = tokenizer.feed(&input);
    tokenizer.end();
}

/// The tags and attributes of the input, counted by kind.
#[derive(Default)]
struct Scan {
    removed: RefCell<Removed>,
    images: RefCell<Vec<String>>,
}

impl TokenSink for &Scan {
    type Handle = ();

    fn process_token(&self, token: Token, _line: u64) -> TokenSinkResult<()> {
        let Token::TagToken(tag) = token else {
            return TokenSinkResult::Continue;
        };
        if tag.kind != TagKind::StartTag {
            return TokenSinkResult::Continue;
        }
        let mut removed = self.removed.borrow_mut();
        removed.events += tag
            .attrs
            .iter()
            .filter(|a| a.name.local.to_lowercase().starts_with("on"))
            .count();
        let attr = |name: &str| {
            tag.attrs
                .iter()
                .find(|a| a.name.local.to_lowercase() == name)
                .map(|a| a.value.to_string())
        };
        match &*tag.name {
            "script" => {
                removed.scripts += 1;
                return TokenSinkResult::RawData(RawKind::ScriptData);
            }
            "style" => {
                removed.styles += 1;
                return TokenSinkResult::RawData(RawKind::Rawtext);
            }
            "link" => removed.styles += 1,
            "form" => removed.forms += 1,
            "iframe" | "object" | "embed" | "frame" | "applet" | "svg" | "math" | "audio"
            | "video" => removed.frames += 1,
            "meta" | "base" => removed.metas += 1,
            "a" => {
                if let Some(href) = attr("href") {
                    let lower = href.trim().to_ascii_lowercase();
                    if !["http:", "https:", "mailto:"]
                        .iter()
                        .any(|s| lower.starts_with(s))
                    {
                        removed.links += 1;
                    }
                }
            }
            "img" => {
                if let Some(src) = attr("src") {
                    self.images.borrow_mut().push(src.trim().to_owned());
                }
            }
            _ => {}
        }
        TokenSinkResult::Continue
    }
}

fn count(raw: &str) -> Removed {
    let sink = Scan::default();
    tokenize(raw, &sink);
    sink.removed.into_inner()
}

/// The plain-text version of a cleaned signature (section 2.6): its text,
/// a link as "texte <https://…>" (the address alone when it is the text),
/// an image as its `alt` text in brackets, nothing for one without.
pub fn plain(html: &str) -> String {
    let sink = Plain::default();
    tokenize(html, &sink);
    let out = sink.out.into_inner();
    // Each line's edges trimmed, at most one blank line in a row.
    let mut lines: Vec<&str> = Vec::new();
    for line in out.split('\n').map(str::trim) {
        if line.is_empty() && lines.last().is_none_or(|l| l.is_empty()) {
            continue;
        }
        lines.push(line);
    }
    while lines.last().is_some_and(|l| l.is_empty()) {
        lines.pop();
    }
    lines.join("\n")
}

#[derive(Default)]
struct Plain {
    out: RefCell<String>,
    /// The open link: its target and where its text starts in `out`.
    link: RefCell<Option<(String, usize)>>,
}

impl Plain {
    fn line(out: &mut String) {
        let kept = out.trim_end_matches(' ').len();
        out.truncate(kept);
        if !out.is_empty() && !out.ends_with('\n') {
            out.push('\n');
        }
    }
}

impl TokenSink for &Plain {
    type Handle = ();

    fn process_token(&self, token: Token, _line: u64) -> TokenSinkResult<()> {
        let mut out = self.out.borrow_mut();
        match token {
            Token::CharacterTokens(text) => {
                for c in text.chars() {
                    if c.is_whitespace() {
                        if !out.is_empty() && !out.ends_with([' ', '\n']) {
                            out.push(' ');
                        }
                    } else {
                        out.push(c);
                    }
                }
            }
            Token::TagToken(tag) => {
                let start = tag.kind == TagKind::StartTag;
                match &*tag.name {
                    "script" | "style" if start => {
                        return TokenSinkResult::RawData(RawKind::Rawtext);
                    }
                    "br" => {
                        let kept = out.trim_end_matches(' ').len();
                        out.truncate(kept);
                        out.push('\n');
                    }
                    "div" | "p" | "tr" | "li" | "table" | "blockquote" | "ul" | "ol" | "h1"
                    | "h2" | "h3" | "h4" | "h5" | "h6" | "hr" => Plain::line(&mut out),
                    "td" | "th" if !start => {
                        if !out.is_empty() && !out.ends_with([' ', '\n']) {
                            out.push(' ');
                        }
                    }
                    "img" if start => {
                        let alt = tag
                            .attrs
                            .iter()
                            .find(|a| &*a.name.local == "alt")
                            .map(|a| a.value.trim().to_owned())
                            .filter(|a| !a.is_empty());
                        if let Some(alt) = alt {
                            if !out.is_empty() && !out.ends_with([' ', '\n']) {
                                out.push(' ');
                            }
                            out.push_str(&format!("[{alt}]"));
                        }
                    }
                    "a" if start => {
                        let href = tag
                            .attrs
                            .iter()
                            .find(|a| &*a.name.local == "href")
                            .map(|a| a.value.trim().to_owned());
                        *self.link.borrow_mut() = href.map(|h| (h, out.len()));
                    }
                    "a" => {
                        if let Some((href, from)) = self.link.borrow_mut().take() {
                            let text = out.get(from..).unwrap_or("").trim().to_owned();
                            let target = href
                                .strip_prefix("mailto:")
                                .map(|a| a.split('?').next().unwrap_or(a))
                                .unwrap_or(&href);
                            if !same_target(&text, target) {
                                out.push_str(&format!(" <{target}>"));
                            }
                        }
                    }
                    _ => {}
                }
            }
            _ => {}
        }
        TokenSinkResult::Continue
    }
}

/// Whether a link's text says its target already: the same address, its
/// scheme or a trailing `/` aside.
fn same_target(text: &str, target: &str) -> bool {
    let bare = |s: &str| {
        let s = s.trim().trim_end_matches('/').to_ascii_lowercase();
        ["https://", "http://", "mailto:"]
            .iter()
            .find_map(|p| s.strip_prefix(p).map(str::to_owned))
            .unwrap_or(s)
    };
    text.is_empty() || bare(text) == bare(target)
}

#[cfg(test)]
mod tests {
    use super::*;

    /// CONT-08's vectors, pasted as a signature.
    const ACTIVE: &str = r#"<div onclick="steal()">Ada Lovelace<script>alert(1)</script>
<form action="https://t.example/f"><input name="p"></form>
<iframe srcdoc="<script>x</script>"></iframe><meta http-equiv="refresh" content="0;url=https://t.example">
<base href="https://t.example/"><svg><animate attributeName="href" to="javascript:alert(1)"/></svg>
<style>body{display:none}</style><a href="javascript:alert(1)">clic</a>
<img src="https://t.example/pixel.gif" width="1"><img src="https://cdn.example/banniere.png" alt="Bannière">
<img src="cid:logo@x.example" alt="Logo"><img src="file:///etc/passwd" alt="local">
<a href="https://lovelace.example" onmouseover="x()">lovelace.example</a></div>"#;

    #[test]
    fn active_content_is_removed_and_counted() {
        let cleaned = clean(ACTIVE).unwrap();
        let html = cleaned.html.to_ascii_lowercase();
        for gone in [
            "script",
            "onclick",
            "onmouseover",
            "<form",
            "<input",
            "iframe",
            "<meta",
            "<base",
            "<svg",
            "animate",
            "<style",
            "javascript",
            "file:",
        ] {
            assert!(!html.contains(gone), "{gone} left in {html}");
        }
        assert_eq!(
            cleaned.removed,
            Removed {
                scripts: 1,
                forms: 1,
                frames: 2,
                events: 2,
                styles: 1,
                metas: 2,
                links: 1,
                images: 1,
            }
        );
        let named: Vec<_> = cleaned
            .remote
            .iter()
            .map(|r| format!("{} chez {}", r.name, r.host))
            .collect();
        assert_eq!(
            named,
            ["pixel.gif chez t.example", "banniere.png chez cdn.example"]
        );
        assert!(html.contains("cid:logo@x.example"));
        assert!(
            html.contains("local"),
            "an image left out says its alt text"
        );
    }

    #[test]
    fn what_is_kept_names_cid_images_only() {
        let cleaned = clean(ACTIVE).unwrap();
        let kept = keep(&cleaned.html, &|src| {
            src.contains("banniere")
                .then(|| "cid:b@x.example".to_owned())
        });
        assert_eq!(
            image_sources(&kept),
            ["cid:b@x.example", "cid:logo@x.example"]
        );
        assert!(!kept.contains("pixel.gif") && !kept.contains("https://cdn"));
        assert!(!kept.to_ascii_lowercase().contains("class="));
    }

    #[test]
    fn a_signature_over_gmails_limit_is_refused() {
        assert_eq!(
            clean(&"a".repeat(MAX_HTML + 1)),
            Err(TooLong::Html {
                chars: MAX_HTML + 1
            })
        );
        assert!(clean(&"a".repeat(MAX_HTML)).is_ok());
    }

    #[test]
    fn the_plain_version_says_links_and_images() {
        let html = "<table><tr><td><img src=\"cid:l\" alt=\"Lovelace Ltd\"></td>\
             <td><b>Ada&nbsp;Lovelace</b><br>Directrice<br>\
             <a href=\"https://lovelace.example/\">lovelace.example</a> · \
             <a href=\"https://lovelace.example/rdv\">Prendre rendez-vous</a><br>\
             <a href=\"mailto:ada@lovelace.example\">ada@lovelace.example</a>\
             <img src=\"cid:x\"></td></tr></table>";
        assert_eq!(
            plain(html),
            "[Lovelace Ltd] Ada Lovelace\nDirectrice\nlovelace.example · \
             Prendre rendez-vous <https://lovelace.example/rdv>\nada@lovelace.example"
        );
    }

    #[test]
    fn a_style_keeps_the_allowlist_only() {
        assert_eq!(
            style(
                "color:#333;font-size:30px;font-weight:bold;position:fixed;width:80px;margin:0",
                false
            ),
            "color:#333;font-weight:bold;margin:0"
        );
        assert_eq!(
            style("width:80px;font-size:12pt", true),
            "width:80px;font-size:12pt"
        );
    }

    #[test]
    fn a_remote_image_is_named_by_its_file_and_host() {
        let r = remote_of("https://cdn.example:443/a/banniere.png?x=1");
        assert_eq!(
            (r.name.as_str(), r.host.as_str()),
            ("banniere.png", "cdn.example")
        );
    }
}
