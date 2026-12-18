//! Signing in (copy.md section 5), on the fakes: each row of the table
//! gives its outcome and its words; a refused token gets one new token,
//! then *needs sign-in* and no further login; a token that expires on the
//! way is renewed with no error; nothing secret in the logs (#34's rule).

use std::io::Write;
use std::net::{Ipv4Addr, SocketAddr};
use std::sync::{Arc, Mutex};
use std::time::{Duration, Instant};

use owl_bench::{Event, FakeGoa, Gmail, GoaAccount, Locale, Proxy, Refusal, Sandbox};
use owl_config::Account;
use owl_imap::{Server, Wire};
use owl_secrets::{
    AppPasswordSignIn, Credentials, GoaSignIn, Keyring, Secret, SignIn, SignInOutcome, Who,
};
use owl_sync::{Opener, Stopped};
use owl_types::{AccountId, Reason, Words};

const ADDRESS: &str = "_adalovelace@gmail.com";
/// As the user typed it at Google's sign-in: the dots rule finds it.
const IDENTITY: &str = "_Ada.Lovelace@gmail.com";
const GOA_ID: &str = "account_1763000000_0";

fn account() -> Account {
    let id = AccountId::try_from("travail".to_owned()).unwrap();
    Account::new(id, "Travail", ADDRESS)
}

fn opener<S: SignIn>(addr: SocketAddr, sign_in: S) -> Opener<S> {
    let server = Server::loopback(addr).expect("a loopback address");
    Opener::new(account(), server, sign_in, Wire::default())
}

/// The connections the proxy took: one per sign-in tried.
fn logins(proxy: &Proxy) -> usize {
    proxy
        .record()
        .iter()
        .filter(|e| matches!(e, Event::Accepted { .. }))
        .count()
}

/// What stopped the account, or the test fails.
async fn stopped<S: SignIn>(opener: &mut Opener<S>) -> Stopped {
    match opener.open().await {
        Ok(opened) => panic!("signed in: {opened:?}"),
        Err(stopped) => stopped,
    }
}

/// Each case of copy.md section 5 with its reason: the window's words
/// and actions follow it.
fn needs_sign_in(reason: Reason, words: &str) -> Stopped {
    Stopped::NeedsSignIn {
        words: Words::of(reason, words),
    }
}

/// The rows GNOME's accounts answer, before any server is reached.
#[tokio::test]
async fn gnome_s_accounts_rows() {
    let sandbox = Sandbox::new();
    // Nothing listens there: no row may reach a server.
    let nowhere = SocketAddr::from((Ipv4Addr::LOCALHOST, 1));
    let unavailable = Stopped::Unavailable {
        words: owl_types::Words::new(
            "GNOME's online accounts are not available here, so Travail cannot sign in.",
        ),
    };

    // No session bus.
    let mut no_bus = opener(nowhere, GoaSignIn::session(None));
    assert_eq!(stopped(&mut no_bus).await, unavailable);

    // A bus, and no GNOME's accounts on it.
    let bus = sandbox.bus();
    let mut absent = opener(nowhere, GoaSignIn::on(bus.connection().await));
    assert_eq!(stopped(&mut absent).await, unavailable);

    let goa = FakeGoa::start(
        &bus,
        [
            GoaAccount::google(GOA_ID, IDENTITY),
            GoaAccount::google("account_2", "_bruno@gmail.com"),
        ],
    );
    let connection = bus.connection().await;
    let sign_in = || GoaSignIn::on(connection.clone());
    let mut travail = opener(nowhere, sign_in());

    goa.set_mail_disabled(GOA_ID, true);
    assert_eq!(
        stopped(&mut travail).await,
        needs_sign_in(
            Reason::GoaMailOff,
            "Mail is turned off for _adalovelace@gmail.com in GNOME's online accounts."
        )
    );
    goa.set_mail_disabled(GOA_ID, false);

    let mut travail = opener(nowhere, sign_in());
    goa.set_attention_needed(GOA_ID, true);
    assert_eq!(
        stopped(&mut travail).await,
        needs_sign_in(
            Reason::GoaAttention,
            "Google asks you to sign in to _adalovelace@gmail.com again, in GNOME's online accounts."
        )
    );

    let mut travail = opener(nowhere, sign_in());
    goa.remove(GOA_ID);
    let missing = needs_sign_in(
        Reason::GoaMissing,
        "_adalovelace@gmail.com is no longer in GNOME's online accounts. Add it again, or sign \
         in another way.",
    );
    // The removal reaches the bus on the fake's own thread.
    let deadline = Instant::now() + Duration::from_secs(10);
    loop {
        let now = stopped(&mut travail).await;
        if now == missing {
            break;
        }
        assert!(Instant::now() < deadline, "{:?}: {}", now, now.words());
        travail.signed_in_again();
        tokio::time::sleep(Duration::from_millis(20)).await;
    }
}

