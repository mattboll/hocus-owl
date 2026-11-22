//! Finding an address's IMAP server (window-reading.md, section 8), from
//! the address alone and in this order: Gmail's own domains; DNS SRV
//! `_imaps._tcp` (RFC 6186); an MX at Google, which is Google Workspace;
//! else `imap.<domain>:993`. The candidate is then tried (TLS,
//! `CAPABILITY`) before it shows. No third-party lookup service: the
//! system's DNS, through [`Resolve`], which the tests replace.

use std::collections::BTreeMap;
use std::future::Future;
use std::path::Path;
use std::sync::Arc;
use std::time::Duration;

use hickory_resolver::TokioResolver;
use hickory_resolver::proto::rr::{RData, RecordType};
use owl_imap::Wire;
use owl_link::{FoundBy, FoundServer, Problem};
use serde::Deserialize;

use crate::adding::Network;
use crate::code;

/// Gmail's IMAP server.
pub const GMAIL: (&str, u16) = ("imap.gmail.com", 993);
/// The port of IMAP over TLS.
const IMAPS: u16 = 993;
/// DNS gets this long for each question.
const DNS_WITHIN: Duration = Duration::from_secs(5);
/// The candidate gets this long to answer.
const TRY_WITHIN: Duration = Duration::from_secs(10);

/// A service record: where `_imaps._tcp` says the server is.
#[derive(Debug, Clone, PartialEq, Eq, Deserialize)]
pub struct Srv {
    pub priority: u16,
    pub weight: u16,
    pub port: u16,
    /// `.` when the domain says it has no such service.
    pub target: String,
}

/// The DNS questions finding a server asks.
pub trait Resolve {
    /// `_imaps._tcp.<domain>`'s records; none when DNS has none or does
    /// not answer.
    fn imaps_srv(&self, domain: &str) -> impl Future<Output = Vec<Srv>> + Send;
    /// The domain's mail exchangers' hosts; none likewise.
    fn mx(&self, domain: &str) -> impl Future<Output = Vec<String>> + Send;
}

/// The resolver the background process asks: the system's, or the
/// answers a test wrote (`OWL_TEST_DNS`, never a real lookup).
#[derive(Debug, Clone, Default)]
pub enum Resolver {
    System(Arc<TokioResolver>),
    /// The system's could not be set up: every question goes unanswered.
    #[default]
    Unset,
    Table(Arc<Table>),
}

/// A test's DNS: the answers by domain, in a JSON file.
#[derive(Debug, Clone, Default, Deserialize)]
pub struct Table {
    #[serde(default)]
    pub srv: BTreeMap<String, Vec<Srv>>,
    #[serde(default)]
    pub mx: BTreeMap<String, Vec<String>>,
}

impl Resolver {
    /// The system's resolver, as `/etc/resolv.conf` configures it.
    pub fn system() -> Resolver {
        match TokioResolver::builder_tokio().and_then(|b| b.build()) {
            Ok(resolver) => Resolver::System(Arc::new(resolver)),
            Err(e) => {
                tracing::warn!(error = %e, "no DNS resolver: servers are guessed from addresses");
                Resolver::Unset
            }
        }
    }

    /// A test's answers, from the JSON file at `path`.
    pub fn table(path: &Path) -> Result<Resolver, String> {
        let text = std::fs::read_to_string(path)
            .map_err(|e| format!("OWL_TEST_DNS, {}: {e}", path.display()))?;
        let table: Table = serde_json::from_str(&text)
            .map_err(|e| format!("OWL_TEST_DNS, {}: {e}", path.display()))?;
        Ok(Resolver::Table(Arc::new(table)))
    }
}

impl Resolve for Resolver {
    async fn imaps_srv(&self, domain: &str) -> Vec<Srv> {
        match self {
            Resolver::System(resolver) => {
                let name = format!("_imaps._tcp.{domain}.");
                let answers = ask(resolver, &name, RecordType::SRV).await;
                answers
                    .iter()
                    .filter_map(|data| match data {
                        RData::SRV(srv) => Some(Srv {
                            priority: srv.priority,
                            weight: srv.weight,
                            port: srv.port,
                            target: srv.target.to_ascii(),
                        }),
                        _ => None,
                    })
                    .collect()
            }
            Resolver::Unset => Vec::new(),
            Resolver::Table(table) => table.srv.get(domain).cloned().unwrap_or_default(),
        }
    }

