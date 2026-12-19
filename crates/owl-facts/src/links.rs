//! A deceptive link (CONT-13, section 6's second check): its visible text
//! is an address or a domain, and its target's registrable domain is
//! another. Known tracking redirectors (`redirectors.txt`, data) are named,
//! never called deceptive. The text is what the reader sees (from layout,
//! CONT-18), so a link whose URL-looking text is hidden has none here.

use url::{Host, Url};

const REDIRECTORS: &str = include_str!("redirectors.txt");

/// What a deceptive link's text says and where it leads, each as its
/// registrable domain.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Deception {
    pub text_domain: String,
    pub target_domain: String,
}

/// Whether a link whose visible text is `text` and whose target is
/// `target` deceives. Web targets (`http`, `https`) are judged; a
/// `mailto:` one when its text is an address (daily-use.md, section 6.2:
/// "Écrire à" another domain than the text says).
pub fn deceptive(text: &str, target: &str) -> Option<Deception> {
    let parsed = Url::parse(target.trim()).ok()?;
    let target_host = match parsed.scheme() {
        "http" | "https" => {
            let host = host_of(&parsed)?;
            if redirector(&host).is_some() {
                return None;
            }
            host
        }
        "mailto" if text.contains('@') => mailto_host(parsed.path())?,
        _ => return None,
    };
    let text_host = text_host(text)?;
    let (text_domain, target_domain) = (registrable(&text_host), registrable(&target_host));
    (text_domain != target_domain).then_some(Deception {
        text_domain,
        target_domain,
    })
}

/// Each deceptive link's domains among `links` (text, target), once, in
/// their order: what the store keeps.
pub fn deceptions<'a>(links: impl IntoIterator<Item = (&'a str, &'a str)>) -> Vec<Deception> {
    let mut found: Vec<Deception> = Vec::new();
    for (text, target) in links {
        if let Some(d) = deceptive(text, target)
            && !found.contains(&d)
        {
            found.push(d);
        }
    }
    found
}

/// As the store keeps them: a line each, the text's domain then the
/// target's (registrable domains hold no white space).
pub fn to_column(deceptions: &[Deception]) -> String {
    deceptions
        .iter()
        .map(|d| format!("{} {}", d.text_domain, d.target_domain))
        .collect::<Vec<_>>()
        .join("\n")
}

/// What [`to_column`] wrote.
pub fn from_column(column: &str) -> Vec<Deception> {
    column
        .lines()
        .filter_map(|line| line.split_once(' '))
        .map(|(text, target)| Deception {
            text_domain: text.to_owned(),
            target_domain: target.to_owned(),
        })
        .collect()
}

/// The known redirector a host is, or is under.
pub fn redirector(host: &str) -> Option<&'static str> {
    let host = host.trim_end_matches('.').to_ascii_lowercase();
    REDIRECTORS
        .lines()
        .map(str::trim)
        .filter(|line| !line.is_empty() && !line.starts_with('#'))
        .find(|suffix| {
            host == *suffix
                || host
                    .strip_suffix(suffix)
                    .is_some_and(|rest| rest.ends_with('.'))
        })
}

/// A host's registrable domain (the Public Suffix List's, its default rule
/// for an unknown suffix), else the host itself: an address, a single
/// label.
pub fn registrable(host: &str) -> String {
    let host = host.trim_end_matches('.').to_ascii_lowercase();
    if host.parse::<std::net::IpAddr>().is_ok() {
        return host;
    }
    psl::domain_str(&host).unwrap_or(&host).to_owned()
}

/// The domain of a `mailto:` link's first address (its path, before any
/// `?`), as a host.
fn mailto_host(path: &str) -> Option<String> {
    let first = path.split([',', ';']).next()?.trim();
    let (_, domain) = first.rsplit_once('@')?;
    let domain = domain.trim_end_matches('>');
    if domain.contains('%') || !looks_like_domain(domain) {
        return None;
    }
    host_of(&Url::parse(&format!("http://{domain}/")).ok()?)
}

fn host_of(url: &Url) -> Option<String> {
    match url.host()? {
        Host::Domain(domain) => Some(domain.to_ascii_lowercase()),
        Host::Ipv4(ip) => Some(ip.to_string()),
        Host::Ipv6(ip) => Some(ip.to_string()),
    }
}