/// The rows Gmail answers, through the proxy's Gmail layer: GNOME's
/// accounts' token, or an app password.
#[tokio::test]
async fn gmail_s_rows() {
    let sandbox = Sandbox::new();
    let keyring = sandbox.keyring().await;
    let bus = keyring.bus();
    let dovecot = sandbox.gmail_dovecot();
    let goa = FakeGoa::start(bus, [GoaAccount::google(GOA_ID, IDENTITY)]);
    let proxy = Proxy::gmail(
        dovecot.addr(),
        Gmail::new(Locale::French).tokens(goa.tokens()),
    );
    let layer = proxy.gmail_layer();
    let connection = bus.connection().await;
    let with_goa = || opener(proxy.addr(), GoaSignIn::on(connection.clone()));

    // Found by the dots rule; its id kept for the configuration.
    let mut travail = with_goa();
    let opened = travail.open().await.expect("signed in");
    assert_eq!(travail.account().goa_account.as_deref(), Some(GOA_ID));
    opened.session.logout().await.unwrap();

    layer.refuse_logins(Some(Refusal::ImapDisabled));
    assert_eq!(
        stopped(&mut with_goa()).await,
        Stopped::UserAction {
            words: Words::of(
                Reason::ImapOff,
                "IMAP is turned off for _adalovelace@gmail.com in Gmail's settings (Forwarding \
                 and POP/IMAP)."
            )
        }
    );

    layer.refuse_logins(Some(Refusal::TooManyConnections));
    let crowded = stopped(&mut with_goa()).await;
    assert!(
        matches!(crowded, Stopped::Retry { after, .. } if after > Duration::ZERO),
        "{crowded:?}"
    );
    assert_eq!(crowded.words().reason(), Some(Reason::Connections));
    assert_eq!(
        crowded.words().as_str(),
        "Gmail has too many connections open for _adalovelace@gmail.com, the phone's included. \
         Trying again with one."
    );
    layer.refuse_logins(None);

    layer.limit_next("AUTHENTICATE");
    let before = Instant::now();
    let hour = chrono::Duration::hours(1);
    let earliest = (chrono::Local::now() + hour).format("%H:%M").to_string();
    let limited = stopped(&mut with_goa()).await;
    let latest = (chrono::Local::now() + hour).format("%H:%M").to_string();
    let Stopped::Limited { until, .. } = &limited else {
        panic!("{limited:?}")
    };
    assert!(*until >= before + Duration::from_secs(3600), "{limited:?}");
    let words = |at: &str| {
        format!(
            "Gmail paused downloads for _adalovelace@gmail.com until about {at}; the phone may \
             be paused too."
        )
    };
    assert_eq!(limited.words().reason(), Some(Reason::ServerLimit));
    let said = limited.words().as_str();
    assert!(said == words(&earliest) || said == words(&latest), "{said}");

    // App passwords, by LOGIN.
    let travail = AccountId::try_from("travail".to_owned()).unwrap();
    let keys = Keyring::on(bus.connection().await);
    keys.store_app_password(&travail, &Secret::new("not-the-app-password"))
        .await
        .unwrap();
    let with_password = || opener(proxy.addr(), AppPasswordSignIn::new(keys.clone()));
    let before = logins(&proxy);
    let mut refused = with_password();
    assert_eq!(
        stopped(&mut refused).await,
        needs_sign_in(
            Reason::PasswordRefused,
            "Gmail refused the app password of _adalovelace@gmail.com. Changing the account's \
             password revokes them: create a new one."
        )
    );
    assert_eq!(logins(&proxy), before + 1, "a password is not tried twice");

    layer.refuse_logins(Some(Refusal::AppPasswordRequired));
    assert_eq!(
        stopped(&mut with_password()).await,
        needs_sign_in(
            Reason::AppPasswordRequired,
            "Gmail wants an app password for _adalovelace@gmail.com, not the account's password."
        )
    );
}

