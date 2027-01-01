//! What the IMAP and SMTP connections share, below their protocols: one
//! TLS configuration for the process (the system's certificates, read
//! once), what a failed handshake was, when bytes last moved, and the
//! XOAUTH2 string both sign in with. And [`http`], the small client of
//! the window's remote images and the one-click unsubscribe.

pub mod http;

use std::io;
use std::sync::atomic::{AtomicU64, Ordering};
use std::sync::{Arc, OnceLock};
use std::time::{Duration, Instant};

use rustls::pki_types::CertificateDer;
use rustls::{ClientConfig, RootCertStore};

/// One TLS configuration for the process: the system's certificates, read
/// once whichever protocol asks first. `None` when none could be read:
/// no server can be verified.
pub fn system() -> Option<Arc<ClientConfig>> {
    static CONFIG: OnceLock<Option<Arc<ClientConfig>>> = OnceLock::new();
    CONFIG
        .get_or_init(|| {
            let found = rustls_native_certs::load_native_certs();
            let mut roots = RootCertStore::empty();
            let (added, _ignored) = roots.add_parsable_certificates(found.certs);
            if added == 0 {
                tracing::warn!("no system certificate could be read: TLS cannot verify servers");
                return None;
            }
            config(roots)
        })
        .clone()
}

/// A configuration that trusts `der` alone: the bench's own servers.
pub fn trusting(der: &[u8]) -> Option<Arc<ClientConfig>> {
    let mut roots = RootCertStore::empty();
    roots.add(CertificateDer::from(der.to_vec())).ok()?;
    config(roots)
}

fn config(roots: RootCertStore) -> Option<Arc<ClientConfig>> {
    let provider = Arc::new(rustls::crypto::ring::default_provider());
    let config = ClientConfig::builder_with_provider(provider)
        .with_safe_default_protocol_versions()
        .ok()?
        .with_root_certificates(roots)
        .with_no_client_auth();
    Some(Arc::new(config))
}

/// What a failed TLS handshake was.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum TlsFailure {
    /// The server's certificate did not verify: never bypassed.
    Certificate,
    /// TLS failed otherwise.
    Tls,
    /// The network's, before or during the handshake.
    Io(io::ErrorKind),
}

impl TlsFailure {
    /// The handshake's error, read.
    pub fn of(error: &io::Error) -> TlsFailure {
        let rustls = error
            .get_ref()
            .and_then(|inner| inner.downcast_ref::<rustls::Error>());
        match rustls {
            Some(rustls::Error::InvalidCertificate(_)) => TlsFailure::Certificate,
            Some(_) => TlsFailure::Tls,
            None => TlsFailure::Io(error.kind()),
        }
    }
}

/// When bytes last moved on a connection, readable from another task
/// while its session is busy (#84): a long answer still coming, or a long
/// message still going out, is not a dead link.
#[derive(Debug, Clone)]
pub struct Heard {
    base: Instant,
    /// Nanoseconds from `base`.
    at: Arc<AtomicU64>,
}

impl Default for Heard {
    fn default() -> Heard {
        Heard::new()
    }
}

impl Heard {
    /// From now: the connection's start counts as bytes moving.
    pub fn new() -> Heard {
        Heard {
            base: Instant::now(),
            at: Arc::new(AtomicU64::new(0)),
        }
    }

    /// Bytes moved now.
    pub fn mark(&self) {
        let nanos = u64::try_from(self.base.elapsed().as_nanos()).unwrap_or(u64::MAX);
        self.at.store(nanos, Ordering::Relaxed);
    }

    /// When bytes last moved (or the connection began).
    pub fn last(&self) -> Instant {
        let since = Duration::from_nanos(self.at.load(Ordering::Relaxed));
        self.base.checked_add(since).unwrap_or(self.base)
    }
}

/// The XOAUTH2 initial response, before any base64: what IMAP's
/// `AUTHENTICATE` and SMTP's `AUTH` send. It holds the token: never
/// logged.
pub fn xoauth2(user: &str, token: &str) -> String {
    format!("user={user}\x01auth=Bearer {token}\x01\x01")
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn heard_moves_forward_when_marked() {
        let heard = Heard::new();
        let start = heard.last();
        std::thread::sleep(Duration::from_millis(5));
        heard.mark();
        assert!(heard.last() > start);
        assert!(heard.clone().last() == heard.last(), "clones share it");
    }

    #[test]
    fn xoauth2_is_the_documented_string() {
        assert_eq!(
            xoauth2("a@example.com", "t"),
            "user=a@example.com\x01auth=Bearer t\x01\x01"
        );
    }

    #[test]
    fn a_handshake_s_io_error_is_the_network_s() {
        let error = io::Error::from(io::ErrorKind::ConnectionReset);
        assert_eq!(
            TlsFailure::of(&error),
            TlsFailure::Io(io::ErrorKind::ConnectionReset)
        );
        let bad = io::Error::new(
            io::ErrorKind::InvalidData,
            rustls::Error::InvalidCertificate(rustls::CertificateError::Expired),
        );
        assert_eq!(TlsFailure::of(&bad), TlsFailure::Certificate);
    }
}
