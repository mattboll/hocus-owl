//! Finding an address's servers (window-reading.md section 8, opening.md
//! section 3.3), from the address alone. IMAP, in this order: Gmail's own
//! domains; DNS SRV `_imaps._tcp` (RFC 6186); an MX at Google, which is
//! Google Workspace; else `imap.<domain>:993`. SMTP: SRV `_submissions._tcp`
//! (TLS from the first byte, RFC 8314), then `_submission._tcp` (STARTTLS,
//! RFC 6186); Gmail's for Gmail and an MX at Google; else the IMAP host
//! with `imap.` turned to `smtp.`, on 465 then 587. Each candidate is tried
//! (TLS, then `CAPABILITY` or `EHLO`) before it shows: the first SMTP one
//! that answers is the one found.
//!
//! An address whose mail is at Microsoft (Outlook, Microsoft 365) is
//! refused in words: its sign-in is Microsoft's own, not built (SYNC-71).
//! No third-party lookup service: the system's DNS, through [`Resolve`],
//! which the tests replace (`OWL_TEST_DNS`).

use std::collections::BTreeMap;
use std::future::Future;
use std::path::Path;
use std::sync::Arc;
use std::time::Duration;

use hickory_resolver::TokioResolver;
use hickory_resolver::proto::rr::{RData, RecordType};
use owl_config::SmtpTls;
use owl_imap::Wire;
use owl_link::{FoundBy, FoundServer, FoundSmtp, Problem};
use serde::Deserialize;

use crate::adding::{Network, Probed};
use crate::code;

/// Gmail's IMAP server.
pub const GMAIL: (&str, u16) = ("imap.gmail.com", 993);
/// Gmail's submission server, TLS from the first byte.
pub const GMAIL_SMTP: (&str, u16) = ("smtp.gmail.com", 465);
/// The port of IMAP over TLS.
const IMAPS: u16 = 993;
/// Submission over TLS from the first byte (RFC 8314).
const SUBMISSIONS: u16 = 465;
/// Submission after `STARTTLS` (RFC 6409).
const SUBMISSION: u16 = 587;
/// DNS gets this long for each question.
const DNS_WITHIN: Duration = Duration::from_secs(5);
/// A candidate gets this long to answer.
pub(crate) const TRY_WITHIN: Duration = Duration::from_secs(10);

/// A service record: where an SRV name says the server is.
#[derive(Debug, Clone, PartialEq, Eq, Deserialize)]
pub struct Srv {
    pub priority: u16,
    pub weight: u16,
    pub port: u16,
    /// `.` when the domain says it has no such service.
    pub target: String,
}

/// The services asked by SRV records.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Service {
    /// IMAP over TLS (RFC 6186).
    Imaps,
    /// Submission, TLS from the first byte (RFC 8314).
    Submissions,
    /// Submission after `STARTTLS` (RFC 6186).
    Submission,
}

impl Service {
    /// Its name's first labels: `_imaps._tcp`.
    pub fn label(self) -> &'static str {
        match self {
            Service::Imaps => "_imaps._tcp",
            Service::Submissions => "_submissions._tcp",
            Service::Submission => "_submission._tcp",
        }
    }
}

