//! A refused sign-in in the sheets' words, and whether a server or an
//! address is Gmail's, or a provider's that asks for an app password.

use owl_link::{Problem, code};
use owl_types::{Reason, SendTrouble};
use owl_words::{Lang, add as words, sign_in};

/// Who a refused sign-in was: its address, and its servers.
#[derive(Debug, Clone, Copy)]
pub struct Signing<'a> {
    pub address: &'a str,
    /// `host:port`, or none for GNOME's accounts (Gmail's).
    pub server: Option<&'a str>,
    /// The submission server tried, `host:port`, when one was.
    pub smtp: Option<&'a str>,
    /// The server is Gmail's: "Gmail" is said, else "le serveur".
    pub gmail: bool,
}

/// A provider that asks for an app password, not the account's password
/// (opening.md section 3.3, choice 7), known by the address or by the
/// IMAP server found: its name and the page where one is made ("Le
/// créer").
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum AppPasswords {
    Google,
    Fastmail,
    Icloud,
}

impl AppPasswords {
    /// The provider of an account at `imap` (`host:port`) for `address`.
    pub fn of(imap: &str, address: &str) -> Option<AppPasswords> {
        let host = imap
            .rsplit_once(':')
            .map_or(imap, |(h, _)| h)
            .to_ascii_lowercase();
        if is_gmail_server(imap) || is_gmail_address(address) {
            Some(AppPasswords::Google)
        } else if host == "fastmail.com" || host.ends_with(".fastmail.com") {
            Some(AppPasswords::Fastmail)
        } else if host == "imap.mail.me.com" {
            Some(AppPasswords::Icloud)
        } else {
            None
        }
    }

    /// Its name, as people write it.
    pub fn name(self) -> &'static str {
        match self {
            AppPasswords::Google => "Gmail",
            AppPasswords::Fastmail => "Fastmail",
            AppPasswords::Icloud => "iCloud",
        }
    }

    /// Where an app password is made.
    pub fn page(self) -> &'static str {
        match self {
            AppPasswords::Google => crate::desktop::APP_PASSWORDS,
            AppPasswords::Fastmail => crate::desktop::FASTMAIL_APP_PASSWORDS,
            AppPasswords::Icloud => crate::desktop::ICLOUD_APP_PASSWORDS,
        }
    }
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
    // The submission server tried before the attempt is held (opening.md
    // section 3.3), and Outlook's refusal: by their codes.
    let smtp = who.smtp.unwrap_or_default();
    if problem.code == code::MICROSOFT {
        let domain = address.rsplit_once('@').map_or("", |(_, d)| d);
        return words::microsoft(lang, domain);
    }
    if problem.code == code::SMTP_SILENT {
        return words::smtp_silent(lang, smtp);
    }
    match SendTrouble::parse(&problem.code) {
        Some(SendTrouble::NoTls) => return words::smtp_no_tls(lang, smtp),
        Some(SendTrouble::NoPlain) => return words::smtp_no_plain(lang, smtp),
        Some(SendTrouble::Certificate) => {
            let host = smtp.rsplit_once(':').map_or(smtp, |(h, _)| h);
            return words::certificate(lang, host);
        }
        None => {}
    }
    let reason = Reason::from_code(&problem.code);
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
            address: "_ada@gmail.com",
            server: Some("imap.gmail.com:993"),
            smtp: None,
            gmail: true,
        };
        let elsewhere = Signing {
            address: "leo@lycee.example",
            server: Some("imap.lycee.example:993"),
            smtp: Some("smtp.lycee.example:587"),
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
                    _ => assert!(words.contains("_ada@gmail.com"), "{reason:?}: {words}"),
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
            // The submission server, by its name; Outlook, by the domain.
            for code in [
                "smtp_silent",
                "smtp_no_tls",
                "smtp_no_plain",
                "smtp_certificate",
            ] {
                let words = refused(lang, &Problem::new(code, "English words"), elsewhere);
                assert!(words.contains("smtp.lycee.example"), "{code}: {words}");
                assert!(!words.contains("English"), "{words}");
            }
            let outlook = refused(lang, &Problem::new("microsoft", "x"), elsewhere);
            assert!(outlook.contains("lycee.example") && outlook.contains("Microsoft"));
        }
        assert_eq!(
            refused(
                Lang::French,
                &Problem::new("app_password_required", "x"),
                gmail
            ),
            "Gmail veut un mot de passe d’application pour _ada@gmail.com, pas le mot de passe du \
             compte."
        );
    }

    #[test]
    fn a_provider_asking_for_an_app_password_is_known_by_its_server() {
        let of = AppPasswords::of;
        assert_eq!(
            of("imap.gmail.com:993", "ada@workspace.example"),
            Some(AppPasswords::Google)
        );
        assert_eq!(of("", "_ada@gmail.com"), Some(AppPasswords::Google));
        assert_eq!(
            of("imap.fastmail.com:993", "t@club.example"),
            Some(AppPasswords::Fastmail)
        );
        assert_eq!(
            of("imap.mail.me.com:993", "_ada@icloud.com"),
            Some(AppPasswords::Icloud)
        );
        assert_eq!(of("imap.lycee.example:993", "leo@lycee.example"), None);
        assert_eq!(of("imap.notfastmail.com:993", "a@b.example"), None);
    }

    #[test]
    fn gmail_is_told_by_its_server_or_its_address() {
        assert!(is_gmail_server("imap.gmail.com:993"));
        assert!(is_gmail_server("IMAP.gmail.com"));
        assert!(!is_gmail_server("imap.lycee.example:993"));
        assert!(is_gmail_address("_Ada@GoogleMail.com"));
        assert!(!is_gmail_address("ada@workspace.example"));
    }
}