/// The host a link's text names: a web address, an e-mail address or a
/// bare domain, the whole text and nothing else.
fn text_host(text: &str) -> Option<String> {
    let text = text
        .trim()
        .trim_matches(|c: char| matches!(c, '<' | '>' | '"' | '\'' | '(' | ')' | '[' | ']'))
        .trim_end_matches(['.', ',', ';', ':', '!', '?']);
    if text.is_empty() || text.chars().any(char::is_whitespace) {
        return None;
    }
    if let Some((scheme, _)) = text.split_once("://") {
        if !scheme.eq_ignore_ascii_case("http") && !scheme.eq_ignore_ascii_case("https") {
            return None;
        }
        return host_of(&Url::parse(text).ok()?);
    }
    let bare = match text.rsplit_once('@') {
        Some((local, domain)) if !local.is_empty() && !local.contains(':') => domain,
        _ => text,
    };
    let candidate = bare.split(['/', '?', '#']).next()?;
    let candidate = candidate.split(':').next()?;
    if !looks_like_domain(candidate) {
        return None;
    }
    host_of(&Url::parse(&format!("http://{candidate}/")).ok()?)
}

/// Two labels or more, the last alphabetic (or punycode), as a domain
/// written in a sentence; not "v2.0" nor "3.14".
fn looks_like_domain(text: &str) -> bool {
    let labels: Vec<&str> = text.trim_end_matches('.').split('.').collect();
    if labels.len() < 2 || labels.iter().any(|l| l.is_empty() || l.len() > 63) {
        return false;
    }
    let Some(&tld) = labels.last() else {
        return false;
    };
    let tld_ok = tld.starts_with("xn--")
        || (tld.chars().count() >= 2 && tld.chars().all(char::is_alphabetic));
    tld_ok
        && labels.iter().all(|l| {
            l.chars().all(|c| c.is_alphanumeric() || c == '-')
                && !l.starts_with('-')
                && !l.ends_with('-')
        })
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn another_domain_in_the_text_deceives() {
        let d = deceptive(
            "https://www.colibri-livraisons.example/suivi",
            "https://colibri-livraison.example.ru/pay?id=88",
        )
        .unwrap();
        assert_eq!(d.text_domain, "colibri-livraisons.example");
        assert_eq!(d.target_domain, "example.ru");
        let d = deceptive("bank.example", "https://evil.example/login").unwrap();
        assert_eq!(d.target_domain, "evil.example");
        assert!(deceptive("support@bank.example", "https://evil.example/").is_some());
        // A mailto: link whose text is another domain's address.
        let d = deceptive(
            "support@bank.example",
            "mailto:collecte@evil.example?body=x",
        )
        .unwrap();
        assert_eq!(
            (d.text_domain.as_str(), d.target_domain.as_str()),
            ("bank.example", "evil.example")
        );
        assert!(deceptive("https://bank.example", "https://xn--bnk-sna.example/").is_some());
    }

    #[test]
    fn near_misses_do_not() {
        // The same registrable domain, another host.
        assert_eq!(
            deceptive("www.bank.example", "https://login.bank.example/a"),
            None
        );
        assert_eq!(deceptive("news.bbc.co.uk", "https://www.bbc.co.uk/x"), None);
        // Words, not a domain.
        assert_eq!(deceptive("Voir le suivi", "https://evil.example/"), None);
        assert_eq!(deceptive("v2.0", "https://evil.example/"), None);
        assert_eq!(deceptive("3.14", "https://evil.example/"), None);
        assert_eq!(deceptive("", "https://evil.example/"), None);
        // Not a web target, and its text no address.
        assert_eq!(deceptive("bank.example", "mailto:a@evil.example"), None);
        assert_eq!(deceptive("Écrire", "mailto:a@evil.example"), None);
        // An address, its own domain.
        assert_eq!(
            deceptive(
                "tresorier@club.example",
                "mailto:bureau@club.example?subject=x"
            ),
            None
        );
        // A tracking redirector is named, not called deceptive.
        assert_eq!(
            deceptive(
                "https://shop.example/soldes",
                "https://example.us1.list-manage.com/track/click?u=1"
            ),
            None
        );
        assert_eq!(
            redirector("example.us1.list-manage.com"),
            Some("list-manage.com")
        );
        assert_eq!(redirector("notlist-manage.com"), None);
    }

    #[test]
    fn deceptions_are_kept_once_and_read_back() {
        let found = deceptions([
            ("bank.example", "https://evil.example/a"),
            ("Voir", "https://evil.example/b"),
            ("bank.example", "https://evil.example/c"),
            ("shop.example", "https://other.example/"),
        ]);
        assert_eq!(found.len(), 2);
        assert_eq!(from_column(&to_column(&found)), found);
        assert_eq!(from_column(""), []);
    }

    #[test]
    fn registrable_domains() {
        assert_eq!(registrable("a.b.bbc.co.uk"), "bbc.co.uk");
        assert_eq!(registrable("Login.Bank.Example."), "bank.example");
        assert_eq!(registrable("127.0.0.1"), "127.0.0.1");
    }
}
