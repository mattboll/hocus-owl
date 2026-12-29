//! Text written into HTML or into the markup a desktop service reads: the
//! one place its special characters are escaped.

/// `text` in HTML, in an element or in a double-quoted attribute value:
/// `&`, `<`, `>` and `"` escaped.
pub fn escape(text: &str) -> String {
    escaped(text, true)
}

/// `text` in an element, never in an attribute: `&`, `<` and `>` escaped,
/// a quote kept as written. The markup of a notification's body or of the
/// tray's tooltip takes it: a service without markup shows that text as
/// is, and a quote, common in a subject, must not read `&quot;` there.
pub fn escape_text(text: &str) -> String {
    escaped(text, false)
}

fn escaped(text: &str, quotes: bool) -> String {
    let mut out = String::with_capacity(text.len());
    for c in text.chars() {
        match c {
            '&' => out.push_str("&amp;"),
            '<' => out.push_str("&lt;"),
            '>' => out.push_str("&gt;"),
            '"' if quotes => out.push_str("&quot;"),
            c => out.push(c),
        }
    }
    out
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn html_escapes_quotes_too() {
        assert_eq!(
            escape("R&D <b>\"x\"</b> 'y' é"),
            "R&amp;D &lt;b&gt;&quot;x&quot;&lt;/b&gt; 'y' é"
        );
        assert_eq!(escape("&amp;"), "&amp;amp;");
        assert_eq!(escape(""), "");
    }

    #[test]
    fn text_keeps_quotes() {
        assert_eq!(
            escape_text("R&D <bureau> \"x\""),
            "R&amp;D &lt;bureau&gt; \"x\""
        );
    }
}
