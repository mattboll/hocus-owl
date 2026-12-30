//! What a mail offers to unsubscribe (gmail-misses.md section 1.3): the
//! URIs of `List-Unsubscribe` (RFC 2369), whether `List-Unsubscribe-Post`
//! asks for one-click (RFC 8058), and the `DKIM-Signature` fields that
//! say which header fields a domain signed. Read only; `owl-facts` decides.

use mail_parser::MessageRef;

/// A `DKIM-Signature` field's signing domain and the header fields it
/// signed (RFC 6376 `d=` and `h=`), lower case. Not verified here: the
/// account's server says whether a signature of that domain passed.
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct DkimSignature {
    pub domain: String,
    pub headers: Vec<String>,
}

/// `List-Unsubscribe`'s URIs, each `<…>` in order, `mailto:` and `https:`
/// only: `http:` is dropped (a page over http leaks the token, and RFC 8058
/// needs https), as is anything else or garbage between brackets.
pub(crate) fn uris(value: &str) -> Vec<String> {
    let mut out = Vec::new();
    let mut rest = value;
    while let Some(open) = rest.find('<') {
        let after = rest.get(open + 1..).unwrap_or_default();
        let Some(close) = after.find('>') else { break };
        let uri: String = after
            .get(..close)
            .unwrap_or_default()
            .chars()
            .filter(|c| !c.is_whitespace())
            .collect();
        rest = after.get(close + 1..).unwrap_or_default();
        let lower = uri.to_ascii_lowercase();
        let kept = (lower.starts_with("mailto:") && uri.len() > "mailto:".len())
            || (lower.starts_with("https://") && uri.len() > "https://".len());
        if kept && !uri.chars().any(|c| c.is_control() || c == '<') {
            out.push(uri);
        }
    }
    out
}

/// Whether `List-Unsubscribe-Post` says exactly what RFC 8058 names.
pub(crate) fn one_click(value: &str) -> bool {
    value.trim() == "List-Unsubscribe=One-Click"
}

/// Every `DKIM-Signature` field's `d=` and `h=`, in order; a field
/// without a `d=` is left out.
pub(crate) fn dkim_signatures(message: &MessageRef<'_>) -> Vec<DkimSignature> {
    message
        .headers()
        .iter()
        .filter(|h| h.name().as_str().eq_ignore_ascii_case("DKIM-Signature"))
        .filter_map(|h| signature(&String::from_utf8_lossy(h.raw_value())))
        .collect()
}

fn signature(value: &str) -> Option<DkimSignature> {
    let mut domain = None;
    let mut headers = Vec::new();
    for tag in value.split(';') {
        let tag: String = tag.chars().filter(|c| !c.is_whitespace()).collect();
        let Some((name, value)) = tag.split_once('=') else {
            continue;
        };
        match name {
            "d" if !value.is_empty() => domain = Some(value.to_ascii_lowercase()),
            "h" => {
                headers = value
                    .split(':')
                    .filter(|h| !h.is_empty())
                    .map(str::to_ascii_lowercase)
                    .collect();
            }
            _ => {}
        }
    }
    Some(DkimSignature {
        domain: domain?,
        headers,
    })
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn uris_keep_mailto_and_https_in_order() {
        assert_eq!(
            uris(
                "<mailto:u@lists.example?subject=stop>, <http://x.example/u>, <https://x.example/u?t=1>"
            ),
            [
                "mailto:u@lists.example?subject=stop",
                "https://x.example/u?t=1"
            ]
        );
        assert_eq!(
            uris("<https://x.example/a\r\n b>"),
            ["https://x.example/ab"]
        );
        assert!(uris("<javascript:alert(1)> <https://> garbage <mailto:").is_empty());
    }

    #[test]
    fn one_click_is_exact() {
        assert!(one_click(" List-Unsubscribe=One-Click "));
        assert!(!one_click("List-Unsubscribe=one-click-maybe"));
    }

    #[test]
    fn a_signature_names_its_domain_and_headers() {
        let s = signature("v=1; a=rsa-sha256; d=News.Example; s=k;\r\n h=From:List-Unsubscribe:\r\n List-Unsubscribe-Post; b=abc").unwrap();
        assert_eq!(s.domain, "news.example");
        assert_eq!(
            s.headers,
            ["from", "list-unsubscribe", "list-unsubscribe-post"]
        );
        assert!(signature("v=1; h=from").is_none());
    }
}
