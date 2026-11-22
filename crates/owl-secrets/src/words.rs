//! Section 5's table of words (copy.md): what the user reads when an
//! account cannot sign in. The words are the catalogue's (`owl-words`,
//! section `sign_in`, keyed by the sync's reason); the background process
//! says them in English, as the CLI and the MCP server do, and the window
//! in the session's language. Each names the account, by its name or its
//! address.
//!
//! `name` is the account's name in the configuration ("Travail"),
//! `address` its address, `service` who refused ([`service`], else the
//! IMAP server's host).

use owl_types::{Reason, Words};
use owl_words::{Lang, sign_in};

/// The background process's language.
const LANG: Lang = Lang::English;

/// Who refused, when it is not a host: "Gmail" for a Gmail account (and
/// only for one), else "The server".
pub fn service(gmail: bool) -> &'static str {
    if gmail {
        sign_in::service::GMAIL.get(LANG)
    } else {
        sign_in::service::SERVER.get(LANG)
    }
}

/// No session bus, or GNOME's accounts absent.
pub fn goa_unavailable(name: &str) -> Words {
    Words::new(sign_in::goa_unavailable(LANG, name))
}

/// GNOME's accounts answered with an error of their own, not a refusal.
pub fn goa_silent(name: &str) -> Words {
    Words::new(sign_in::goa_silent(LANG, name))
}

/// No account of GNOME's for the address.
pub fn goa_missing(address: &str) -> Words {
    Words::of(Reason::GoaMissing, sign_in::goa_missing(LANG, address))
}

pub fn goa_mail_off(address: &str) -> Words {
    Words::of(Reason::GoaMailOff, sign_in::goa_mail_off(LANG, address))
}

/// `AttentionNeeded`, or the token refused twice.
pub fn google_asks_again(address: &str) -> Words {
    Words::of(Reason::GoaAttention, sign_in::goa_attention(LANG, address))
}

pub fn app_password_refused(service: &str, address: &str) -> Words {
    Words::of(
        Reason::PasswordRefused,
        sign_in::password_refused(LANG, sign_in::PasswordRefused { address, service }),
    )
}

/// "Application-specific password required".
pub fn app_password_required(service: &str, address: &str) -> Words {
    Words::of(
        Reason::AppPasswordRequired,
        sign_in::app_password_required(LANG, sign_in::AppPasswordRequired { address, service }),
    )
}

pub fn imap_off(address: &str) -> Words {
    Words::of(Reason::ImapOff, sign_in::imap_off(LANG, address))
}

pub fn too_many_connections(service: &str, address: &str) -> Words {
    Words::of(
        Reason::Connections,
        sign_in::connections(LANG, sign_in::Connections { address, service }),
    )
}

/// `until`: the local time, for people ("14:20").
pub fn limited(service: &str, address: &str, until: &str) -> Words {
    Words::of(
        Reason::ServerLimit,
        sign_in::server_limit(
            LANG,
            sign_in::ServerLimit {
                address,
                service,
                until,
            },
        ),
    )
}

pub fn certificate_refused(host: &str) -> Words {
    Words::of(Reason::Certificate, sign_in::certificate(LANG, host))
}

pub fn offline(name: &str) -> Words {
    Words::new(sign_in::offline(LANG, name))
}

/// A passing failure that the table does not name: the connection broke,
/// or the server is busy.
pub fn trying_again(host: &str, name: &str) -> Words {
    Words::new(sign_in::trying_again(
        LANG,
        sign_in::TryingAgain { host, name },
    ))
}

/// A bug of ours: the account stops, in error.
pub fn bug(name: &str, what: &str) -> Words {
    Words::of(Reason::Bug, sign_in::bug(LANG, sign_in::Bug { name, what }))
}

/// The server's answer leaves out what IMAP requires (`what`): the copy
/// stops, in error, and tries again later.
pub fn unusable(name: &str, what: &str) -> Words {
    Words::new(sign_in::unusable(LANG, sign_in::Unusable { name, what }))
}
