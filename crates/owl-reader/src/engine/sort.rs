//! Each HTML mail sorted after cleaning, by what it will draw (section 6,
//! "Colours"; CONT-59), from the values it declares (a rule that matches
//! nothing still counts): its own dark styles, a design of its own on
//! its paper card, or text, drawn as plain mail is. Then its colours
//! rewritten for that: `<font color>` made a style in every mail (Blitz
//! does not draw it); in the dark theme, a text mail's colours keep the
//! contrast they had on white and its white backgrounds go.

use cssparser::{Parser, Token};
use owl_sanitize::css;

use super::colour::{self, Found, Rgba};

/// What a mail is, for its colours.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Kind {
    /// It declares dark styles: its own, in the dark theme.
    DarkStyles,
    /// It sets a background, or `color-scheme: light` alone: as authored,
    /// on its paper card.
    Designed,
    /// Everything else: drawn on the pane, in the theme's colours where it
    /// sets none.
    Text,
}

/// What the sort reads of a mail.
#[derive(Clone, Copy, Debug, Default)]
pub struct Facts {
    /// A `color-scheme` (the meta or the property) naming light, or dark.
    light: bool,
    dark: bool,
    /// A `prefers-color-scheme: dark` block.
    dark_block: bool,
    /// A background of any colour but white or transparent.
    background: bool,
}

impl Facts {
    /// A `color-scheme` value, from the meta or the property.
    pub fn scheme(&mut self, value: &str) {
        for word in value.split(|c: char| c.is_whitespace() || c == ',') {
            match word.to_ascii_lowercase().as_str() {
                "light" => self.light = true,
                "dark" => self.dark = true,
                _ => {}
            }
        }
    }

    /// A declaration the mail keeps: inline, in a kept rule, its body's.
    pub fn declaration(&mut self, name: &str, value: &str) {
        if name == "color-scheme" {
            self.scheme(value);
        } else if is_background(name)
            && colour::spots(value).iter().any(|s| match s.found {
                Found::Colour(c) => !c.is_white() && !c.is_transparent(),
                Found::Current | Found::Unknown => true,
            })
        {
            self.background = true;
        }
    }

    /// A `bgcolor` attribute.
    pub fn bgcolor(&mut self, value: &str) {
        if colour::attribute(value).is_some_and(|c| !c.is_white() && !c.is_transparent()) {
            self.background = true;
        }
    }

    /// A kept stylesheet: its declarations, its `@media` blocks.
    pub fn sheet(&mut self, sheet: &str) {
        rules(sheet, &mut |name, value, dark| {
            self.dark_block |= dark;
            self.declaration(name, value);
            None
        });
    }

    pub fn kind(&self) -> Kind {
        if self.dark || self.dark_block {
            Kind::DarkStyles
        } else if self.light || self.background {
            Kind::Designed
        } else {
            Kind::Text
        }
    }
}

fn is_background(name: &str) -> bool {
    name == "background" || name == "background-color"
}

/// Properties whose colours are text or lines: kept at their contrast.
fn holds_colours(name: &str) -> bool {
    name == "color"
        || name.starts_with("border")
        || name.starts_with("outline")
        || name.starts_with("text-decoration")
        || name.ends_with("shadow")
}

/// The dark theme's colours, around a text mail.
#[derive(Clone, Copy, Debug)]
pub struct Palette {
    pub background: Rgba,
    pub text: Rgba,
}

/// How a mail's own colours are drawn.
#[derive(Clone, Copy, Debug)]
pub enum Paint {
    AsAuthored,
    /// A text mail in the dark theme.
    Dark(Palette),
}

impl Paint {
    /// A colour the mail sets for text or a line, as drawn.
    pub fn colour(&self, c: Rgba) -> Rgba {
        match self {
            Paint::AsAuthored => c,
            Paint::Dark(_) if c.is_transparent() => c,
            Paint::Dark(p) => colour::keep_contrast(c, p.background, p.text),
        }
    }

