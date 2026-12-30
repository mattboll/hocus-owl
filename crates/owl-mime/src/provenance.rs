//! Where a mail comes from and where its links go, for the reader and for
//! agents (decision 0005, search-mcp.md section 5): the account server's
//! own `Authentication-Results`, CONT-15's warnings on header fields a
//! forger plays with, and each link with its real target, flagged when its
//! text names another host (CONT-13). Nothing is fetched (CONT-19).

use mail_parser::MessageRef;

/// A link a reader sees, with where it really goes.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Link {
    /// Its visible text; a bare address's own text.
    pub text: String,
    /// `http`, `https` or `mailto`, as written.
    pub target: String,
    /// The text names a host, or an address, other than the target's.
    pub text_names_another_host: bool,
}

/// What a server that received the mail says it checked, from its
/// `Authentication-Results` field.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Authentication {
    /// The server's authserv-id: `mx.google.com` on Gmail.
    pub by: String,
    /// Each method's result as written (`pass`, `fail`, `softfail`…);
    /// `None` when the field does not name the method.
    pub spf: Option<String>,
    pub dkim: Option<String>,
    pub dmarc: Option<String>,
    /// The domain of each `dkim=pass` result (its `header.d`, else its
    /// `header.i`'s domain), lower case: whose signature the server checked.
    pub dkim_passed: Vec<String>,
}

/// The kept links of `found` (text, href), and how many others were
/// dropped: any scheme but `http`, `https` and `mailto`, and relative ones.
pub(crate) fn classify(found: Vec<(String, String)>) -> (Vec<Link>, u64) {
    let mut kept = Vec::new();
    let mut dropped = 0;
    for (text, target) in found {
        let target = target.trim().to_owned();
        let Some(target_host) = host_of(&target) else {
            dropped += 1;
            continue;
        };
        let text_names_another_host =
            named_host(&text).is_some_and(|named| bare(&named) != bare(&target_host));
        kept.push(Link {
            text,
            target,
            text_names_another_host,
        });
    }
    (kept, dropped)
}

/// The `http`, `https` and `mailto` addresses written in plain text, each
/// its own text.
pub(crate) fn links_in_text(text: &str) -> Vec<(String, String)> {
    let mut out = Vec::new();
    for word in text.split_whitespace() {
        let lower = word.to_ascii_lowercase();
        let Some(at) = ["https://", "http://", "mailto:"]
            .iter()
            .filter_map(|scheme| lower.find(scheme))
            .min()
        else {
            continue;
        };
        let url = word[at..].trim_end_matches(|c: char| {
            matches!(
                c,
                '.' | ',' | ';' | ':' | '!' | '?' | ')' | ']' | '}' | '>' | '"' | '\''
            )
        });
        if host_of(url).is_some() {
            out.push((url.to_owned(), url.to_owned()));
        }
    }
    out
}

/// The scheme of `target`, lower case, when it is one we keep.
fn scheme(target: &str) -> Option<&'static str> {
    let (scheme, _) = target.split_once(':')?;
    ["https", "http", "mailto"]
        .into_iter()
        .find(|s| s.eq_ignore_ascii_case(scheme))
}

/// Where a kept link goes: an `http(s)` URL's host, a `mailto`'s domain;
/// `None` for a link we do not keep.
fn host_of(target: &str) -> Option<String> {
    let scheme = scheme(target)?;
    let rest = &target[scheme.len() + 1..];
    if scheme == "mailto" {
        let address = rest.split('?').next().unwrap_or_default();
        let (_, domain) = address.rsplit_once('@')?;
        let domain = domain.trim().to_ascii_lowercase();
        return (!domain.is_empty()).then_some(domain);
    }
    let rest = rest.strip_prefix("//")?;
    let authority = rest.split(['/', '?', '#', '\\']).next().unwrap_or_default();
    // `https://bank.example@evil.example/` goes to evil.example.
    let host = authority.rsplit('@').next().unwrap_or_default();
    let host = if host.starts_with('[') {
        host.split(']').next().map(|h| format!("{h}]"))?
    } else {
        host.split(':').next().unwrap_or_default().to_owned()
    };
    let host = host.trim_end_matches('.').to_ascii_lowercase();
    (!host.is_empty()).then_some(host)
}

/// The host, or the address's domain, a link's text names, if it names
/// one: `https://bank.example/login`, `www.bank.example`,
/// `support@bank.example`.
fn named_host(text: &str) -> Option<String> {
    let text = text
        .trim()
        .trim_matches(|c: char| matches!(c, '<' | '>' | '"' | '\'' | '(' | ')'));
    if text.is_empty() || text.contains(char::is_whitespace) {
        return None;
    }
    if scheme(text).is_some() {
        return host_of(text);
    }
    let host = match text.rsplit_once('@') {
        Some((local, domain)) if !local.is_empty() => domain,
        Some(_) => return None,
        None => text.split(['/', '?', '#']).next().unwrap_or_default(),
    };
    let host = host.trim_end_matches('.').to_ascii_lowercase();
    let labels: Vec<&str> = host.split('.').collect();
    let is_domain = labels.len() >= 2
        && labels
            .iter()
            .all(|l| !l.is_empty() && l.chars().all(|c| c.is_alphanumeric() || c == '-'))
        && labels
            .last()
            .is_some_and(|tld| tld.len() >= 2 && tld.chars().all(char::is_alphabetic));
    is_domain.then_some(host)
}

/// A host without its `www.`.
fn bare(host: &str) -> &str {
    host.strip_prefix("www.").unwrap_or(host)
}

