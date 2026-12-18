//! What the TLS configuration must refuse: a server's certificate for
//! another name, an expired one, a self-signed one. Each handshake fails as
//! `TlsFailure::Certificate` (the kind IMAP and SMTP show as a certificate
//! problem, never bypassed), whatever the server says. The certificates
//! are made here, for hosts in `.example`; the server is a thread on the
//! loopback.

use std::io;
use std::net::{TcpListener, TcpStream};
use std::sync::Arc;
use std::thread;
use std::time::Duration;

use owl_net::TlsFailure;
use rcgen::{BasicConstraints, CertificateParams, DnType, IsCa, Issuer, KeyPair, date_time_ymd};
use rustls::pki_types::{CertificateDer, PrivateKeyDer, PrivatePkcs8KeyDer, ServerName};
use rustls::{CertificateError, ClientConfig, ClientConnection, ServerConfig, ServerConnection};

/// The host the client asks for.
const HOST: &str = "imap.example";

/// A certificate authority of the test's own.
struct Authority {
    params: CertificateParams,
    key: KeyPair,
    der: CertificateDer<'static>,
}

fn authority() -> Authority {
    let mut params = CertificateParams::new(Vec::<String>::new()).unwrap();
    params.is_ca = IsCa::Ca(BasicConstraints::Unconstrained);
    params
        .distinguished_name
        .push(DnType::CommonName, "owl-net test authority");
    let key = KeyPair::generate().unwrap();
    let der = params.self_signed(&key).unwrap().der().clone();
    Authority { params, key, der }
}

/// What a server presents: its certificate and its key.
struct Served {
    certificate: CertificateDer<'static>,
    key: PrivateKeyDer<'static>,
}

/// A certificate for `name` from `authority`; `expired` ended in 2021.
fn issued(authority: &Authority, name: &str, expired: bool) -> Served {
    let mut params = CertificateParams::new(vec![name.to_owned()]).unwrap();
    if expired {
        params.not_before = date_time_ymd(2020, 1, 1);
        params.not_after = date_time_ymd(2021, 1, 1);
    }
    let key = KeyPair::generate().unwrap();
    let issuer = Issuer::from_params(&authority.params, &authority.key);
    let certificate = params.signed_by(&key, &issuer).unwrap().der().clone();
    Served {
        certificate,
        key: PrivatePkcs8KeyDer::from(key.serialize_der()).into(),
    }
}

/// A certificate for `name` that signs itself.
fn self_signed(name: &str) -> Served {
    let params = CertificateParams::new(vec![name.to_owned()]).unwrap();
    let key = KeyPair::generate().unwrap();
    let certificate = params.self_signed(&key).unwrap().der().clone();
    Served {
        certificate,
        key: PrivatePkcs8KeyDer::from(key.serialize_der()).into(),
    }
}

/// A client with `config` shakes hands, for `HOST`, with a server
/// presenting `served`: the client's outcome, as IMAP and SMTP get it (an
/// `io::Error` around rustls's).
fn handshake(config: Arc<ClientConfig>, served: Served) -> io::Result<()> {
    let provider = Arc::new(rustls::crypto::ring::default_provider());
    let server_config = ServerConfig::builder_with_provider(provider)
        .with_safe_default_protocol_versions()
        .unwrap()
        .with_no_client_auth()
        .with_single_cert(vec![served.certificate], served.key)
        .unwrap();
    let listener = TcpListener::bind("127.0.0.1:0").unwrap();
    let address = listener.local_addr().unwrap();
    let server = thread::spawn(move || {
        let (mut socket, _) = listener.accept().unwrap();
        socket
            .set_read_timeout(Some(Duration::from_secs(10)))
            .unwrap();
        let mut tls = ServerConnection::new(Arc::new(server_config)).unwrap();
        // The client's alert, or its end, stops it.
        while tls.is_handshaking() {
            if tls.complete_io(&mut socket).is_err() {
                break;
            }
        }
    });

    let mut socket = TcpStream::connect(address).unwrap();
    socket
        .set_read_timeout(Some(Duration::from_secs(10)))
        .unwrap();
    let name = ServerName::try_from(HOST).unwrap();
    let mut tls = ClientConnection::new(config, name).unwrap();
    let outcome = loop {
        if !tls.is_handshaking() {
            break Ok(());
        }
        if let Err(e) = tls.complete_io(&mut socket) {
            break Err(e);
        }
    };
    drop(socket);
    server.join().unwrap();
    outcome
}

/// The refusal: a certificate failure, and rustls's reason for it.
fn refused(outcome: io::Result<()>) -> CertificateError {
    let error = outcome.expect_err("the handshake must be refused");
    assert_eq!(TlsFailure::of(&error), TlsFailure::Certificate, "{error}");
    match error
        .get_ref()
        .and_then(|inner| inner.downcast_ref::<rustls::Error>())
    {
        Some(rustls::Error::InvalidCertificate(why)) => why.clone(),
        other => panic!("not a certificate's refusal: {other:?}"),
    }
}

/// The control: the same server, its certificate right, is accepted, so a
/// refusal below is the certificate's.
#[test]
fn a_certificate_from_the_trusted_authority_for_the_host_is_accepted() {
    let authority = authority();
    let config = owl_net::trusting(&authority.der).unwrap();
    handshake(config, issued(&authority, HOST, false)).unwrap();
}

#[test]
fn a_certificate_for_another_name_is_refused() {
    let authority = authority();
    let config = owl_net::trusting(&authority.der).unwrap();
    let why = refused(handshake(
        config,
        issued(&authority, "other.example", false),
    ));
    assert!(
        matches!(
            why,
            CertificateError::NotValidForName | CertificateError::NotValidForNameContext { .. }
        ),
        "{why:?}"
    );
}

#[test]
fn an_expired_certificate_is_refused() {
    let authority = authority();
    let config = owl_net::trusting(&authority.der).unwrap();
    let why = refused(handshake(config, issued(&authority, HOST, true)));
    assert!(
        matches!(
            why,
            CertificateError::Expired | CertificateError::ExpiredContext { .. }
        ),
        "{why:?}"
    );
}

/// A self-signed certificate for the right name: refused by the process's
/// own configuration (the system's certificates), and by one trusting
/// another authority.
#[test]
fn a_self_signed_certificate_is_refused() {
    let system = owl_net::system().expect("the system's certificates are readable");
    let why = refused(handshake(system, self_signed(HOST)));
    assert!(matches!(why, CertificateError::UnknownIssuer), "{why:?}");

    let other = owl_net::trusting(&authority().der).unwrap();
    let why = refused(handshake(other, self_signed(HOST)));
    assert!(matches!(why, CertificateError::UnknownIssuer), "{why:?}");
}

#[test]
fn trusting_what_is_not_a_certificate_gives_no_configuration() {
    assert!(owl_net::trusting(b"not a certificate").is_none());
}
