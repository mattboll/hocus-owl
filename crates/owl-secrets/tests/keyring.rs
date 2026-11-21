use owl_bench::Sandbox;
use owl_secrets::{Keyring, Secret};

use crate::account;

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