/// Each `Authentication-Results` field, unfolded, topmost first: the
/// receiving server adds its own above what came with the mail. Then how
/// many of them, the first ones, sit above every `Received` field: added
/// by the last hop, where a sender's forged one is always below a
/// `Received` (with none, all of them).
pub(crate) fn authentication_results(message: &MessageRef<'_>) -> (Vec<String>, usize) {
    let mut fields = Vec::new();
    let mut on_top = None;
    for header in message.headers() {
        let name = header.name();
        if name.as_str().eq_ignore_ascii_case("Received") {
            on_top.get_or_insert(fields.len());
        } else if name.as_str().eq_ignore_ascii_case("Authentication-Results") {
            fields.push(unfold(header.raw_value()));
        }
    }
    let on_top = on_top.unwrap_or(fields.len());
    (fields, on_top)
}

/// What the topmost field of `authserv_id` says; every other field is
/// ignored, being forgeable by whoever sent the mail.
pub fn authentication(fields: &[String], authserv_id: &str) -> Option<Authentication> {
    authentication_where(fields, |by| by.eq_ignore_ascii_case(authserv_id))
}

/// What the topmost field whose authserv-id `ours` accepts says: the
/// account's own server's, found by its name (`owl-facts`); every other
/// field is ignored, being forgeable by whoever sent the mail.
pub fn authentication_where(
    fields: &[String],
    ours: impl Fn(&str) -> bool,
) -> Option<Authentication> {
    fields.iter().find_map(|field| {
        let field = without_comments(field);
        let mut parts = field.split(';');
        let by = parts.next()?.split_whitespace().next()?;
        if !ours(by) {
            return None;
        }
        let mut found = Authentication {
            by: by.to_ascii_lowercase(),
            spf: None,
            dkim: None,
            dmarc: None,
            dkim_passed: Vec::new(),
        };
        for part in parts {
            if let Some(domain) = dkim_passed(part) {
                found.dkim_passed.push(domain);
            }
            let Some((method, result)) = part
                .split_whitespace()
                .next()
                .and_then(|token| token.split_once('='))
            else {
                continue;
            };
            let method = method.split('/').next().unwrap_or_default();
            let slot = match method.to_ascii_lowercase().as_str() {
                "spf" => &mut found.spf,
                "dkim" => &mut found.dkim,
                "dmarc" => &mut found.dmarc,
                _ => continue,
            };
            if slot.is_none() {
                *slot = Some(result.to_ascii_lowercase());
            }
        }
        Some(found)
    })
}

/// The signing domain of a `dkim=pass` result.
fn dkim_passed(part: &str) -> Option<String> {
    let mut tokens = part.split_whitespace();
    let (method, result) = tokens.next()?.split_once('=')?;
    if !method.eq_ignore_ascii_case("dkim") || !result.eq_ignore_ascii_case("pass") {
        return None;
    }
    let mut by_i = None;
    for token in tokens {
        let Some((name, value)) = token.split_once('=') else {
            continue;
        };
        let value = value.trim_matches('"').to_ascii_lowercase();
        match name.to_ascii_lowercase().as_str() {
            "header.d" if !value.is_empty() => return Some(value),
            "header.i" => {
                by_i = value
                    .rsplit_once('@')
                    .map(|(_, d)| d.to_owned())
                    .or(Some(value));
            }
            _ => {}
        }
    }
    by_i.filter(|d| !d.is_empty())
}

/// A field's value on one line.
fn unfold(raw: &[u8]) -> String {
    String::from_utf8_lossy(raw)
        .split(['\r', '\n'])
        .map(str::trim)
        .filter(|line| !line.is_empty())
        .collect::<Vec<_>>()
        .join(" ")
}

/// A structured field's value without its `( comments )`, nested ones too.
fn without_comments(value: &str) -> String {
    let mut out = String::with_capacity(value.len());
    let mut depth = 0u32;
    let mut quoted = false;
    let mut escaped = false;
    for c in value.chars() {
        if escaped {
            escaped = false;
            if depth == 0 {
                out.push(c);
            }
            continue;
        }
        match c {
            '\\' => escaped = true,
            '"' if depth == 0 => {
                quoted = !quoted;
                out.push(c);
            }
            '(' if !quoted => depth += 1,
            ')' if !quoted && depth > 0 => depth -= 1,
            _ if depth == 0 => out.push(c),
            _ => {}
        }
    }
    out
}

/// CONT-15: fields a forger doubles, a From with several mailboxes, a
/// name that shows another address than the real one; in plain words.
pub(crate) fn warnings(message: &MessageRef<'_>, from: &[crate::Address]) -> Vec<String> {
    let mut out = Vec::new();
    for name in ["From", "Sender", "Date", "Subject"] {
        let n = message.headers().all(name).count();
        if n > 1 {
            out.push(format!(
                "This mail has {n} {name} fields: what is shown may not be what its sender's \
                 server checked."
            ));
        }
    }
    if from.len() > 1 {
        out.push(format!(
            "This mail's From names {} senders: who sent it is uncertain.",
            from.len()
        ));
    }
    for address in from {
        let Some(name) = &address.name else { continue };
        let shown = name
            .split(|c: char| c.is_whitespace() || matches!(c, '<' | '>' | '"' | '\'' | '(' | ')'))
            .find(|word| word.contains('@') && named_host(word).is_some());
        if let Some(shown) = shown
            && !shown.eq_ignore_ascii_case(&address.address)
        {
            out.push(format!(
                "The sender's name shows the address {shown}, but the mail comes from {}.",
                address.address
            ));
        }
    }
    out
}
