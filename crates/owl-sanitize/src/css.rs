//! The CSS step (CONT-09, CONT-12): ammonia cleans HTML's structure, not
//! CSS. Declarations go through a property allowlist; a value holding
//! anything that fetches (`url()`, `image-set()`, escaped or not) goes;
//! at-rules other than `@media` and `@supports` go (`@import`,
//! `@font-face`); selectors are scoped to the mail's card; fixed and
//! sticky positioning become static; margins below -40 px go (they pulled
//! text out of its clipped box).
//!
//! Spike 4's `css.rs`, reread and ported: the allowlist, the tokenizer's
//! view of escapes (cssparser decodes `\75 rl(` as `url(`), the scoping and
//! the margin rule hold.

use cssparser::{Parser, Token};

const ALLOWED: &[&str] = &[
    "color",
    "background",
    "background-color",
    "font",
    "font-family",
    "font-size",
    "font-weight",
    "font-style",
    "font-variant",
    "line-height",
    "letter-spacing",
    "word-spacing",
    "text-align",
    "text-decoration",
    "text-decoration-color",
    "text-decoration-line",
    "text-transform",
    "text-indent",
    "text-shadow",
    "vertical-align",
    "white-space",
    "word-break",
    "word-wrap",
    "overflow-wrap",
    "direction",
    "unicode-bidi",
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
    "border-top-color",
    "border-right-color",
    "border-bottom-color",
    "border-left-color",
    "border-top-style",
    "border-right-style",
    "border-bottom-style",
    "border-left-style",
    "border-top-width",
    "border-right-width",
    "border-bottom-width",
    "border-left-width",
    "border-radius",
    "border-top-left-radius",
    "border-top-right-radius",
    "border-bottom-left-radius",
    "border-bottom-right-radius",
    "border-collapse",
    "border-spacing",
    "table-layout",
    "caption-side",
    "empty-cells",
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
    "visibility",
    "opacity",
    "box-sizing",
    "list-style-type",
    "list-style-position",
    "flex",
    "flex-direction",
    "flex-wrap",
    "flex-grow",
    "flex-shrink",
    "flex-basis",
    "justify-content",
    "align-items",
    "align-self",
    "align-content",
    "gap",
    "row-gap",
    "column-gap",
    "grid-template-columns",
    "grid-template-rows",
    "grid-column",
    "grid-row",
    "box-shadow",
    "outline",
    "color-scheme",
    "text-overflow",
    "hyphens",
    "tab-size",
];

/// Functions that load something, or might.
const FETCHING: &[&str] = &[
    "url",
    "image-set",
    "-webkit-image-set",
    "image",
    "element",
    "cross-fade",
    "-webkit-cross-fade",
    "expression",
    "paint",
    "src",
];

type Failure = cssparser::ParseError<()>;

/// Whether a value's tokens hold anything that would make a renderer fetch.
fn fetches(p: &mut Parser) -> bool {
    let mut found = false;
    while let Ok(token) = p.next_including_whitespace_and_comments() {
        let nested = match token {
            Token::UnquotedUrl(_) | Token::BadUrl(_) => {
                found = true;
                false
            }
            Token::Function(name) => {
                if FETCHING.contains(&name.to_ascii_lowercase().as_str()) {
                    found = true;
                }
                true
            }
            Token::ParenthesisBlock | Token::SquareBracketBlock | Token::CurlyBracketBlock => true,
            _ => false,
        };
        if nested
            && p.parse_nested_block(|p| Ok::<bool, Failure>(fetches(p)))
                .unwrap_or(true)
        {
            found = true;
        }
    }
    found
}

/// One `name: value` declaration, or none when it must go, as must every
/// property `removed` names.
fn declaration(raw: &str, removed: &[&str]) -> Option<String> {
    let (name_raw, value) = raw.split_once(':')?;
    let value = value.trim();
    let name = match Parser::new(name_raw).next() {
        Ok(Token::Ident(n)) => n.to_ascii_lowercase(),
        _ => return None,
    };
    if !ALLOWED.contains(&name.as_str()) || removed.contains(&name.as_str()) {
        return None;
    }
    if fetches(&mut Parser::new(value)) {
        return None;
    }
    let lower = value.to_ascii_lowercase();
    if name.starts_with("margin") && pulls_out(&lower) {
        return None;
    }
    if name == "position" && (lower.contains("fixed") || lower.contains("sticky")) {
        return Some("position:static".to_owned());
    }
    Some(format!("{name}:{value}"))
}

/// A margin below -40 px (or em, or %).
fn pulls_out(value: &str) -> bool {
    value
        .split(|c: char| c.is_whitespace() || c == ',')
        .filter_map(|t| t.strip_prefix('-'))
        .filter_map(|t| {
            t.trim_end_matches(|c: char| c.is_ascii_alphabetic() || c == '%' || c == '!')
                .parse::<f32>()
                .ok()
        })
        .any(|n| n > 40.0)
}

/// Splits on `sep` outside quotes and brackets.
fn split_top(s: &str, sep: char) -> Vec<&str> {
    let (mut out, mut depth, mut quote, mut start) = (Vec::new(), 0i32, None::<char>, 0);
    let mut escaped = false;
    for (i, c) in s.char_indices() {
        match quote {
            Some(q) if c == q && !escaped => quote = None,
            Some(_) => {}
            None => match c {
                '"' | '\'' => quote = Some(c),
                '(' | '[' | '{' => depth += 1,
                ')' | ']' | '}' => depth -= 1,
                c if c == sep && depth == 0 => {
                    out.push(&s[start..i]);
                    start = i + c.len_utf8();
                }
                _ => {}
            },
        }
        escaped = c == '\\' && !escaped;
    }
    out.push(&s[start..]);
    out
}

