//! A plain account's servers tried before they are kept (opening.md
//! section 3.3): its submission server's TLS and `AUTH PLAIN`, by
//! owl-smtp's probe (nothing signed in, nothing given), or found from the
//! address when none is given; and "Modifier les serveurs", the IMAP server
//! signed in to with the account's password, read only, before anything is
//! written. Adding (`try_sign_in`, `add_account`) and `set_account` share
//! it; only this process writes what it found.

use std::sync::Arc;

use owl_config::{Account, Provider, SmtpTls};
use owl_link::{Peer, Problem};
use owl_types::{AccountId, SendTrouble, Wire};
use serde_json::Value;

use crate::adding::{Network, Probed, open_once, sign_in_user};
use crate::code;
use crate::daemon::{Daemon, no_such_account, only_the_user, read};
use crate::finding;

/// What `set_account` asks of the servers.
#[derive(Debug, Default)]
pub(crate) struct Servers {
    pub imap: Option<String>,
    /// Empty: found from the address.
    pub smtp: Option<String>,
    pub smtp_tls: Option<SmtpTls>,
    pub user: Option<String>,
}

impl Servers {
    pub(crate) fn asked(&self) -> bool {
        self.imap.is_some() || self.smtp.is_some() || self.user.is_some()
    }
}

/// The submission server a plain account keeps, `host:port` and how its
/// TLS begins: `given` tried; none given, found from the address (the first
/// candidate that answers with `PLAIN` once TLS is up), else none.
pub(crate) async fn submission_for(
    network: &Network,
    account: &Account,
    given: Option<&str>,
    hint: Option<SmtpTls>,
) -> Result<(String, SmtpTls), Problem> {
    if account.provider == Provider::Gmail {
        // Gmail's is its own (`smtp.gmail.com:465`).
        return Ok((String::new(), SmtpTls::ByPort));
    }
    if let Some(given) = given.map(str::trim).filter(|g| !g.is_empty()) {
        let (host, port) = finding::parse_server(given)?;
        let tls = try_smtp(network, &host, port, hint).await?;
        return Ok((format!("{host}:{port}"), tls));
    }
    let imap_host = crate::adding::server_of(account)?.0;
    let candidates =
        finding::smtp_candidates(&network.resolver, &account.address, &imap_host).await?;
    for candidate in candidates {
        let tried = network
            .probe_smtp(&candidate.host, candidate.port, candidate.tls)
            .await;
        if let Probed::Offered(offered) = tried
            && offered.plain
        {
            tracing::info!(found_by = ?candidate.found_by, "a submission server found");
            return Ok((candidate.server(), candidate.tls));
        }
    }
    tracing::info!("no submission server found: the account sends nothing until one is set");
    Ok((String::new(), SmtpTls::ByPort))
}

/// `host:port` tried before it is kept: how its TLS begins, `hint`'s
/// first (else the port's habit), then the other. Refused in words when it
/// does not answer, or answers without TLS, without `AUTH PLAIN`, or with
/// a certificate that does not verify. A test without its responder keeps
/// it untried.
pub(crate) async fn try_smtp(
    network: &Network,
    host: &str,
    port: u16,
    hint: Option<SmtpTls>,
) -> Result<SmtpTls, Problem> {
    let first = hint.unwrap_or_default().on(port);
    let other = match first {
        SmtpTls::Starttls => SmtpTls::Implicit,
        _ => SmtpTls::Starttls,
    };
    let mut lacking = None;
    for tls in [first, other] {
        match network.probe_smtp(host, port, tls).await {
            Probed::NotTried => return Ok(first),
            Probed::Offered(offered) if offered.plain => return Ok(tls),
            Probed::Offered(_) => return Err(refused(SendTrouble::NoPlain, host, port)),
            Probed::Failed(e) => match e.trouble() {
                Some(SendTrouble::Certificate) => {
                    return Err(refused(SendTrouble::Certificate, host, port));
                }
                Some(trouble) => lacking = lacking.or(Some(trouble)),
                None => {}
            },
            Probed::Silent => {}
        }
    }
    Err(match lacking {
        Some(trouble) => refused(trouble, host, port),
        None => Problem::new(
            code::SMTP_SILENT,
            format!("{host}:{port} does not answer: check the SMTP server."),
        ),
    })
}

