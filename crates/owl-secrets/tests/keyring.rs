use owl_bench::Sandbox;
use owl_secrets::{Keyring, KeyringError, Secret};

use crate::{Logs, account};

/// The app password each refusal below is given, and must never log.
const PASSWORD: &str = "s3cret-app-password";

#[tokio::test]
async fn an_app_password_is_stored_read_replaced_and_removed() {
    let sandbox = Sandbox::new();
    let private = sandbox.keyring().await;
    let connection = private.bus().connection().await;
    let keyring = Keyring::on(connection.clone());
    let travail = account("travail");
    let perso = account("perso");

    keyring
        .store_app_password(&travail, &Secret::new("first-app-password"))
        .await
        .unwrap();
    keyring
        .store_app_password(&perso, &Secret::new("perso-app-password"))
        .await
        .unwrap();
    let read = keyring.app_password(&travail).await.unwrap().unwrap();
    assert_eq!(read.expose(), "first-app-password");

    keyring
        .store_app_password(&travail, &Secret::new("second-app-password"))
        .await
        .unwrap();
    let read = keyring.app_password(&travail).await.unwrap().unwrap();
    assert_eq!(read.expose(), "second-app-password");
    // Replaced, not added: one item for the account, with the spec's
    // attributes.
    let service = oo7::dbus::Service::new_with_connection(&connection)
        .await
        .unwrap();
    let collection = service.with_alias("default").await.unwrap().unwrap();
    let items = collection
        .search_items(&[("application", "hocus-owl"), ("account", "travail")])
        .await
        .unwrap();
    assert_eq!(items.len(), 1);
    assert_eq!(items[0].attributes().await.unwrap()["kind"], "app-password");

    assert!(keyring.remove_app_password(&travail).await.unwrap());
    assert!(keyring.app_password(&travail).await.unwrap().is_none());
    assert!(!keyring.remove_app_password(&travail).await.unwrap());
    // The other account's is untouched.
    assert_eq!(
        keyring
            .app_password(&perso)
            .await
            .unwrap()
            .unwrap()
            .expose(),
        "perso-app-password"
    );
}

/// Each use of a keyring that refused: storing, reading, removing.
async fn refusals(keyring: &Keyring) -> [KeyringError; 3] {
    let travail = account("travail");
    let stored = keyring
        .store_app_password(&travail, &Secret::new(PASSWORD))
        .await
        .expect_err("stored");
    let read = keyring.app_password(&travail).await.expect_err("read");
    let removed = keyring
        .remove_app_password(&travail)
        .await
        .expect_err("removed");
    [stored, read, removed]
}

/// What every refusal must hold to: it was logged, as a warning with its
/// words, and the password never was.
fn logged_without_the_password(logs: &Logs, words: &str) {
    let logs = logs.text();
    assert!(
        logs.contains("WARN") && logs.contains(words),
        "the refusal is not logged:\n{logs}"
    );
    assert!(
        !logs.contains(PASSWORD),
        "the password is in the logs:\n{logs}"
    );
}

/// A bus with no Secret Service on it: each use says so, in words.
#[tokio::test]
async fn an_absent_keyring_is_said_absent() {
    let logs = Logs::capture();
    let sandbox = Sandbox::new();
    let bus = sandbox.bus();
    let keyring = Keyring::on(bus.connection().await);

    for refusal in refusals(&keyring).await {
        assert_eq!(refusal, KeyringError::Absent);
    }
    let words = KeyringError::Absent.to_string();
    assert!(words.starts_with("No keyring is running"), "{words}");
    logged_without_the_password(&logs, &words);
}

/// A locked keyring is said locked; it is never unlocked from here (that
/// would prompt, and the background process has no window), nor written.
#[tokio::test]
async fn a_locked_keyring_is_said_locked_and_stays_locked() {
    let logs = Logs::capture();
    let sandbox = Sandbox::new();
    let private = sandbox.keyring().await;
    let connection = private.bus().connection().await;
    let keyring = Keyring::on(connection.clone());
    keyring
        .store_app_password(&account("perso"), &Secret::new("kept-before-the-lock"))
        .await
        .unwrap();
    let service = oo7::dbus::Service::new_with_connection(&connection)
        .await
        .unwrap();
    let collection = service.with_alias("default").await.unwrap().unwrap();
    collection.lock(None).await.unwrap();

    for refusal in refusals(&keyring).await {
        assert_eq!(refusal, KeyringError::Locked);
    }
    assert!(collection.is_locked().await.unwrap(), "unlocked");
    let words = KeyringError::Locked.to_string();
    assert!(words.starts_with("The keyring is locked"), "{words}");
    logged_without_the_password(&logs, &words);
}

/// Something holds the Secret Service's name and answers every call with
/// an error: each use is a failure, said in words, never a panic.
#[tokio::test]
async fn a_keyring_answering_errors_is_said_failed() {
    let logs = Logs::capture();
    let sandbox = Sandbox::new();
    let bus = sandbox.bus();
    let impostor = bus.connection().await;
    // Its object server serves no object: every call is answered
    // `UnknownObject`.
    let _ = impostor.object_server();
    impostor
        .request_name("org.freedesktop.secrets")
        .await
        .unwrap();
    let keyring = Keyring::on(bus.connection().await);

    for refusal in refusals(&keyring).await {
        let KeyringError::Failed(why) = &refusal else {
            panic!("{refusal:?}")
        };
        assert!(!why.is_empty() && !why.contains(PASSWORD), "{why}");
        assert!(
            refusal
                .to_string()
                .starts_with("The keyring did not answer as expected: "),
            "{refusal}"
        );
    }
    logged_without_the_password(&logs, "The keyring did not answer as expected");
}