/// A `style` attribute's value, filtered.
pub fn filter_declarations(block: &str) -> String {
    filter_declarations_except(block, &[])
}

/// A `style` attribute's value, filtered, without the properties
/// `removed` names (lower case): a reply's quote loses `position`, the
/// offsets and `z-index` (CONT-33).
pub fn filter_declarations_except(block: &str, removed: &[&str]) -> String {
    split_top(block, ';')
        .into_iter()
        .map(str::trim)
        .filter(|d| !d.is_empty())
        .filter_map(|d| declaration(d, removed))
        .collect::<Vec<_>>()
        .join(";")
}

/// A filtered block's declarations, in order: each name in lower case,
/// its value trimmed. What the reader reads again of a block it kept.
pub fn declarations(block: &str) -> Vec<(String, &str)> {
    split_top(block, ';')
        .into_iter()
        .filter_map(|d| {
            let (name, value) = d.split_once(':')?;
            let name = name.trim().to_ascii_lowercase();
            (!name.is_empty()).then_some((name, value.trim()))
        })
        .collect()
}

fn scope_selectors(prelude: &str, scope: &str) -> String {
    split_top(prelude, ',')
        .into_iter()
        .map(str::trim)
        .filter(|s| !s.is_empty())
        .map(|s| {
            let lower = s.to_ascii_lowercase();
            for root in [":root", "html", "body"] {
                if lower == root {
                    return scope.to_owned();
                }
                if lower.starts_with(&format!("{root} ")) || lower.starts_with(&format!("{root}>"))
                {
                    return format!("{scope}{}", &s[root.len()..]);
                }
            }
            format!("{scope} {s}")
        })
        .collect::<Vec<_>>()
        .join(",")
}

/// Skips to the end of a prelude: `{` opens a block (true), `;` or the end
/// does not.
fn to_block(p: &mut Parser) -> bool {
    loop {
        match p.next() {
            Ok(Token::CurlyBracketBlock) => return true,
            Ok(Token::Semicolon) | Err(_) => return false,
            Ok(_) => {}
        }
    }
}

fn rules(p: &mut Parser, scope: &str, out: &mut String) {
    loop {
        let start = p.position();
        let token = match p.next() {
            Ok(t) => t.clone(),
            Err(_) => break,
        };
        match token {
            Token::AtKeyword(name) => {
                let name = name.to_ascii_lowercase();
                let prelude_start = p.position();
                let block = to_block(p);
                let prelude = p
                    .slice_from(prelude_start)
                    .trim_end_matches(['{', ';'])
                    .trim()
                    .to_owned();
                if block && (name == "media" || name == "supports") {
                    let mut inner = String::new();
                    let _ = p.parse_nested_block(|p| {
                        rules(p, scope, &mut inner);
                        Ok::<(), Failure>(())
                    });
                    out.push_str(&format!("@{name} {prelude}{{{inner}}}"));
                } else if block {
                    let _ = p.parse_nested_block(|p| {
                        while p.next().is_ok() {}
                        Ok::<(), Failure>(())
                    });
                }
            }
            Token::CDO | Token::CDC | Token::WhiteSpace(_) | Token::Comment(_) => {}
            other => {
                let block = matches!(other, Token::CurlyBracketBlock) || to_block(p);
                if !block {
                    break;
                }
                let prelude = p.slice_from(start).trim_end_matches('{').to_owned();
                let mut body = String::new();
                let _ = p.parse_nested_block(|p| {
                    let s = p.position();
                    while p.next_including_whitespace_and_comments().is_ok() {}
                    body = filter_declarations(p.slice_from(s));
                    Ok::<(), Failure>(())
                });
                if !body.is_empty() {
                    out.push_str(&format!("{}{{{body}}}", scope_selectors(&prelude, scope)));
                }
            }
        }
    }
}

/// A `<style>` element's text, filtered and scoped to `scope`.
pub fn filter_stylesheet(css: &str, scope: &str) -> String {
    let mut out = String::new();
    rules(&mut Parser::new(css), scope, &mut out);
    out
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn nothing_that_fetches_passes() {
        let css = r#"
            @import url("http://x/a.css");
            @font-face { font-family: T; src: url(http://x/f.woff) }
            .a { background: URL("http://x/a.png"); color: red }
            .b { background: \75 rl(http://x/b.png) }
            .c { background-image: image-set(url(http://x/c.png) 1x) }
            body { margin: 0 }
            .d { position: fixed; top: 0 }
            @media (max-width: 600px) { .e { width: 100% !important; background: url(http://x/e.png) } }
        "#;
        let out = filter_stylesheet(css, ".hm");
        assert!(!out.to_ascii_lowercase().contains("http"), "{out}");
        assert!(out.contains(".hm .a{color:red}"), "{out}");
        assert!(out.contains(".hm{margin:0}"), "{out}");
        assert!(out.contains("position:static"), "{out}");
        assert!(
            out.contains("@media (max-width: 600px){.hm .e{width:100% !important}}"),
            "{out}"
        );
        let attr = filter_declarations(
            "color:#333;background:url(http://x/s.png);transform:translateY(-1000px);margin-top:-500px",
        );
        assert_eq!(attr, "color:#333");
    }

    #[test]
    fn a_kept_block_reads_back_as_its_declarations() {
        let kept = filter_declarations("font-family:\"a;b\", serif; COLOR: #333 ;margin:0");
        assert_eq!(
            declarations(&kept),
            vec![
                ("font-family".to_owned(), "\"a;b\", serif"),
                ("color".to_owned(), "#333"),
                ("margin".to_owned(), "0"),
            ]
        );
    }
}