    async fn mx(&self, domain: &str) -> Vec<String> {
        match self {
            Resolver::System(resolver) => {
                let answers = ask(resolver, &format!("{domain}."), RecordType::MX).await;
                answers
                    .iter()
                    .filter_map(|data| match data {
                        RData::MX(mx) => Some(mx.exchange.to_ascii()),
                        _ => None,
                    })
                    .collect()
            }
            Resolver::Unset => Vec::new(),
            Resolver::Table(table) => table.mx.get(domain).cloned().unwrap_or_default(),
        }
    }
}

/// The answers' data; none when DNS says nothing in time.
async fn ask(resolver: &TokioResolver, name: &str, kind: RecordType) -> Vec<RData> {
    match tokio::time::timeout(DNS_WITHIN, resolver.lookup(name, kind)).await {
        Ok(Ok(lookup)) => lookup.answers().iter().map(|r| r.data.clone()).collect(),
        Ok(Err(e)) => {
            tracing::debug!(error = %e, ?kind, "no DNS answer");
            Vec::new()
        }
        Err(_) => {
            tracing::debug!(?kind, "DNS did not answer in time");
            Vec::new()
        }
    }
}

/// Where an address's server is, and how that was found; not tried yet.
pub async fn candidate(
    resolver: &impl Resolve,
    address: &str,
) -> Result<(String, u16, FoundBy), Problem> {
    let domain = domain_of(address)?;
    if is_gmail_domain(&domain) {
        return Ok((GMAIL.0.to_owned(), GMAIL.1, FoundBy::Gmail));
    }
    let mut records: Vec<Srv> = resolver
        .imaps_srv(&domain)
        .await
        .into_iter()
        .filter(|r| r.port != 0 && !host(&r.target).is_empty())
        .collect();
    // The lowest priority first; of those, the heaviest (RFC 2782's
    // weights are for spreading load: one client takes the likeliest).
    records.sort_by_key(|r| (r.priority, std::cmp::Reverse(r.weight)));
    if let Some(best) = records.first() {
        return Ok((host(&best.target), best.port, FoundBy::Srv));
    }
    let google = resolver.mx(&domain).await.iter().any(|mx| at_google(mx));
    if google {
        return Ok((GMAIL.0.to_owned(), GMAIL.1, FoundBy::Mx));
    }
    Ok((format!("imap.{domain}"), IMAPS, FoundBy::Guess))
}

/// `find_server`: the candidate, and whether it answered.
pub async fn find_server(network: &Network, address: &str) -> Result<FoundServer, Problem> {
    let (host, port, found_by) = candidate(&network.resolver, address).await?;
    let server = network.server_at(&host, port)?;
    let answered = matches!(
        tokio::time::timeout(TRY_WITHIN, owl_imap::probe(&server, &Wire::default())).await,
        Ok(Ok(()))
    );
    tracing::info!(found_by = ?found_by, answered, "server found from an address");
    Ok(FoundServer {
        server: format!("{host}:{port}"),
        found_by,
        answered,
    })
}

/// The address's domain, lower case.
pub fn domain_of(address: &str) -> Result<String, Problem> {
    let address = address.trim();
    match address.rsplit_once('@') {
        Some((local, domain))
            if !local.is_empty()
                && domain.contains('.')
                && !address.contains(char::is_whitespace) =>
        {
            Ok(domain.trim_end_matches('.').to_lowercase())
        }
        _ => Err(Problem::new(
            code::BAD_ACCOUNT,
            format!("\"{address}\" is not an address."),
        )),
    }
}

pub fn is_gmail_domain(domain: &str) -> bool {
    matches!(domain, "gmail.com" | "googlemail.com")
}

/// A DNS name as a host: no final dot, lower case; empty for the root.
fn host(name: &str) -> String {
    name.trim_end_matches('.').to_lowercase()
}

/// Whether a mail exchanger is Google's: Google Workspace's domains.
fn at_google(mx: &str) -> bool {
    let mx = host(mx);
    ["google.com", "googlemail.com"]
        .iter()
        .any(|google| mx == *google || mx.ends_with(&format!(".{google}")))
}

