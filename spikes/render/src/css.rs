//! Our CSS step (pitfalls CONT-09, CONT-12): ammonia cleans HTML structure,
//! not CSS. Declarations go through a property allowlist; any value holding
//! a URL (url(), image-set(), escaped or not) is dropped; `@import`,
//! `@font-face` and the like are dropped; selectors are scoped to the
//! mail's root; fixed and sticky positioning become static.
//!
//! cssparser decodes escapes while tokenizing, so `\75 rl(` is seen as
//! `url(` here.

use cssparser::{Parser, Token};

const ALLOWED: &[&str] = &[
    "color", "background", "background-color", "font", "font-family", "font-size",
    "font-weight", "font-style", "font-variant", "line-height", "letter-spacing",
    "word-spacing", "text-align", "text-decoration", "text-decoration-color",
    "text-decoration-line", "text-transform", "text-indent", "text-shadow",
    "vertical-align", "white-space", "word-break", "word-wrap", "overflow-wrap",
    "direction", "unicode-bidi", "margin", "margin-top", "margin-right", "margin-bottom",
    "margin-left", "padding", "padding-top", "padding-right", "padding-bottom",
    "padding-left", "border", "border-top", "border-right", "border-bottom", "border-left",
    "border-color", "border-style", "border-width", "border-top-color", "border-right-color",
    "border-bottom-color", "border-left-color", "border-top-style", "border-right-style",
    "border-bottom-style", "border-left-style", "border-top-width", "border-right-width",
    "border-bottom-width", "border-left-width", "border-radius", "border-top-left-radius",
    "border-top-right-radius", "border-bottom-left-radius", "border-bottom-right-radius",
    "border-collapse", "border-spacing", "table-layout", "caption-side", "empty-cells",
    "width", "height", "min-width", "max-width", "min-height", "max-height", "display",
    "float", "clear", "position", "top", "right", "bottom", "left", "z-index",
    "overflow", "overflow-x", "overflow-y", "visibility", "opacity", "box-sizing",
    "list-style-type", "list-style-position", "flex", "flex-direction", "flex-wrap",
    "flex-grow", "flex-shrink", "flex-basis", "justify-content", "align-items",
    "align-self", "align-content", "gap", "row-gap", "column-gap", "grid-template-columns",
    "grid-template-rows", "grid-column", "grid-row", "box-shadow", "outline",
    "color-scheme", "text-overflow", "hyphens", "tab-size",
];

const URL_FUNCTIONS: &[&str] = &[
    "url", "image-set", "-webkit-image-set", "image", "element", "cross-fade",
    "-webkit-cross-fade", "expression", "paint", "src",
];

/// Whether a value's tokens hold anything that would make the renderer fetch.
fn value_fetches(p: &mut Parser) -> bool {
    let mut bad = false;
    while let Ok(t) = p.next_including_whitespace_and_comments() {
        match t {
            Token::UnquotedUrl(_) | Token::BadUrl(_) => bad = true,
            Token::Function(name) => {
                let lower = name.to_ascii_lowercase();
                if URL_FUNCTIONS.contains(&lower.as_str()) {
                    bad = true;
                }
                if p.parse_nested_block(|p| Ok::<bool, cssparser::ParseError<()>>(value_fetches(p))).unwrap_or(true) {
                    bad = true;
                }
            }
            Token::ParenthesisBlock | Token::SquareBracketBlock | Token::CurlyBracketBlock => {
                if p.parse_nested_block(|p| Ok::<bool, cssparser::ParseError<()>>(value_fetches(p))).unwrap_or(true) {
                    bad = true;
                }
            }
            _ => {}
        }
    }
    bad
}

/// One `name: value` pair, or None when it must go.
fn declaration(raw: &str, dropped: &mut Vec<String>) -> Option<String> {
    let colon = raw.find(':')?;
    let (name_raw, value_raw) = (&raw[..colon], raw[colon + 1..].trim());
    let mut p = Parser::new(name_raw);
    let name = match p.next() {
        Ok(Token::Ident(n)) => n.to_ascii_lowercase(),
        _ => return None,
    };
    if !ALLOWED.contains(&name.as_str()) {
        dropped.push(format!("property {name}"));
        return None;
    }
    let mut p = Parser::new(value_raw);
    if value_fetches(&mut p) {
        dropped.push(format!("{name}: a URL"));
        return None;
    }
    let lower = value_raw.to_ascii_lowercase();
    // A large negative margin pulls the mail's text out of its clipped box
    // (CONT-12): margins below -40px are dropped.
    if name.starts_with("margin") && pulls_out(&lower) {
        dropped.push(format!("{name}: large negative"));
        return None;
    }
    if name == "position" && (lower.contains("fixed") || lower.contains("sticky")) {
        dropped.push("position: fixed/sticky made static".into());
        return Some("position:static".into());
    }
    Some(format!("{name}:{value_raw}"))
}

