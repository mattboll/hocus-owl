//! A refused sign-in in the sheets' words, and whether a server or an
//! address is Gmail's.

use owl_link::Problem;
use owl_types::Reason;
use owl_words::{Lang, add as words, sign_in};

/// Who a refused sign-in was: its address, and its server.
#[derive(Debug, Clone, Copy)]
pub struct Signing<'a> {
    pub address: &'a str,
    /// `host:port`, or none for GNOME's accounts (Gmail's).
    pub server: Option<&'a str>,
    /// The server is Gmail's: "Gmail" is said, else "le serveur".
    pub gmail: bool,
}

/// A refused sign-in in the catalogue's words (copy.md section 5),
/// naming the address: its reason's, said for a sheet (no "trying
/// again": nothing is tried again until the user asks); another refusal
/// by its code.
pub fn refused(lang: Lang, problem: &Problem, who: Signing<'_>) -> String {
    let service = if who.gmail {
        sign_in::service::GMAIL.get(lang)
    } else {
        sign_in::service::SERVER.get(lang)
    };
    let address = who.address;
    let reason = Reason::ALL.into_iter().find(|r| r.as_str() == problem.code);
    match reason {
        Some(Reason::GoaAttention) => sign_in::goa_attention(lang, address),
        Some(Reason::GoaMissing) => sign_in::goa_missing(lang, address),
        Some(Reason::GoaMailOff) => sign_in::goa_mail_off(lang, address),
        Some(Reason::PasswordRefused) if who.gmail => {
            sign_in::password_refused(lang, sign_in::PasswordRefused { address, service })
        }
        Some(Reason::PasswordRefused) => words::PASSWORD_REFUSED.get(lang).to_owned(),
        Some(Reason::AppPasswordRequired) => {
            sign_in::app_password_required(lang, sign_in::AppPasswordRequired { address, service })
        }
        Some(Reason::ImapOff) => sign_in::imap_off(lang, address),
        Some(Reason::Connections) => {
            words::connections(lang, words::Connections { address, service })
        }
        Some(Reason::ServerLimit) => {
            words::server_limit(lang, words::ServerLimit { address, service })
        }
        Some(Reason::Certificate) => {
            let host = who
                .server
                .and_then(|s| s.rsplit_once(':').map(|(h, _)| h))
                .unwrap_or("imap.gmail.com");
            words::certificate(lang, host)
        }
        Some(Reason::Budget | Reason::Bug) | None => {
            crate::words::refusal(lang, problem).to_owned()
        }
    }
}

/// The server's host is Gmail's.
pub fn is_gmail_server(server: &str) -> bool {
    let host = server.rsplit_once(':').map_or(server, |(h, _)| h);
    host.eq_ignore_ascii_case("imap.gmail.com")
}

/// An address at Gmail itself.
pub fn is_gmail_address(address: &str) -> bool {
    address.rsplit_once('@').is_some_and(|(_, d)| {
        d.eq_ignore_ascii_case("gmail.com") || d.eq_ignore_ascii_case("googlemail.com")
    })
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn each_sign_in_refusal_has_its_words_naming_the_address() {
        let gmail = Signing {
            address: "ada@gmail.com",
            server: Some("imap.gmail.com:993"),
            gmail: true,
        };
        let elsewhere = Signing {
            address: "leo@lycee.example",
            server: Some("imap.lycee.example:993"),
            gmail: false,
        };
        for lang in Lang::ALL {
            let other = crate::words::refusal(lang, &Problem::new("other", "x"));
            let mut said = Vec::new();
            for reason in Reason::ALL {
                let problem = Problem::new(reason.as_str(), "English words");
                let words = refused(lang, &problem, gmail);
                match reason {
                    Reason::Budget | Reason::Bug => assert_eq!(words, other, "{reason:?}"),
                    Reason::Certificate => assert!(words.contains("imap.gmail.com"), "{words}"),
                    _ => assert!(words.contains("ada@gmail.com"), "{reason:?}: {words}"),
                }
                assert!(!words.contains("English"), "{words}");
                said.push(words);
            }
            let distinct: std::collections::BTreeSet<_> = said.iter().collect();
            assert_eq!(distinct.len(), Reason::ALL.len() - 1, "{said:?}");
            // Off Gmail, the server refuses its own password.
            let problem = Problem::new("password_refused", "x");
            assert_eq!(
                refused(lang, &problem, elsewhere),
                words::PASSWORD_REFUSED.get(lang)
            );
            assert!(!refused(lang, &Problem::new("connections", "x"), elsewhere).contains("Gmail"));
        }
        assert_eq!(
            refused(
                Lang::French,
                &Problem::new("app_password_required", "x"),
                gmail
            ),
            "Gmail veut un mot de passe d’application pour ada@gmail.com, pas le mot de passe du \
             compte."
        );
    }

    #[test]
    fn gmail_is_told_by_its_server_or_its_address() {
        assert!(is_gmail_server("imap.gmail.com:993"));
        assert!(is_gmail_server("IMAP.gmail.com"));
        assert!(!is_gmail_server("imap.lycee.example:993"));
        assert!(is_gmail_address("Ada@GoogleMail.com"));
        assert!(!is_gmail_address("ada@workspace.example"));
    }
}