    /// A declaration's value, as drawn.
    fn value(&self, name: &str, value: &str) -> String {
        let background = is_background(name);
        if matches!(self, Paint::AsAuthored) || (!background && !holds_colours(name)) {
            return value.to_owned();
        }
        let mut out = String::with_capacity(value.len());
        let mut at = 0;
        for spot in colour::spots(value) {
            let Found::Colour(c) = spot.found else {
                continue;
            };
            let drawn = if background {
                // White is the default written out: not drawn.
                if !c.is_white() {
                    continue;
                }
                "transparent".to_owned()
            } else {
                if c.is_transparent() {
                    continue;
                }
                self.colour(c).css()
            };
            out.push_str(&value[at..spot.at.start]);
            out.push_str(&drawn);
            at = spot.at.end;
        }
        out.push_str(&value[at..]);
        out
    }

    /// A filtered block of declarations (a `style` attribute's, a rule's),
    /// as drawn.
    pub fn declarations(&self, block: &str) -> String {
        if matches!(self, Paint::AsAuthored) {
            return block.to_owned();
        }
        css::declarations(block)
            .into_iter()
            .map(|(name, value)| format!("{name}:{}", self.value(&name, value)))
            .collect::<Vec<_>>()
            .join(";")
    }

    /// A kept stylesheet, as drawn.
    pub fn sheet(&self, sheet: &str) -> String {
        if matches!(self, Paint::AsAuthored) {
            return sheet.to_owned();
        }
        rules(sheet, &mut |name, value, _| Some(self.value(name, value)))
    }

    /// The cleaned body, as drawn: `<font color>` and every `color`
    /// attribute made a style first; in the dark theme, styles' colours
    /// kept at their contrast, white `bgcolor`s gone.
    pub fn body(&self, body: &str) -> String {
        let dark = matches!(self, Paint::Dark(_));
        retag(body, |tag| {
            // Only what changes is read: most tags have nothing of it.
            let touched = tag.contains(" color=\"")
                || (dark && (tag.contains(" style=\"") || tag.contains(" bgcolor=\"")));
            if !touched {
                return None;
            }
            let (name, mut attrs) = read_tag(tag)?;
            let mut style = String::new();
            if let Some(at) = attrs.iter().position(|(n, _)| n == "color") {
                let (_, value) = attrs.remove(at);
                if let Some(c) = colour::attribute(&value) {
                    style = format!("color:{}", c.css());
                }
            }
            if let Some(at) = attrs.iter().position(|(n, _)| n == "style") {
                let (_, own) = attrs.remove(at);
                // Its own colour, written after, still wins.
                if !style.is_empty() && !own.is_empty() {
                    style.push(';');
                }
                style.push_str(&own);
            }
            if dark
                && let Some(at) = attrs.iter().position(|(n, _)| n == "bgcolor")
                && colour::attribute(&attrs[at].1).is_some_and(Rgba::is_white)
            {
                attrs.remove(at);
            }
            let style = self.declarations(&style);
            if !style.is_empty() {
                attrs.push(("style".to_owned(), style));
            }
            Some(write_tag(name, &attrs))
        })
    }
}

/// Each start tag of `html` (as html5ever writes it: values in double
/// quotes, `&`, `"` and no-break spaces escaped) offered to `edit`, which
/// gives its new text or leaves it.
fn retag(html: &str, mut edit: impl FnMut(&str) -> Option<String>) -> String {
    let bytes = html.as_bytes();
    let mut out = String::new();
    let (mut at, mut copied) = (0, 0);
    while let Some(found) = html[at..].find('<') {
        let start = at + found;
        at = start + 1;
        if !bytes.get(start + 1).is_some_and(u8::is_ascii_alphabetic) {
            continue;
        }
        // The tag's end, outside its values.
        let mut quoted = false;
        let mut end = None;
        for (i, b) in bytes.iter().enumerate().skip(start + 1) {
            match b {
                b'"' => quoted = !quoted,
                b'>' if !quoted => {
                    end = Some(i + 1);
                    break;
                }
                _ => {}
            }
        }
        let Some(end) = end else {
            break;
        };
        at = end;
        if let Some(new) = edit(&html[start..end]) {
            if out.is_empty() {
                out.reserve(html.len() + 64);
            }
            out.push_str(&html[copied..start]);
            out.push_str(&new);
            copied = end;
        }
    }
    if copied == 0 {
        return html.to_owned();
    }
    out.push_str(&html[copied..]);
    out
}

