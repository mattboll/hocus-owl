//! Section 5's table of words (copy.md), in one place: what the user reads
//! when an account cannot sign in. In English until the catalogue (Sprint
//! 5); each names the account, by its name or its address.
//!
//! `name` is the account's name in the configuration ("Travail"),
//! `address` its address, `service` who refused ("Gmail", else the IMAP
//! server's host).

use owl_types::Words;

/// No session bus, or GNOME's accounts absent.
pub fn goa_unavailable(name: &str) -> Words {
    Words::new(format!(
        "GNOME's online accounts are not available here, so {name} cannot sign in."
    ))
}

/// GNOME's accounts answered with an error of their own, not a refusal.
pub fn goa_silent(name: &str) -> Words {
    Words::new(format!(
        "GNOME's online accounts did not answer, so {name} cannot sign in for now. Trying again."
    ))
}

/// No account of GNOME's for the address.
pub fn goa_missing(address: &str) -> Words {
    Words::new(format!(
        "{address} is no longer in GNOME's online accounts. Add it again, or sign in another way."
    ))
}

pub fn goa_mail_off(address: &str) -> Words {
    Words::new(format!(
        "Mail is turned off for {address} in GNOME's online accounts."
    ))
}

/// `AttentionNeeded`, or the token refused twice.
pub fn google_asks_again(address: &str) -> Words {
    Words::new(format!(
        "Google asks you to sign in to {address} again, in GNOME's online accounts."
    ))
}

pub fn app_password_refused(service: &str, address: &str) -> Words {
    Words::new(format!(
        "{service} refused the app password of {address}. Changing the account's password \
         revokes them: create a new one."
    ))
}

/// "Application-specific password required".
pub fn app_password_required(service: &str, address: &str) -> Words {
    Words::new(format!(
        "{service} wants an app password for {address}, not the account's password."
    ))
}

pub fn imap_off(address: &str) -> Words {
    Words::new(format!(
        "IMAP is turned off for {address} in Gmail's settings (Forwarding and POP/IMAP)."
    ))
}

pub fn too_many_connections(service: &str, address: &str) -> Words {
    Words::new(format!(
        "{service} has too many connections open for {address}, the phone's included. \
         Trying again with one."
    ))
}

/// `until`: the local time, for people ("14:20").
pub fn limited(service: &str, address: &str, until: &str) -> Words {
    Words::new(format!(
        "{service} paused downloads for {address} until about {until}; the phone may be \
         paused too."
    ))
}

pub fn certificate_refused(host: &str) -> Words {
    Words::new(format!(
        "The connection to {host} could not be verified, so nothing was sent. Trying again in \
         30 minutes."
    ))
}

pub fn offline(name: &str) -> Words {
    Words::new(format!(
        "Offline: {name}'s copy is readable and searchable here."
    ))
}

/// A passing failure that the table does not name: the connection broke,
/// or the server is busy.
pub fn trying_again(host: &str, name: &str) -> Words {
    Words::new(format!(
        "The connection to {host} failed while {name} was signing in. Trying again."
    ))
}

/// The server's answer leaves out what IMAP requires (`what`): the copy
/// stops, in error, and tries again later.
pub fn unusable(service: &str, name: &str, what: &str) -> Words {
    Words::new(format!(
        "{service}'s answer cannot be used ({what}), so {name}'s copy stopped. Trying again in \
         5 minutes."
    ))
}

/// A bug of ours: the account stops, in error.
pub fn bug(name: &str, what: &str) -> Words {
    Words::new(format!("{name} stopped on a bug of hocus-owl: {what}."))
}
