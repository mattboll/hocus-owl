//! The two bodies (writing.md, section 5): the plain text as typed, the
//! quote under it with `> ` per depth (a forward's original under its
//! header block, as it was); and its HTML twin, made from the same text
//! (paragraphs, line breaks, `http(s)` addresses as links, nothing else)
//! with the quote in Gmail's markup, so that Gmail and Outlook show a
//! normal mail and fold the quote (CONT-33).

use crate::{Draft, Heading, Signature, SignatureImage, quote, rich};

/// Gmail's quote: its container, its attribution, its blockquote, plus
/// `type="cite"` (CONT-33).
const QUOTE_OPEN: &str = "<div class=\"gmail_quote\"><div dir=\"ltr\" class=\"gmail_attr\">";
const BLOCKQUOTE: &str = "<br></div><blockquote class=\"gmail_quote\" \
     style=\"margin:0px 0px 0px 0.8ex;border-left:1px solid rgb(204,204,204);padding-left:1ex\" \
     type=\"cite\">";
const QUOTE_CLOSE: &str = "</blockquote></div>";
/// Gmail's forward: the same container and header, the original after it.
const FORWARD_OPEN: &str = "<br></div><br><br>";
const FORWARD_CLOSE: &str = "</div>";

/// Gmail's signature block, which its page and app treat as one.
const SIGNATURE_OPEN: &str =
    "<br><div dir=\"ltr\" class=\"gmail_signature\" data-smartmail=\"gmail_signature\">";

/// The plain body and the HTML body. `renamed` gives each signature
/// image its Content-ID in this message.
pub(crate) fn bodies(
    draft: &Draft,
    signature: Option<&Signature>,
    renamed: &[(&SignatureImage, String)],
) -> (String, String) {
    let text = draft.text.replace("\r\n", "\n");
    let (mut plain, inner) = match &draft.formats {
        Some(formats) => (rich::plain(&text, formats), rich::html(&text, formats)),
        None => (text.clone(), text_html(&text)),
    };
    let mut html = format!("<div dir=\"ltr\">{inner}</div>");
    if let Some(signature) = signature {
        let sig = signature.text.replace("\r\n", "\n");
        let sig = sig.trim_matches('\n');
        let kept = plain.trim_end_matches('\n').len();
        plain.truncate(kept);
        if !plain.is_empty() {
            plain.push_str("\n\n");
        }
        plain.push_str("-- \n");
        plain.push_str(sig);
        plain.push('\n');
        html.push_str(SIGNATURE_OPEN);
        match &signature.html {
            // The kept HTML is the sanitizer's output; its references are
            // our own content hashes, so swapping one for this message's
            // Content-ID adds no markup.
            Some(kept) => {
                let mut kept = kept.clone();
                for (image, cid) in renamed {
                    kept = kept.replace(
                        &format!("\"cid:{}\"", image.reference),
                        &format!("\"cid:{cid}\""),
                    );
                }
                html.push_str(&kept);
            }
            None => html.push_str(&text_html(sig)),
        }
        html.push_str("</div>");
    }
    if let Some(q) = &draft.quote {
        let quoted = q.text.replace("\r\n", "\n");
        let quoted = quoted.trim_end_matches('\n');
        let kept = plain.trim_end_matches('\n').len();
        plain.truncate(kept);
        if !plain.is_empty() {
            plain.push_str("\n\n");
        }
        let inner = match &q.html {
            Some(raw) => quote::sanitize(raw, &q.loaded_images, &draft.inline),
            None => text_html(quoted),
        };
        html.push_str("<br>");
        html.push_str(QUOTE_OPEN);
        match &q.heading {
            Heading::Reply => {
                let (said, said_html) = quote::attribution(draft.lang, q);
                plain.push_str(&said);
                plain.push_str("\n\n");
                for (i, line) in quoted.split('\n').enumerate() {
                    if i > 0 {
                        plain.push('\n');
                    }
                    // An empty line takes no space after its `>`: a
                    // trailing space would only be escaped.
                    plain.push_str(if line.is_empty() { ">" } else { "> " });
                    plain.push_str(line);
                }
                html.push_str(&said_html);
                html.push_str(BLOCKQUOTE);
                html.push_str(&inner);
                html.push_str(QUOTE_CLOSE);
            }
            // Gmail's inline forward: the block, then the original as it
            // was, neither prefixed nor in a blockquote.
            Heading::Forward { subject, to } => {
                let (block, block_html) = quote::header_block(draft.lang, q, subject, to);
                plain.push_str(&block.join("\n"));
                plain.push_str("\n\n");
                plain.push_str(quoted);
                html.push_str(&block_html.join("<br>"));
                html.push_str(FORWARD_OPEN);
                html.push_str(&inner);
                html.push_str(FORWARD_CLOSE);
            }
        }
        plain.push('\n');
    }
    (plain, html)
}