/// The DNS questions finding a server asks.
pub trait Resolve {
    /// `<service>.<domain>`'s records; none when DNS has none or does not
    /// answer.
    fn srv(&self, service: Service, domain: &str) -> impl Future<Output = Vec<Srv>> + Send;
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

/// A test's DNS: the answers by name, in a JSON file. An SRV name is
/// written whole (`_submissions._tcp.example.org`), or as its domain alone
/// for `_imaps._tcp`.
#[derive(Debug, Clone, Default, Deserialize)]
pub struct Table {
    #[serde(default)]
    pub srv: BTreeMap<String, Vec<Srv>>,
    #[serde(default)]
    pub mx: BTreeMap<String, Vec<String>>,
}

impl Table {
    fn srv(&self, service: Service, domain: &str) -> Vec<Srv> {
        let whole = format!("{}.{domain}", service.label());
        match self.srv.get(&whole) {
            Some(records) => records.clone(),
            None if service == Service::Imaps => self.srv.get(domain).cloned().unwrap_or_default(),
            None => Vec::new(),
        }
    }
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
    async fn srv(&self, service: Service, domain: &str) -> Vec<Srv> {
        match self {
            Resolver::System(resolver) => {
                let name = format!("{}.{domain}.", service.label());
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
            Resolver::Table(table) => table.srv(service, domain),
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

/// A submission server to try.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct SmtpCandidate {
    pub host: String,
    pub port: u16,
    pub tls: SmtpTls,
    pub found_by: FoundBy,
}

impl SmtpCandidate {
    fn at(host: &str, port: u16, tls: SmtpTls, found_by: FoundBy) -> SmtpCandidate {
        SmtpCandidate {
            host: host.to_owned(),
            port,
            tls,
            found_by,
        }
    }

    /// As the link and the configuration write it.
    pub fn server(&self) -> String {
        format!("{}:{}", self.host, self.port)
    }
}

/// Where an address's servers would be, not tried yet.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Candidates {
    pub imap: (String, u16, FoundBy),
    /// In the order they are tried.
    pub smtp: Vec<SmtpCandidate>,
}

/// Where an address's servers would be, and how that was found; refused
/// for an address whose mail is at Microsoft.
pub async fn candidates(resolver: &impl Resolve, address: &str) -> Result<Candidates, Problem> {
    let domain = domain_of(address)?;
    if is_gmail_domain(&domain) {
        return Ok(Candidates {
            imap: (GMAIL.0.to_owned(), GMAIL.1, FoundBy::Gmail),
            smtp: vec![gmail_smtp(FoundBy::Gmail)],
        });
    }
    if microsoft_domain(&domain) {
        return Err(microsoft(&domain));
    }
    let exchangers = resolver.mx(&domain).await;
    if exchangers.iter().any(|mx| at_microsoft(mx)) {
        return Err(microsoft(&domain));
    }
    let google = exchangers.iter().any(|mx| at_google(mx));
    let imap = match likeliest(resolver.srv(Service::Imaps, &domain).await).first() {
        Some(best) => (host(&best.target), best.port, FoundBy::Srv),
        None if google => (GMAIL.0.to_owned(), GMAIL.1, FoundBy::Mx),
        None => (format!("imap.{domain}"), IMAPS, FoundBy::Guess),
    };
    let mut smtp = Vec::new();
    for (service, tls) in [
        (Service::Submissions, SmtpTls::Implicit),
        (Service::Submission, SmtpTls::Starttls),
    ] {
        smtp.extend(
            likeliest(resolver.srv(service, &domain).await)
                .iter()
                .map(|r| SmtpCandidate::at(&host(&r.target), r.port, tls, FoundBy::Srv)),
        );
    }
    if smtp.is_empty() {
        if google {
            smtp.push(gmail_smtp(FoundBy::Mx));
        } else {
            let guess = smtp_host(&imap.0, &domain);
            smtp.push(SmtpCandidate::at(
                &guess,
                SUBMISSIONS,
                SmtpTls::Implicit,
                FoundBy::Guess,
            ));
            smtp.push(SmtpCandidate::at(
                &guess,
                SUBMISSION,
                SmtpTls::Starttls,
                FoundBy::Guess,
            ));
        }
    }
    Ok(Candidates { imap, smtp })
}

/// The submission servers to try for `address`, a guess following
/// `imap_host`, the account's IMAP host as set (opening.md section 3.3).
pub async fn smtp_candidates(
    resolver: &impl Resolve,
    address: &str,
    imap_host: &str,
) -> Result<Vec<SmtpCandidate>, Problem> {
    let domain = domain_of(address)?;
    let mut smtp = candidates(resolver, address).await?.smtp;
    for candidate in &mut smtp {
        if candidate.found_by == FoundBy::Guess {
            candidate.host = smtp_host(imap_host, &domain);
        }
    }
    Ok(smtp)
}

fn gmail_smtp(found_by: FoundBy) -> SmtpCandidate {
    SmtpCandidate::at(GMAIL_SMTP.0, GMAIL_SMTP.1, SmtpTls::Implicit, found_by)
}

/// Records naming a service, the likeliest first: the lowest priority,
/// then the heaviest (RFC 2782's weights are for spreading load: one client
/// takes the likeliest). A record saying there is none (`.`) is none.
fn likeliest(records: Vec<Srv>) -> Vec<Srv> {
    let mut records: Vec<Srv> = records
        .into_iter()
        .filter(|r| r.port != 0 && !host(&r.target).is_empty())
        .collect();
    records.sort_by_key(|r| (r.priority, std::cmp::Reverse(r.weight)));
    records
}

/// The submission host guessed from the IMAP host: its `imap.` turned to
/// `smtp.`, else `smtp.<domain>`.
fn smtp_host(imap: &str, domain: &str) -> String {
    match imap.strip_prefix("imap.") {
        Some(rest) if !rest.is_empty() => format!("smtp.{rest}"),
        _ => format!("smtp.{domain}"),
    }
}

/// `find_server`: the candidates, each tried; the first submission server
/// that answers, else the first one with `answered` false.
pub async fn find_server(network: &Network, address: &str) -> Result<FoundServer, Problem> {
    let found = candidates(&network.resolver, address).await?;
    let (host, port, found_by) = found.imap;
    let server = network.server_at(&host, port)?;
    let imap = async {
        matches!(
            tokio::time::timeout(TRY_WITHIN, owl_imap::probe(&server, &Wire::default())).await,
            Ok(Ok(()))
        )
    };
    let (answered, smtp) = tokio::join!(imap, first_answering(network, &found.smtp));
    tracing::info!(
        found_by = ?found_by,
        answered,
        smtp_found_by = ?smtp.as_ref().map(|s| s.found_by),
        smtp_answered = smtp.as_ref().is_some_and(|s| s.answered),
        "servers found from an address"
    );
    Ok(FoundServer {
        server: format!("{host}:{port}"),
        found_by,
        answered,
        smtp,
    })
}

/// The first of `candidates` that answers (TLS, then `EHLO`), in order;
/// else the first, not answering. `None` without any.
pub(crate) async fn first_answering(
    network: &Network,
    candidates: &[SmtpCandidate],
) -> Option<FoundSmtp> {
    let first = candidates.first()?;
    for candidate in candidates {
        let tried = network
            .probe_smtp(&candidate.host, candidate.port, candidate.tls)
            .await;
        if let Probed::Offered(_) = tried {
            return Some(found(candidate, true));
        }
    }
    Some(found(first, false))
}

fn found(candidate: &SmtpCandidate, answered: bool) -> FoundSmtp {
    FoundSmtp {
        server: candidate.server(),
        tls: candidate.tls,
        found_by: candidate.found_by,
        answered,
    }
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

/// Whether the address's mail is at Microsoft, from the address or its
/// domain's mail exchangers: refused in words (opening.md section 3.3).
pub async fn at_microsoft_address(resolver: &impl Resolve, address: &str) -> Result<(), Problem> {
    let domain = domain_of(address)?;
    if is_gmail_domain(&domain) {
        return Ok(());
    }
    if microsoft_domain(&domain) || resolver.mx(&domain).await.iter().any(|mx| at_microsoft(mx)) {
        return Err(microsoft(&domain));
    }
    Ok(())
}

/// Microsoft's own mail domains: `outlook.com`, `hotmail.*`, `live.*`,
/// `msn.com` (and Outlook's country domains, `outlook.fr`).
fn microsoft_domain(domain: &str) -> bool {
    let Some((first, rest)) = domain.split_once('.') else {
        return false;
    };
    // A public suffix, as `com`, `fr` or `co.uk` write one: a name of its
    // own under them is someone else's (`live.acme.example`).
    let labels: Vec<&str> = rest.split('.').collect();
    let alphabetic = labels
        .iter()
        .all(|label| !label.is_empty() && label.chars().all(|c| c.is_ascii_alphabetic()));
    let suffix = alphabetic
        && match labels.as_slice() {
            [_] => true,
            [second, _] => second.len() <= 3,
            _ => false,
        };
    match first {
        "outlook" | "hotmail" | "live" => suffix,
        "msn" => rest == "com",
        _ => false,
    }
}

/// Whether a mail exchanger is Microsoft's (Exchange Online, Outlook.com).
fn at_microsoft(mx: &str) -> bool {
    host(mx).ends_with(".protection.outlook.com")
}

/// Outlook's and Microsoft 365's refusal, in the background process's
/// words; the window says its own.
fn microsoft(domain: &str) -> Problem {
    Problem::new(
        code::MICROSOFT,
        format!(
            "Outlook and Microsoft 365 need a Microsoft sign-in, which Hocus Owl cannot do yet. \
             The mail of {domain} is at Microsoft."
        ),
    )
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
        for (name, record) in srv {
            t.srv
                .entry((*name).to_owned())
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
        candidates(resolver, address).await.unwrap().imap
    }

    async fn smtp_found(resolver: &Resolver, address: &str) -> Vec<(String, SmtpTls, FoundBy)> {
        candidates(resolver, address)
            .await
            .unwrap()
            .smtp
            .iter()
            .map(|c| (c.server(), c.tls, c.found_by))
            .collect()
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
        for gmail in ["_ada@gmail.com", "_Ada.Lovelace@GoogleMail.com"] {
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
        assert!(candidates(&dns, "not an address").await.is_err());
    }

    #[tokio::test]
    async fn submissions_then_submission_then_google_then_the_imap_host_on_465_then_587() {
        let dns = table(
            &[
                (
                    "_submission._tcp.club.example",
                    srv(0, 1, 587, "smtp.club.example."),
                ),
                (
                    "_submissions._tcp.club.example",
                    srv(10, 1, 465, "far.club.example."),
                ),
                (
                    "_submissions._tcp.club.example",
                    srv(0, 1, 465, "near.club.example."),
                ),
                (
                    "_submission._tcp.odd.example",
                    srv(0, 0, 2525, "mail.odd.example"),
                ),
                ("_submissions._tcp.none.example", srv(0, 0, 0, ".")),
                ("mail.example", srv(0, 0, 993, "imap.provider.example")),
            ],
            &[("workspace.example", &["aspmx.l.google.com."])],
        );
        use SmtpTls::{Implicit, Starttls};
        assert_eq!(
            smtp_found(&dns, "ada@club.example").await,
            [
                ("near.club.example:465".to_owned(), Implicit, FoundBy::Srv),
                ("far.club.example:465".to_owned(), Implicit, FoundBy::Srv),
                ("smtp.club.example:587".to_owned(), Starttls, FoundBy::Srv),
            ]
        );
        // STARTTLS where the record says, on whatever port it names.
        assert_eq!(
            smtp_found(&dns, "ada@odd.example").await,
            [("mail.odd.example:2525".to_owned(), Starttls, FoundBy::Srv)]
        );
        for google in ["_ada@gmail.com", "ada@workspace.example"] {
            let by = if google.ends_with("gmail.com") {
                FoundBy::Gmail
            } else {
                FoundBy::Mx
            };
            assert_eq!(
                smtp_found(&dns, google).await,
                [("smtp.gmail.com:465".to_owned(), Implicit, by)]
            );
        }
        // The IMAP host's own, turned to smtp.; else the domain's.
        assert_eq!(
            smtp_found(&dns, "ada@none.example").await,
            [
                ("smtp.none.example:465".to_owned(), Implicit, FoundBy::Guess),
                ("smtp.none.example:587".to_owned(), Starttls, FoundBy::Guess),
            ]
        );
        assert_eq!(
            smtp_found(&dns, "ada@mail.example").await,
            [
                (
                    "smtp.provider.example:465".to_owned(),
                    Implicit,
                    FoundBy::Guess
                ),
                (
                    "smtp.provider.example:587".to_owned(),
                    Starttls,
                    FoundBy::Guess
                ),
            ]
        );
    }

    #[tokio::test]
    async fn outlook_and_microsoft_365_are_refused_in_words() {
        let dns = table(
            &[],
            &[
                (
                    "cabinet-durand.example",
                    &["cabinet-durand-example.mail.protection.outlook.com."],
                ),
                ("acme.example", &["mx.acme.example."]),
            ],
        );
        for refused in [
            "_ada@outlook.com",
            "_ada@hotmail.com",
            "_ada@hotmail.fr",
            "_ada@live.co.uk",
            "_ada@msn.com",
            "_ada@outlook.fr",
            "alex@cabinet-durand.example",
        ] {
            let problem = candidates(&dns, refused).await.unwrap_err();
            assert_eq!(problem.code, code::MICROSOFT, "{refused}");
            assert!(problem.words.contains("Microsoft"), "{refused}");
            assert_eq!(
                at_microsoft_address(&dns, refused).await.unwrap_err().code,
                code::MICROSOFT
            );
        }
        for kept in [
            "ada@acme.example",
            "ada@live.acme.example",
            "ada@outlook-fan.example",
            "_ada@gmail.com",
        ] {
            assert!(candidates(&dns, kept).await.is_ok(), "{kept}");
            assert!(at_microsoft_address(&dns, kept).await.is_ok(), "{kept}");
        }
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