fn pulls_out(v: &str) -> bool {
    v.split(|c: char| c.is_whitespace() || c == ',')
        .filter_map(|t| t.strip_prefix('-'))
        .filter_map(|t| t.trim_end_matches(|c: char| c.is_ascii_alphabetic() || c == '%').parse::<f32>().ok())
        .any(|n| n > 40.0)
}

/// Splits on top-level `;` (outside quotes and brackets).
fn split_top(s: &str, sep: char) -> Vec<&str> {
    let (mut out, mut depth, mut quote, mut start) = (Vec::new(), 0i32, None::<char>, 0);
    let mut prev = '\0';
    for (i, c) in s.char_indices() {
        match quote {
            Some(q) if c == q && prev != '\\' => quote = None,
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
        prev = c;
    }
    out.push(&s[start..]);
    out
}

/// A `style` attribute's value, filtered.
pub fn filter_declarations(block: &str, dropped: &mut Vec<String>) -> String {
    split_top(block, ';')
        .into_iter()
        .map(str::trim)
        .filter(|d| !d.is_empty())
        .filter_map(|d| declaration(d, dropped))
        .collect::<Vec<_>>()
        .join(";")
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
                    return scope.to_string();
                }
                if lower.starts_with(&format!("{root} ")) || lower.starts_with(&format!("{root}>")) {
                    return format!("{scope}{}", &s[root.len()..]);
                }
            }
            format!("{scope} {s}")
        })
        .collect::<Vec<_>>()
        .join(",")
}

fn rules(p: &mut Parser, scope: &str, out: &mut String, dropped: &mut Vec<String>) {
    loop {
        let start = p.position();
        let tok = match p.next() {
            Ok(t) => t.clone(),
            Err(_) => break,
        };
        match tok {
            Token::AtKeyword(name) => {
                let name = name.to_ascii_lowercase();
                let prelude_start = p.position();
                // Read up to the block or the semicolon.
                let mut block = false;
                loop {
                    match p.next() {
                        Ok(Token::CurlyBracketBlock) => {
                            block = true;
                            break;
                        }
                        Ok(Token::Semicolon) | Err(_) => break,
                        Ok(_) => {}
                    }
                }
                // Right after `{` (or `;`): the prelude is what came before it.
                let prelude = p.slice_from(prelude_start).trim_end_matches(['{', ';']).trim().to_string();
                if block && (name == "media" || name == "supports") {
                    let mut inner = String::new();
                    let _ = p.parse_nested_block(|p| {
                        rules(p, scope, &mut inner, dropped);
                        Ok::<(), cssparser::ParseError<()>>(())
                    });
                    out.push_str(&format!("@{name} {prelude}{{{inner}}}"));
                } else {
                    dropped.push(format!("@{name}"));
                    if block {
                        let _ = p.parse_nested_block(|p| {
                            while p.next().is_ok() {}
                            Ok::<(), cssparser::ParseError<()>>(())
                        });
                    }
                }
            }
            Token::CDO | Token::CDC | Token::WhiteSpace(_) | Token::Comment(_) => {}
            _ => {
                // A qualified rule: its prelude runs to the block.
                let mut block = matches!(tok, Token::CurlyBracketBlock);
                if !block {
                    loop {
                        match p.next() {
                            Ok(Token::CurlyBracketBlock) => {
                                block = true;
                                break;
                            }
                            Ok(_) => {}
                            Err(_) => break,
                        }
                    }
                }
                if !block {
                    break;
                }
                let prelude = p.slice_from(start).trim_end_matches('{').to_string();
                let mut body = String::new();
                let _ = p.parse_nested_block(|p| {
                    let s = p.position();
                    while p.next_including_whitespace_and_comments().is_ok() {}
                    body = filter_declarations(p.slice_from(s), dropped);
                    Ok::<(), cssparser::ParseError<()>>(())
                });
                if !body.is_empty() {
                    out.push_str(&format!("{}{{{body}}}", scope_selectors(&prelude, scope)));
                }
            }
        }
    }
}

/// A `<style>` element's text, filtered and scoped.
pub fn filter_stylesheet(css: &str, scope: &str, dropped: &mut Vec<String>) -> String {
    let mut p = Parser::new(css);
    let mut out = String::new();
    rules(&mut p, scope, &mut out, dropped);
    out
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn urls_never_pass() {
        let mut d = vec![];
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
        let out = filter_stylesheet(css, ".hm", &mut d);
        assert!(!out.to_ascii_lowercase().contains("http"), "{out}");
        assert!(out.contains(".hm .a{color:red}"), "{out}");
        assert!(out.contains(".hm{margin:0}"), "{out}");
        assert!(out.contains("position:static"), "{out}");
        assert!(out.contains("@media (max-width: 600px){.hm .e{width:100% !important}}"), "{out}");
        let attr = filter_declarations("color:#333;background:url(http://x/s.png);transform:translateY(-1000px)", &mut d);
        assert_eq!(attr, "color:#333");
    }
}
