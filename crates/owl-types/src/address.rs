//! Addresses as a message is sent to them (writing.md, sections 2 and 5):
//! the rule an address must meet to go, which the composer applies as the
//! user types and `owl-compose` again before the bytes are built; and a
//! typed or pasted list of them read into names and addresses.

/// An address as a header and SMTP take it: ASCII, one `@`, a local part
/// of atom characters and dots, a domain of dotted labels. Quoted local
/// parts and international addresses are refused rather than written
/// wrong.
pub fn valid(address: &str) -> bool {
    let Some((local, domain)) = address.rsplit_once('@') else {
        return false;
    };
    let atom = |c: char| c.is_ascii_alphanumeric() || "!#$%&'*+-/=?^_`{|}~.".contains(c);
    let label = |l: &str| {
        !l.is_empty()
            && l.len() <= 63
            && !l.starts_with('-')
            && !l.ends_with('-')
            && l.chars().all(|c| c.is_ascii_alphanumeric() || c == '-')
    };
    !local.is_empty()
        && local.len() <= 64
        && local.chars().all(atom)
        && !local.starts_with('.')
        && !local.ends_with('.')
        && !local.contains("..")
        && domain.len() <= 253
        && domain.contains('.')
        && domain.split('.').all(label)
}

/// A recipient as the user wrote it: `Nom <a@b>`, `"Nom" <a@b>`, or the
/// address alone. The address is not checked here ([`valid`] says).
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Written {
    pub name: Option<String>,
    pub address: String,
}

/// The recipients of `text`, split at `,` and `;` outside quotes and
/// angle brackets: `Nom <a@b>, c@d` is two. Empty pieces are left out.
pub fn split_list(text: &str) -> Vec<Written> {
    let mut pieces = Vec::new();
    let mut piece = String::new();
    let (mut quoted, mut angled) = (false, false);
    for c in text.chars() {
        match c {
            '"' if !angled => quoted = !quoted,
            '<' if !quoted => angled = true,
            '>' if !quoted => angled = false,
            ',' | ';' if !quoted && !angled => {
                pieces.push(std::mem::take(&mut piece));
                continue;
            }
            _ => {}
        }
        piece.push(c);
    }
    pieces.push(piece);
    pieces.iter().filter_map(|p| written(p)).collect()
}

/// What is being typed: the recipients before the last `,` or `;`
/// (outside quotes and angle brackets), and what follows it, not ended
/// yet.
pub fn typed(text: &str) -> (Vec<Written>, &str) {
    let (mut quoted, mut angled) = (false, false);
    let mut last = None;
    for (at, c) in text.char_indices() {
        match c {
            '"' if !angled => quoted = !quoted,
            '<' if !quoted => angled = true,
            '>' if !quoted => angled = false,
            ',' | ';' if !quoted && !angled => last = Some(at),
            _ => {}
        }
    }
    match last {
        Some(at) => (split_list(&text[..at]), &text[at + 1..]),
        None => (Vec::new(), text),
    }
}

fn written(piece: &str) -> Option<Written> {
    let piece = piece.trim();
    if piece.is_empty() {
        return None;
    }
    let tidy = |s: &str| {
        let s = s.trim().trim_matches('"').trim();
        (!s.is_empty()).then(|| s.split_whitespace().collect::<Vec<_>>().join(" "))
    };
    match (piece.rfind('<'), piece.rfind('>')) {
        (Some(open), Some(close)) if open < close => Some(Written {
            name: tidy(&piece[..open]),
            address: piece[open + 1..close].trim().to_owned(),
        }),
        _ => Some(Written {
            name: None,
            address: piece.trim_matches(['<', '>']).trim().to_owned(),
        }),
    }
}

/// Whether `link` is a `mailto:` one, by its scheme alone (RFC 6068):
/// the command line, a message's links and List-Post ask it before
/// `owl-compose` reads the link.
pub fn is_mailto(link: &str) -> bool {
    link.trim()
        .get(..7)
        .is_some_and(|scheme| scheme.eq_ignore_ascii_case("mailto:"))
}