/// The rows of the network: a certificate no one trusts, no network.
#[tokio::test]
async fn certificate_and_offline_rows() {
    let sandbox = Sandbox::new();
    let bus = sandbox.bus();
    let goa = FakeGoa::start(&bus, [GoaAccount::google(GOA_ID, IDENTITY)]);

    let stranger = Stranger::start().await;
    let server = Server::tls("localhost", stranger.port);
    let mut travail = Opener::new(
        account(),
        server,
        GoaSignIn::on(bus.connection().await),
        Wire::default(),
    );
    let refused = stopped(&mut travail).await;
    assert!(
        matches!(refused, Stopped::Retry { after, .. } if after == Duration::from_secs(30 * 60)),
        "{refused:?}"
    );
    assert_eq!(refused.words().reason(), Some(Reason::Certificate));
    assert_eq!(
        refused.words().as_str(),
        "The connection to localhost could not be verified, so nothing was sent. Trying again \
         in 30 minutes."
    );

    let offline = Stopped::Offline {
        words: owl_types::Words::new("Offline: Travail's copy is readable and searchable here."),
    };
    // Nothing listens: a socket bound and never listening, which the kernel
    // refuses every connection to, and whose port it gives to no one else
    // while the test holds it. A port freed first is one another test's
    // server can be given.
    let held = tokio::net::TcpSocket::new_v4().unwrap();
    held.bind(SocketAddr::from((Ipv4Addr::LOCALHOST, 0)))
        .unwrap();
    let nowhere = held.local_addr().unwrap();
    let mut travail = opener(nowhere, GoaSignIn::on(bus.connection().await));
    assert_eq!(stopped(&mut travail).await, offline);
    drop(held);
    // A link that closes before a word.
    let dovecot = sandbox.gmail_dovecot();
    let proxy = Proxy::gmail(
        dovecot.addr(),
        Gmail::new(Locale::French).tokens(goa.tokens()),
    );
    proxy.refuse(true);
    let mut travail = opener(proxy.addr(), GoaSignIn::on(bus.connection().await));
    assert_eq!(stopped(&mut travail).await, offline);
}

/// SYNC-70: the token refused, one new token, refused too: *needs sign-in*,
/// and no further login until the user signed in again.
#[tokio::test]
async fn a_refused_token_gets_one_new_token_then_needs_sign_in() {
    let sandbox = Sandbox::new();
    let bus = sandbox.bus();
    let dovecot = sandbox.gmail_dovecot();
    let goa = FakeGoa::start(&bus, [GoaAccount::google(GOA_ID, IDENTITY)]);
    let proxy = Proxy::gmail(
        dovecot.addr(),
        Gmail::new(Locale::French).tokens(goa.tokens()),
    );
    let mut travail = opener(proxy.addr(), GoaSignIn::on(bus.connection().await));
    travail
        .open()
        .await
        .expect("signed in")
        .session
        .logout()
        .await
        .unwrap();
    assert_eq!(logins(&proxy), 1);

    // Revoked at Google: GOA cannot know, and gives the same token again.
    goa.revoke(GOA_ID);
    let asks_again = needs_sign_in(
        Reason::GoaAttention,
        "Google asks you to sign in to _adalovelace@gmail.com again, in GNOME's online accounts.",
    );
    assert_eq!(stopped(&mut travail).await, asks_again);
    assert_eq!(logins(&proxy), 3, "one try, and one with a new token");
    for _ in 0..3 {
        assert_eq!(stopped(&mut travail).await, asks_again);
    }
    assert_eq!(logins(&proxy), 3, "no login once it needs signing in");

    goa.sign_in_again(GOA_ID);
    travail.signed_in_again();
    let opened = travail.open().await.expect("signed in again");
    opened.session.logout().await.unwrap();
    assert_eq!(logins(&proxy), 4);
}

/// A token that expires between GOA's answer and Gmail's check: refused,
/// a new one taken, and the session opens, with no error to show.
#[tokio::test]
async fn an_expiring_token_is_renewed_with_no_error() {
    let sandbox = Sandbox::new();
    let bus = sandbox.bus();
    let dovecot = sandbox.gmail_dovecot();
    let mut short = GoaAccount::google(GOA_ID, IDENTITY);
    short.token_lifetime = Duration::from_secs(3);
    let goa = FakeGoa::start(&bus, [short]);
    let proxy = Proxy::gmail(
        dovecot.addr(),
        Gmail::new(Locale::French).tokens(goa.tokens()),
    );
    let late = Late {
        inner: GoaSignIn::on(bus.connection().await),
        first: Mutex::new(true),
    };
    let mut travail = opener(proxy.addr(), late);
    let opened = travail.open().await.expect("renewed, no error");
    assert_eq!(logins(&proxy), 2);
    let renew_at = opened.renew_at.expect("a token's renewal");
    assert!(renew_at > Instant::now(), "the new token's");
    opened.session.logout().await.unwrap();
}

/// GNOME's accounts, whose first token reaches Gmail only once expired.
struct Late {
    inner: GoaSignIn,
    first: Mutex<bool>,
}

