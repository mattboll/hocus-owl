//! Plain text drawn by the same path as HTML (section 6): we generate the
//! HTML, so selection, links and accessibility work one way. Paragraphs
//! from blank lines, quote levels from `>`, the signature after `-- `, web
//! addresses as links; in the theme's colours and Literata. The `t` view of
//! an HTML mail is the same page from html2text's text, its links numbered
//! and listed with their real targets.

use crate::protocol::Theme;

/// A link the generated page holds: its text and its target.
pub type Found = (String, String);

/// What the `t` view lists under the text: each link's target, and what a
/// deceptive one's text claims.
pub struct Note {
    pub target: String,
    pub text_says: Option<String>,
}

fn escape(text: &str) -> String {
    text.replace('&', "&amp;")
        .replace('<', "&lt;")
        .replace('>', "&gt;")
        .replace('"', "&quot;")
}

/// Where a web address ends in running text: before spaces and quotes,
/// and without the punctuation a sentence puts after it.
fn address_end(text: &str) -> usize {
    let end = text
        .find(|c: char| c.is_whitespace() || matches!(c, '<' | '>' | '"' | '\''))
        .unwrap_or(text.len());
    let mut end = end;
    while end > 0 {
        let c = text[..end].chars().next_back().unwrap_or(' ');
        let unbalanced_paren = c == ')' && !text[..end].contains('(');
        if matches!(c, '.' | ',' | ';' | ':' | '!' | '?') || unbalanced_paren {
            end -= c.len_utf8();
        } else {
            break;
        }
    }
    end
}

/// A line escaped, its web addresses made links when `links` is given.
fn inline(line: &str, links: Option<&mut Vec<Found>>) -> String {
    let Some(links) = links else {
        return escape(line);
    };
    let mut out = String::new();
    let mut rest = line;
    loop {
        let next = ["https://", "http://"]
            .iter()
            .filter_map(|scheme| rest.find(scheme))
            .min();
        let Some(start) = next else {
            out.push_str(&escape(rest));
            return out;
        };
        out.push_str(&escape(&rest[..start]));
        let url_len = address_end(&rest[start..]);
        let url = &rest[start..start + url_len];
        if url.len() <= "https://".len() {
            out.push_str(&escape(url));
        } else {
            links.push((url.to_owned(), url.to_owned()));
            out.push_str(&format!(
                "<a href=\"{}\" data-link=\"{}\">{}</a>",
                escape(url),
                links.len() - 1,
                escape(url)
            ));
        }
        rest = &rest[start + url_len.max(1)..];
    }
}

/// How deep a line is quoted, and its text without the marks.
fn quoted(line: &str) -> (usize, &str) {
    let mut level = 0;
    let mut rest = line;
    loop {
        let trimmed = rest.trim_start_matches(' ');
        match trimmed.strip_prefix('>') {
            Some(after) if level < 32 => {
                level += 1;
                rest = after.strip_prefix(' ').unwrap_or(after);
            }
            _ => return (level, rest),
        }
    }
}

/// The text as HTML: paragraphs in nested quotes, the signature apart.
/// With `links`, web addresses become links, numbered from there.
pub fn body(text: &str, mut links: Option<&mut Vec<Found>>) -> String {
    let mut out = String::new();
    let mut depth = 0;
    let mut paragraph: Vec<String> = Vec::new();
    let mut in_signature = false;

    fn flush(out: &mut String, paragraph: &mut Vec<String>) {
        if !paragraph.is_empty() {
            out.push_str("<p>");
            out.push_str(&paragraph.join("<br>"));
            out.push_str("</p>");
            paragraph.clear();
        }
    }

    for raw in text.lines() {
        let raw = raw.trim_end_matches('\r');
        let (level, line) = quoted(raw);
        if level != depth {
            flush(&mut out, &mut paragraph);
            while depth < level {
                out.push_str("<blockquote>");
                depth += 1;
            }
            while depth > level {
                out.push_str("</blockquote>");
                depth -= 1;
            }
        }
        if level == 0 && !in_signature && (line == "-- " || line == "--") {
            flush(&mut out, &mut paragraph);
            out.push_str("<div class=\"sig\">");
            in_signature = true;
            continue;
        }
        if line.trim().is_empty() {
            flush(&mut out, &mut paragraph);
        } else {
            paragraph.push(inline(line, links.as_deref_mut()));
        }
    }
    flush(&mut out, &mut paragraph);
    while depth > 0 {
        out.push_str("</blockquote>");
        depth -= 1;
    }
    if in_signature {
        out.push_str("</div>");
    }
    out
}

/// The list under the `t` view's text: `[n] target (what the text says)`,
/// each target a link numbered as the mail's.
pub fn notes(notes: &[Note]) -> String {
    if notes.is_empty() {
        return String::new();
    }
    let mut out = String::from("<div class=\"notes\">");
    for (i, note) in notes.iter().enumerate() {
        out.push_str(&format!(
            "<p>[{}] <a href=\"{}\" data-link=\"{i}\">{}</a>",
            i + 1,
            escape(&note.target),
            escape(&note.target)
        ));
        if let Some(says) = &note.text_says {
            out.push_str(&format!(" ({})", escape(says)));
        }
        out.push_str("</p>");
    }
    out.push_str("</div>");
    out
}

/// The page a generated body is drawn on.
pub fn page(body: &str, theme: Theme) -> String {
    let (bg, fg, dim, line, link) = match theme {
        Theme::Light => ("#ffffff", "#1d2230", "#5d6478", "#d5d9e3", "#2f5bd3"),
        Theme::Dark => ("#181d2b", "#e7e9f0", "#a3a9bc", "#3a4157", "#8fb3ff"),
    };
    format!(
        "<!doctype html><html><head><meta charset=\"utf-8\"><style>\
         html,body{{margin:0;padding:0;background:{bg}}}\
         .pt{{padding:16px 20px;font-family:Literata,serif;font-size:16px;line-height:1.6;\
         color:{fg};overflow-wrap:anywhere}}\
         .pt p{{margin:0 0 12px}}\
         .pt blockquote{{margin:0 0 12px;padding-left:12px;border-left:3px solid {line};color:{dim}}}\
         .pt .sig,.pt .notes{{color:{dim};font-size:14px}}\
         .pt .notes{{border-top:1px solid {line};padding-top:12px;margin-top:8px}}\
         .pt a{{color:{link}}}\
         </style></head><body><div class=\"pt\">{body}</div></body></html>"
    )
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn paragraphs_quotes_signature_and_links() {
        let mut links = Vec::new();
        let html = body(
            "Bonjour,\r\n\r\nVoir https://projet.example/plan.\r\n> Ta question\r\n>> la mienne\r\n\r\n-- \r\nGérard",
            Some(&mut links),
        );
        assert_eq!(
            html,
            "<p>Bonjour,</p><p>Voir <a href=\"https://projet.example/plan\" data-link=\"0\">\
             https://projet.example/plan</a>.</p><blockquote><p>Ta question</p><blockquote>\
             <p>la mienne</p></blockquote></blockquote><div class=\"sig\"><p>Gérard</p></div>"
        );
        assert_eq!(
            links,
            vec![(
                "https://projet.example/plan".to_owned(),
                "https://projet.example/plan".to_owned()
            )]
        );
        assert_eq!(body("<b>&</b>", None), "<p>&lt;b&gt;&amp;&lt;/b&gt;</p>");
    }
}