/// Whether Gmail may send from `alias` for the account at `account`
/// (richer-writing.md section 3.1, choice 5): on a gmail.com account, an
/// address at `gmail.com` or `googlemail.com`; on a Google Workspace
/// account, one at the account's own domain, or, when `found` (Envoyés
/// holds a mail Gmail itself sent from it), one at another domain: Gmail
/// sending from it is the only sign of a Workspace's secondary or alias
/// domains without the API. A consumer account has no domain of its own
/// and no Workspace owns Google's consumer domains, so neither takes an
/// address there on that sign. Gmail stops sending from other providers'
/// addresses in January 2027.
pub fn google_send_as(account: &str, alias: &str, found: bool) -> bool {
    fn domain(address: &str) -> Option<String> {
        address
            .trim()
            .rsplit_once('@')
            .map(|(_, d)| d.to_ascii_lowercase())
    }
    let (Some(own), Some(other)) = (domain(account), domain(alias)) else {
        return false;
    };
    if !valid(alias.trim()) {
        return false;
    }
    let consumer = |d: &str| d == "gmail.com" || d == "googlemail.com";
    if consumer(&own) {
        consumer(&other)
    } else {
        other == own || (found && !consumer(&other))
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn google_send_as_keeps_to_google_s_domains() {
        for found in [false, true] {
            assert!(google_send_as(
                "_alexmartin@gmail.com",
                "_alex.factures@googlemail.com",
                found
            ));
            assert!(google_send_as(
                "_alexmartin@gmail.com",
                "_alex.martin@gmail.com",
                found
            ));
            // A consumer account has no domain of its own, found or not.
            assert!(!google_send_as(
                "_alexmartin@gmail.com",
                "alex@ondine.example",
                found
            ));
            assert!(google_send_as(
                "alex@ondine.example",
                "contact@Ondine.example",
                found
            ));
            assert!(!google_send_as(
                "alex@ondine.example",
                "_contact@gmail.com",
                found
            ));
            assert!(!google_send_as(
                "alex@ondine.example",
                "not an address",
                found
            ));
        }
    }

    #[test]
    fn a_workspace_s_other_domain_once_gmail_sent_from_it() {
        assert!(!google_send_as(
            "alex@ondine.example",
            "contact@other.example",
            false
        ));
        assert!(google_send_as(
            "alex@ondine.example",
            "contact@other.example",
            true
        ));
    }

    #[test]
    fn addresses_that_parse() {
        for good in [
            "ana@example.com",
            "a.b+tag@x.example",
            "o'neil@mail.example",
        ] {
            assert!(valid(good), "{good}");
        }
        for bad in [
            "ana",
            "@example.com",
            "ana@",
            "ana@localhost",
            "ana@exa mple.com",
            "a..b@example.com",
            ".a@example.com",
            "\"a b\"@example.com",
            "anaïs@example.com",
            "ana@-x.example",
            "ana@example.com\r\nBcc: z@z.example",
        ] {
            assert!(!valid(bad), "{bad}");
        }
    }

    #[test]
    fn a_pasted_list_is_its_recipients() {
        let named = |name: &str, address: &str| Written {
            name: Some(name.to_owned()),
            address: address.to_owned(),
        };
        let bare = |address: &str| Written {
            name: None,
            address: address.to_owned(),
        };
        assert_eq!(
            split_list("Gérard Lenoir <gerard@lenoir.example>, claire@ondine.example"),
            [
                named("Gérard Lenoir", "gerard@lenoir.example"),
                bare("claire@ondine.example")
            ]
        );
        // A comma inside quotes is the name's; `;` separates too.
        assert_eq!(
            split_list("\"Lenoir, Gérard\" <g@l.example>; ;<b@x.example>"),
            [named("Lenoir, Gérard", "g@l.example"), bare("b@x.example")]
        );
        assert!(split_list(" , ;").is_empty());
        assert_eq!(
            typed("a@b.example, Claire <c"),
            (vec![bare("a@b.example")], " Claire <c")
        );
        assert_eq!(typed("\"a, b\" <a@"), (vec![], "\"a, b\" <a@"));
    }
}
