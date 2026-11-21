use std::io::Write;
use std::sync::{Arc, Mutex};

use owl_bench::Sandbox;
use owl_secrets::{
    AppPasswordSignIn, Credentials, GoaSignIn, Keyring, Secret, SignIn, SignInOutcome,
};

use crate::account;

const ADDRESS: &str = "ada@example.com";

#[tokio::test]
async fn a_missing_secret_service_is_unavailable() {
    let sandbox = Sandbox::new();
    // A bus, and no keyring on it.
    let bus = sandbox.bus();
    let sign_in = AppPasswordSignIn::new(Keyring::on(bus.connection().await));
    let outcome = sign_in.credentials(&account("travail"), ADDRESS).await;
    let SignInOutcome::Unavailable { words } = outcome else {
        panic!("{outcome:?}")
    };
    assert!(words.starts_with("No keyring is running"), "{words}");

    // GNOME's accounts wait for Sprint 3, and say so.
    let outcome = GoaSignIn.credentials(&account("travail"), ADDRESS).await;
    assert!(matches!(outcome, SignInOutcome::Unavailable { words } if words.contains("Sprint 3")));
}

#[tokio::test]
async fn a_removed_secret_needs_sign_in() {
    let sandbox = Sandbox::new();
    let private = sandbox.keyring().await;
    let keyring = Keyring::on(private.bus().connection().await);
    let travail = account("travail");
    let sign_in = AppPasswordSignIn::new(keyring.clone());

    keyring
        .store_app_password(&travail, &Secret::new("an-app-password"))
        .await
        .unwrap();
    let outcome = sign_in.credentials(&travail, ADDRESS).await;
    let SignInOutcome::Credentials(Credentials::AppPassword { user, password }) = outcome else {
        panic!("{outcome:?}")
    };
    assert_eq!(
        (user.as_str(), password.expose()),
        (ADDRESS, "an-app-password")
    );

    keyring.remove_app_password(&travail).await.unwrap();
    let outcome = sign_in.credentials(&travail, ADDRESS).await;
    assert!(
        matches!(outcome, SignInOutcome::NeedsSignIn { .. }),
        "{outcome:?}"
    );
}

/// Everything logged, at every level and from every crate, while a secret
/// is stored, read and removed, and the outcomes as logs would print them.
#[tokio::test]
async fn no_secret_appears_in_logs() {
    let logs = Arc::new(Mutex::new(Vec::<u8>::new()));
    let writer = {
        let logs = logs.clone();
        move || Captured(logs.clone())
    };
    let _logging = tracing::subscriber::set_default(
        tracing_subscriber::fmt()
            .with_max_level(tracing::Level::TRACE)
            .with_writer(writer)
            .finish(),
    );

    let sandbox = Sandbox::new();
    let private = sandbox.keyring().await;
    let keyring = Keyring::on(private.bus().connection().await);
    let travail = account("travail");
    let sign_in = AppPasswordSignIn::new(keyring.clone());
    let secret = "s3cret-app-password";
    keyring
        .store_app_password(&travail, &Secret::new(secret))
        .await
        .unwrap();
    let found = sign_in.credentials(&travail, ADDRESS).await;
    tracing::info!(?found, "outcome");
    keyring.remove_app_password(&travail).await.unwrap();
    let gone = sign_in.credentials(&travail, ADDRESS).await;
    tracing::info!(?gone, "outcome");

    let logs = String::from_utf8(logs.lock().unwrap().clone()).unwrap();
    assert!(
        logs.contains("app password stored"),
        "nothing was logged:\n{logs}"
    );
    assert!(!logs.contains(secret), "the secret is in the logs:\n{logs}");
    assert!(
        !logs.contains(ADDRESS),
        "the address is in the logs:\n{logs}"
    );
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