/// A start tag's name and attributes, values unescaped.
fn read_tag(tag: &str) -> Option<(&str, Vec<(String, String)>)> {
    let inner = tag.strip_prefix('<')?.strip_suffix('>')?;
    let name_end = inner
        .find(|c: char| c.is_ascii_whitespace() || c == '/')
        .unwrap_or(inner.len());
    let (name, mut rest) = inner.split_at(name_end);
    let mut attrs = Vec::new();
    loop {
        rest = rest.trim_start_matches(|c: char| c.is_ascii_whitespace() || c == '/');
        if rest.is_empty() {
            return Some((name, attrs));
        }
        let name_end = rest
            .find(|c: char| c.is_ascii_whitespace() || c == '=')
            .unwrap_or(rest.len());
        let attr = rest[..name_end].to_ascii_lowercase();
        rest = &rest[name_end..];
        let value = match rest.strip_prefix("=\"") {
            Some(after) => {
                let close = after.find('"')?;
                rest = &after[close + 1..];
                unescape(&after[..close])
            }
            None => String::new(),
        };
        attrs.push((attr, value));
    }
}

fn write_tag(name: &str, attrs: &[(String, String)]) -> String {
    let mut out = format!("<{name}");
    for (attr, value) in attrs {
        out.push_str(&format!(" {attr}=\"{}\"", escape(value)));
    }
    out.push('>');
    out
}

fn unescape(value: &str) -> String {
    value
        .replace("&quot;", "\"")
        .replace("&nbsp;", "\u{a0}")
        .replace("&amp;", "&")
}

/// A value as html5ever's serializer writes it, so that `unescape` reads
/// it back: not `owl_sanitize::escape`, whose `&lt;` and `&gt;` it does
/// not read and which leaves no-break spaces as they are.
fn escape(value: &str) -> String {
    value
        .replace('&', "&amp;")
        .replace('"', "&quot;")
        .replace('\u{a0}', "&nbsp;")
}

/// Each declaration of a kept stylesheet (as owl-sanitize writes it: a
/// prelude, then its block; `@media` and `@supports` holding rules) given
/// to `visit` with whether a `prefers-color-scheme: dark` block holds it;
/// the stylesheet comes back with what `visit` gave in its place (`None`:
/// as it was).
fn rules(sheet: &str, visit: &mut dyn FnMut(&str, &str, bool) -> Option<String>) -> String {
    let mut out = String::with_capacity(sheet.len());
    walk(&mut Parser::new(sheet), false, visit, &mut out);
    out
}