/// `host:port`, as a person typed it.
pub fn parse_server(at: &str) -> Result<(String, u16), Problem> {
    at.trim()
        .rsplit_once(':')
        .and_then(|(host, port)| {
            let host = host.trim().trim_end_matches('.').to_lowercase();
            let valid = !host.is_empty()
                && host
                    .chars()
                    .all(|c| c.is_ascii_alphanumeric() || c == '.' || c == '-');
            let port = port.trim().parse::<u16>().ok().filter(|p| *p != 0)?;
            valid.then_some((host, port))
        })
        .ok_or_else(|| {
            Problem::new(
                code::BAD_ACCOUNT,
                format!(
                    "\"{}\" is not a server's host and port (imap.example.com:993).",
                    at.trim()
                ),
            )
        })
}

#[cfg(test)]
mod tests {
    use super::*;

    fn table(srv: &[(&str, Srv)], mx: &[(&str, &[&str])]) -> Resolver {
        let mut t = Table::default();
        for (domain, record) in srv {
            t.srv
                .entry((*domain).to_owned())
                .or_default()
                .push(record.clone());
        }
        for (domain, hosts) in mx {
            t.mx.insert(
                (*domain).to_owned(),
                hosts.iter().map(|h| (*h).to_owned()).collect(),
            );
        }
        Resolver::Table(Arc::new(t))
    }

    fn srv(priority: u16, weight: u16, port: u16, target: &str) -> Srv {
        Srv {
            priority,
            weight,
            port,
            target: target.to_owned(),
        }
    }

    async fn found(resolver: &Resolver, address: &str) -> (String, u16, FoundBy) {
        candidate(resolver, address).await.unwrap()
    }

    #[tokio::test]
    async fn gmail_then_srv_then_mx_at_google_then_a_guess() {
        let dns = table(
            &[
                ("srv.example", srv(10, 0, 993, "mail.srv.example.")),
                ("srv.example", srv(0, 5, 9993, "imap.srv.example.")),
                ("srv.example", srv(0, 50, 993, "heavy.srv.example.")),
                ("none.example", srv(0, 0, 0, ".")),
                // An SRV wins over an MX at Google.
                ("both.example", srv(0, 0, 993, "imap.both.example")),
            ],
            &[
                (
                    "workspace.example",
                    &["aspmx.l.google.com.", "alt1.aspmx.l.google.com."],
                ),
                ("both.example", &["aspmx.l.google.com."]),
                ("elsewhere.example", &["mx.elsewhere.example."]),
                ("lookalike.example", &["mx.notgoogle.com."]),
            ],
        );
        for gmail in ["ada@gmail.com", "Ada.Lovelace@GoogleMail.com"] {
            assert_eq!(
                found(&dns, gmail).await,
                ("imap.gmail.com".to_owned(), 993, FoundBy::Gmail)
            );
        }
        assert_eq!(
            found(&dns, "ada@srv.example").await,
            ("heavy.srv.example".to_owned(), 993, FoundBy::Srv)
        );
        assert_eq!(
            found(&dns, "ada@both.example").await,
            ("imap.both.example".to_owned(), 993, FoundBy::Srv)
        );
        assert_eq!(
            found(&dns, "ada@workspace.example").await,
            ("imap.gmail.com".to_owned(), 993, FoundBy::Mx)
        );
        for guessed in ["none.example", "elsewhere.example", "lookalike.example"] {
            assert_eq!(
                found(&dns, &format!("ada@{guessed}")).await,
                (format!("imap.{guessed}"), 993, FoundBy::Guess)
            );
        }
        assert!(candidate(&dns, "not an address").await.is_err());
    }

    #[test]
    fn a_server_is_a_host_and_a_port() {
        assert_eq!(
            parse_server(" IMAP.Example.org:993 ").unwrap(),
            ("imap.example.org".to_owned(), 993)
        );
        for wrong in [
            "imap.example.org",
            "imap.example.org:0",
            ":993",
            "a b:993",
            "x:http",
        ] {
            assert!(parse_server(wrong).is_err(), "{wrong}");
        }
    }
}