impl SignIn for Late {
    async fn credentials(&self, who: &Who<'_>) -> SignInOutcome {
        let outcome = self.inner.credentials(who).await;
        let first = std::mem::replace(&mut *self.first.lock().unwrap(), false);
        if let (true, SignInOutcome::Credentials(Credentials::OAuth2 { expires, .. })) =
            (first, &outcome)
        {
            // GOA says whole seconds left, rounded down: past the second
            // after, the token is gone.
            let left = expires.saturating_duration_since(Instant::now());
            tokio::time::sleep(left + Duration::from_millis(1100)).await;
        }
        outcome
    }
}

/// #34's rule: async-imap writes the LOGIN line through the `log` crate,
/// which nothing bridges into our logs. Logging as the background process
/// does, at TRACE: no token, no password, no address in anything logged.
#[tokio::test]
async fn no_token_password_nor_address_in_the_logs() {
    let logs = Arc::new(Mutex::new(Vec::<u8>::new()));
    let writer = {
        let logs = logs.clone();
        move || Captured(logs.clone())
    };
    // Global, as the background process's: a bridge from `log` would come
    // with it.
    tracing_subscriber::fmt()
        .with_max_level(tracing::Level::TRACE)
        .with_writer(writer)
        .try_init()
        .expect("the first subscriber of this process");

    let sandbox = Sandbox::new();
    let keyring = sandbox.keyring().await;
    let bus = keyring.bus();
    let dovecot = sandbox.gmail_dovecot();
    let goa = FakeGoa::start(bus, [GoaAccount::google(GOA_ID, IDENTITY)]);
    let proxy = Proxy::gmail(
        dovecot.addr(),
        Gmail::new(Locale::French).tokens(goa.tokens()),
    );

    // A token taken, then refused twice.
    let mut travail = opener(proxy.addr(), GoaSignIn::on(bus.connection().await));
    let opened = travail.open().await.expect("signed in");
    opened.session.logout().await.unwrap();
    goa.revoke(GOA_ID);
    stopped(&mut travail).await;
    let tokens = goa.tokens().issued();
    assert!(!tokens.is_empty());

    // An app password, sent and refused.
    let password = "s3cret-app-password";
    let keys = Keyring::on(bus.connection().await);
    keys.store_app_password(&account().id, &Secret::new(password))
        .await
        .unwrap();
    let mut perso = opener(proxy.addr(), AppPasswordSignIn::new(keys));
    stopped(&mut perso).await;

    let logs = String::from_utf8(logs.lock().unwrap().clone()).unwrap();
    assert!(
        logs.contains("token from GNOME's accounts") && logs.contains("not signed in"),
        "nothing was logged:\n{logs}"
    );
    for token in &tokens {
        assert!(
            !logs.contains(token.as_str()),
            "a token is in the logs:\n{logs}"
        );
    }
    assert!(
        !logs.contains(password),
        "the password is in the logs:\n{logs}"
    );
    for address in [ADDRESS, IDENTITY, "adalovelace", "Lovelace"] {
        assert!(!logs.contains(address), "{address} is in the logs:\n{logs}");
    }
}

struct Captured(Arc<Mutex<Vec<u8>>>);

impl Write for Captured {
    fn write(&mut self, buf: &[u8]) -> std::io::Result<usize> {
        self.0.lock().unwrap().extend_from_slice(buf);
        Ok(buf.len())
    }

    fn flush(&mut self) -> std::io::Result<()> {
        Ok(())
    }
}

/// A TLS server whose certificate no system trusts: it presents it, and
/// nothing more.
struct Stranger {
    port: u16,
}

impl Stranger {
    async fn start() -> Stranger {
        use rustls::pki_types::{PrivateKeyDer, PrivatePkcs8KeyDer};

        let made = rcgen::generate_simple_self_signed(vec!["localhost".to_owned()]).unwrap();
        let key = PrivateKeyDer::Pkcs8(PrivatePkcs8KeyDer::from(made.signing_key.serialize_der()));
        let provider = Arc::new(rustls::crypto::ring::default_provider());
        let config = rustls::ServerConfig::builder_with_provider(provider)
            .with_safe_default_protocol_versions()
            .unwrap()
            .with_no_client_auth()
            .with_single_cert(vec![made.cert.der().clone()], key)
            .unwrap();
        let acceptor = tokio_rustls::TlsAcceptor::from(Arc::new(config));
        let listener = tokio::net::TcpListener::bind((Ipv4Addr::LOCALHOST, 0))
            .await
            .unwrap();
        let port = listener.local_addr().unwrap().port();
        tokio::spawn(async move {
            while let Ok((tcp, _)) = listener.accept().await {
                // The client refuses the certificate: the handshake fails.
                let _ = acceptor.accept(tcp).await;
            }
        });
        Stranger { port }
    }
}