fn walk(
    p: &mut Parser,
    dark: bool,
    visit: &mut dyn FnMut(&str, &str, bool) -> Option<String>,
    out: &mut String,
) {
    loop {
        let start = p.position();
        let (at_rule, mut opened) = match p.next() {
            Err(_) => return,
            Ok(Token::AtKeyword(_)) => (true, false),
            Ok(Token::CurlyBracketBlock) => (false, true),
            Ok(_) => (false, false),
        };
        // To the block: the prelude.
        while !opened {
            match p.next() {
                Ok(Token::CurlyBracketBlock) => opened = true,
                Ok(_) => {}
                Err(_) => return,
            }
        }
        let prelude = p.slice_from(start).trim_end_matches('{').to_owned();
        out.push_str(&prelude);
        out.push('{');
        if at_rule {
            let lower = prelude.to_ascii_lowercase();
            let inner_dark =
                dark || (lower.contains("prefers-color-scheme") && lower.contains("dark"));
            let _ = p.parse_nested_block(|p| {
                walk(p, inner_dark, visit, out);
                Ok::<(), cssparser::ParseError<()>>(())
            });
        } else {
            let _ = p.parse_nested_block(|p| {
                let s = p.position();
                while p.next_including_whitespace_and_comments().is_ok() {}
                let block = p.slice_from(s);
                let kept: Vec<String> = css::declarations(block)
                    .into_iter()
                    .map(|(name, value)| {
                        let value = visit(&name, value, dark).unwrap_or_else(|| value.to_owned());
                        format!("{name}:{value}")
                    })
                    .collect();
                out.push_str(&kept.join(";"));
                Ok::<(), cssparser::ParseError<()>>(())
            });
        }
        out.push('}');
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn kind_of(sheet: &str, inline: &[&str], bgcolors: &[&str]) -> Kind {
        let mut facts = Facts::default();
        facts.sheet(&css::filter_stylesheet(sheet, ".hm"));
        for style in inline {
            for (name, value) in css::declarations(&css::filter_declarations(style)) {
                facts.declaration(&name, value);
            }
        }
        for b in bgcolors {
            facts.bgcolor(b);
        }
        facts.kind()
    }

    #[test]
    fn mail_is_sorted_by_what_it_declares() {
        assert_eq!(kind_of("", &[], &[]), Kind::Text);
        assert_eq!(
            kind_of("", &["color:#000"], &["#ffffff", "white"]),
            Kind::Text
        );
        assert_eq!(
            kind_of(
                "",
                &["background:none", "background-color:transparent"],
                &[]
            ),
            Kind::Text
        );
        assert_eq!(kind_of("", &[], &["#f4f4f4"]), Kind::Designed);
        assert_eq!(
            kind_of(".x{background-color:#eee}", &[], &[]),
            Kind::Designed
        );
        assert_eq!(
            kind_of("@media (max-width:600px){.x{background:#eee}}", &[], &[]),
            Kind::Designed
        );
        assert_eq!(kind_of("", &["background:yellow"], &[]), Kind::Designed);
        assert_eq!(
            kind_of(":root{color-scheme:light}", &[], &[]),
            Kind::Designed
        );
        assert_eq!(
            kind_of(":root{color-scheme:light dark}", &[], &[]),
            Kind::DarkStyles
        );
        assert_eq!(
            kind_of(
                "@media (prefers-color-scheme: dark){.x{color:#fff}}",
                &[],
                &["#f4f4f4"]
            ),
            Kind::DarkStyles
        );
        assert_eq!(
            kind_of(
                "@media (prefers-color-scheme: light){.x{color:#000}}",
                &[],
                &[]
            ),
            Kind::Text
        );
    }

    #[test]
    fn a_font_colour_becomes_a_style_and_the_dark_theme_keeps_contrasts() {
        let body = "<p><font color=\"#cc0000\">rouge</font> <span style=\"color:#000;font-family:Red Hat\">noir</span></p>\
                    <table bgcolor=\"#ffffff\"><tr><td style=\"border-left:1px solid rgb(204,204,204);background:#fff\">q</td></tr></table>";
        let light = Paint::AsAuthored.body(body);
        assert!(light.contains("<font style=\"color:#cc0000\">"), "{light}");
        assert!(light.contains("bgcolor=\"#ffffff\""), "{light}");
        let dark = Paint::Dark(Palette {
            background: Rgba::rgb8(0x18, 0x1d, 0x2b),
            text: Rgba::rgb8(0xe7, 0xe9, 0xf0),
        });
        let drawn = dark.body(body);
        assert!(!drawn.contains("bgcolor"), "{drawn}");
        assert!(
            drawn.contains("color:#e7e9f0;font-family:Red Hat"),
            "{drawn}"
        );
        assert!(drawn.contains("background:transparent"), "{drawn}");
        assert!(!drawn.contains("204"), "{drawn}");
        assert!(!drawn.contains("#cc0000"), "{drawn}");
        let sheet = dark.sheet(".hm a{color:#1155cc}@media (max-width:600px){.hm p{color:#000}}");
        assert!(sheet.starts_with(".hm a{color:#"), "{sheet}");
        assert!(sheet.ends_with("{.hm p{color:#e7e9f0}}"), "{sheet}");
        assert!(!sheet.contains("1155cc"), "{sheet}");
    }
}