/// Plain text as HTML, as Gmail writes what is typed: one `<div>` a line,
/// `<div><br></div>` for an empty one; runs of spaces kept; `http(s)`
/// addresses as links.
pub(crate) fn text_html(text: &str) -> String {
    let text = text.strip_suffix('\n').unwrap_or(text);
    let mut out = String::with_capacity(text.len() * 5 / 4 + 32);
    for line in text.split('\n') {
        if line.is_empty() {
            out.push_str("<div><br></div>");
        } else {
            out.push_str("<div>");
            out.push_str(&linked(line));
            out.push_str("</div>");
        }
    }
    out
}

/// A line escaped, its `http(s)` addresses as links.
pub(crate) fn linked(line: &str) -> String {
    let mut out = String::new();
    let mut rest = line;
    while let Some((before, url, after)) = next_url(rest) {
        out.push_str(&spaced(before));
        let url = escape(url);
        out.push_str(&format!("<a href=\"{url}\">{url}</a>"));
        rest = after;
    }
    out.push_str(&spaced(rest));
    out
}

/// The first `http://` or `https://` address of `text` that starts a word:
/// the text before it, the address, the text after. An address ends at a
/// space or a character that cannot be in one; punctuation that ends a
/// sentence, and a closing bracket it did not open, are left out.
fn next_url(text: &str) -> Option<(&str, &str, &str)> {
    let lower = text.to_ascii_lowercase();
    let mut from = 0;
    loop {
        let found = ["http://", "https://"]
            .iter()
            .filter_map(|s| lower[from..].find(s).map(|i| (from + i, s.len())))
            .min()?;
        let (start, scheme) = found;
        let starts_word = text[..start]
            .chars()
            .next_back()
            .is_none_or(|c| !c.is_alphanumeric());
        let len = text[start..]
            .find(|c: char| c.is_whitespace() || c.is_control() || "<>\"".contains(c))
            .unwrap_or(text.len() - start);
        let mut url = &text[start..start + len];
        loop {
            let trimmed = url.trim_end_matches(['.', ',', ';', ':', '!', '?', '\'']);
            let trimmed = match trimmed.chars().next_back() {
                Some(close @ (')' | ']')) => {
                    let open = if close == ')' { '(' } else { '[' };
                    let opens = trimmed.matches(open).count();
                    let closes = trimmed.matches(close).count();
                    if closes > opens {
                        &trimmed[..trimmed.len() - 1]
                    } else {
                        trimmed
                    }
                }
                _ => trimmed,
            };
            if trimmed.len() == url.len() {
                break;
            }
            url = trimmed;
        }
        if starts_word && url.len() > scheme {
            return Some((&text[..start], url, &text[start + url.len()..]));
        }
        from = start + scheme;
    }
}

/// Text escaped, its runs of spaces and its tabs kept as typed.
pub(crate) fn spaced(text: &str) -> String {
    let mut out = String::with_capacity(text.len());
    let mut space_before = true;
    for c in text.chars() {
        match c {
            ' ' if space_before => out.push_str("&nbsp;"),
            ' ' => out.push(' '),
            '\t' => out.push_str("&nbsp;&nbsp;&nbsp;&nbsp;"),
            c => out.push_str(&escape_char(c)),
        }
        space_before = matches!(c, ' ' | '\t');
    }
    out
}

pub(crate) fn escape(text: &str) -> String {
    text.chars().map(escape_char).collect()
}

fn escape_char(c: char) -> String {
    match c {
        '&' => "&amp;".to_owned(),
        '<' => "&lt;".to_owned(),
        '>' => "&gt;".to_owned(),
        '"' => "&quot;".to_owned(),
        c => c.to_string(),
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn lines_spaces_and_links() {
        assert_eq!(
            text_html("Bonjour,\n\n  voir https://x.example/a?b=1&c=2.\nfin <3\n"),
            "<div>Bonjour,</div><div><br></div>\
             <div>&nbsp;&nbsp;voir <a href=\"https://x.example/a?b=1&amp;c=2\">\
             https://x.example/a?b=1&amp;c=2</a>.</div><div>fin &lt;3</div>"
        );
    }

    #[test]
    fn where_links_end() {
        let url = |t| next_url(t).map(|(_, u, _)| u);
        assert_eq!(
            url("(see https://x.example/a_(b))"),
            Some("https://x.example/a_(b)")
        );
        assert_eq!(
            url("(see https://x.example/a)"),
            Some("https://x.example/a")
        );
        assert_eq!(url("HTTPS://X.example/, then"), Some("HTTPS://X.example/"));
        assert_eq!(url("xhttps://x.example"), None);
        assert_eq!(url("https:// nothing"), None);
        assert_eq!(url("ftp://x.example"), None);
    }
}