/// A submission server refused for what it lacks, its trouble's name the
/// code (the window's words follow it).
fn refused(trouble: SendTrouble, host: &str, port: u16) -> Problem {
    let words = match trouble {
        SendTrouble::NoTls => {
            format!("{host}:{port} offers no TLS, and Hocus Owl sends nothing without it.")
        }
        SendTrouble::NoPlain => {
            format!("{host}:{port} offers no sign-in by password (AUTH PLAIN).")
        }
        SendTrouble::Certificate => {
            format!("The connection to {host} could not be verified, so nothing was sent.")
        }
    };
    Problem::new(trouble.as_str(), words)
}

/// `set_account`'s servers ("Modifier les serveurs", opening.md section
/// 3.3): tried before they are kept, the IMAP server signed in to with the
/// account's password and logged out, the submission server probed (found
/// from the address when left empty, or when the account had none); then
/// written, and the account's sync started again on them. Nothing is kept
/// when one is refused.
pub(crate) async fn set_servers(
    daemon: &Arc<Daemon>,
    peer: &Peer,
    id: &AccountId,
    servers: Servers,
) -> Result<Value, Problem> {
    only_the_user(
        peer,
        "Agents cannot change Hocus Owl's settings: the user does, in its window.",
    )?;
    let current = read(&daemon.config)
        .accounts
        .iter()
        .find(|a| &a.id == id)
        .cloned()
        .ok_or_else(|| no_such_account(id.as_str()))?;
    if current.provider == Provider::Gmail {
        return Err(Problem::new(
            code::BAD_SETTING,
            "Gmail's servers are Gmail's own: there is nothing to change.",
        ));
    }
    if current.kept {
        return Err(Problem::new(
            code::KEPT,
            format!(
                "{} is a kept copy: it is never connected. Reconnect it first.",
                current.name
            ),
        ));
    }
    let mut tried = current.clone();
    if let Some(imap) = &servers.imap {
        let (host, port) = finding::parse_server(imap)?;
        tried.imap = Some(format!("{host}:{port}"));
    }
    if let Some(user) = &servers.user {
        tried.user = sign_in_user(Some(user), &tried.address);
    }
    // Signed in to, read only, with the password the keyring keeps.
    let signed = open_once(&daemon.network, tried.clone(), None, Wire::default()).await?;
    if let Err(error) = signed.session.logout().await {
        tracing::debug!(%error, "logging out after trying the servers");
    }
    let given = servers.smtp.as_deref().unwrap_or(&current.smtp);
    let hint = match &servers.smtp {
        Some(_) => servers.smtp_tls,
        None => Some(current.smtp_tls),
    };
    let (smtp, smtp_tls) = submission_for(&daemon.network, &tried, Some(given), hint).await?;
    daemon
        .configure_account(id, |entry| {
            entry.imap = tried.imap.clone();
            entry.user = tried.user.clone();
            entry.smtp = smtp;
            entry.smtp_tls = smtp_tls;
            Ok(())
        })
        .await?;
    tracing::info!(account = %id, "the account's servers tried and kept");
    crate::settings::account_now(daemon, id).await
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_server_refused_says_what_it_lacks_by_its_code() {
        for trouble in [
            SendTrouble::NoTls,
            SendTrouble::NoPlain,
            SendTrouble::Certificate,
        ] {
            let problem = refused(trouble, "smtp.club.example", 587);
            assert_eq!(problem.code, trouble.as_str());
            assert!(problem.words.contains("smtp.club.example"));
        }
    }
}
