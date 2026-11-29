//! The fake GNOME Online Accounts, asked over its private bus as hocus-owl
//! asks the real one (spike 12), and its tokens through the Gmail layer.

use std::time::Duration;

use owl_bench::{
    FakeGoa, GOA_NAME, GOA_PATH, Gmail, GoaAccount, Locale, Proxy, Sandbox, base64_encode,
};
use zbus::fdo::{DBusProxy, ObjectManagerProxy, PropertiesProxy};
use zbus::names::InterfaceName;

use crate::raw::Raw;

const ACCOUNT: &str = "org.gnome.OnlineAccounts.Account";

async fn token(connection: &zbus::Connection, path: &str) -> zbus::Result<(String, i32)> {
    let reply = connection
        .call_method(
            Some(GOA_NAME),
            path,
            Some("org.gnome.OnlineAccounts.OAuth2Based"),
            "GetAccessToken",
            &(),
        )
        .await?;
    reply.body().deserialize()
}

/// The D-Bus error's name, from a failed call.
fn error_name(result: zbus::Result<(String, i32)>) -> String {
    match result {
        Err(zbus::Error::MethodError(name, _, _)) => name.to_string(),
        other => panic!("not a D-Bus error: {other:?}"),
    }
}

async fn flag(properties: &PropertiesProxy<'_>, name: &str) -> bool {
    let value = properties
        .get(InterfaceName::from_static_str_unchecked(ACCOUNT), name)
        .await
        .unwrap_or_else(|e| panic!("{name}: {e}"));
    bool::try_from(&value).expect("a boolean")
}

#[tokio::test]
async fn accounts_tokens_and_their_errors_on_the_private_bus_only() {
    let sandbox = Sandbox::new();
    let bus = sandbox.bus();
    let other = sandbox.bus();
    let mut mail_off = GoaAccount::google("account_2", "bruno@example.com");
    mail_off.mail_disabled = true;
    let ada = GoaAccount::google("account_1", "_Ada.Lovelace@gmail.com");
    let goa = FakeGoa::start(&bus, [ada.clone(), mail_off]);
    let connection = bus.connection().await;

    // On its bus, and that one only.
    for (on, owned) in [(&bus, true), (&other, false)] {
        let dbus = DBusProxy::new(&on.connection().await).await.unwrap();
        let name = GOA_NAME.try_into().unwrap();
        assert_eq!(dbus.name_has_owner(name).await.unwrap(), owned);
    }

    let manager = ObjectManagerProxy::builder(&connection)
        .destination(GOA_NAME)
        .path(GOA_PATH)
        .build()
        .await
        .unwrap();
    let accounts = |objects: &zbus::fdo::ManagedObjects| {
        objects
            .values()
            .filter(|interfaces| interfaces.keys().any(|name| name.as_str() == ACCOUNT))
            .count()
    };
    let objects = manager.get_managed_objects().await.unwrap();
    assert_eq!(accounts(&objects), 2, "{objects:#?}");
    let account = objects
        .iter()
        .find(|(path, _)| path.as_str() == ada.path())
        .map(|(_, interfaces)| interfaces)
        .expect("Ada's account");
    let properties = &account
        .iter()
        .find(|(name, _)| name.as_str() == ACCOUNT)
        .expect("its Account interface")
        .1;
    let text = |name: &str| String::try_from(properties[name].try_clone().unwrap()).unwrap();
    assert_eq!(text("ProviderType"), "google");
    assert_eq!(text("Identity"), "_Ada.Lovelace@gmail.com", "as typed");
    assert!(
        account
            .iter()
            .any(|(name, _)| name.as_str() == "org.gnome.OnlineAccounts.Mail")
    );

    let ada_properties = PropertiesProxy::builder(&connection)
        .destination(GOA_NAME)
        .path(ada.path())
        .build()
        .await
        .unwrap();
    let bruno = PropertiesProxy::builder(&connection)
        .destination(GOA_NAME)
        .path(GoaAccount::google("account_2", "").path())
        .build()
        .await
        .unwrap();
    assert!(flag(&bruno, "MailDisabled").await);
    assert!(!flag(&ada_properties, "MailDisabled").await);

    // A token GOA holds while it lasts, which Gmail takes.
    let (first, expires_in) = token(&connection, &ada.path()).await.unwrap();
    assert!((3590..=3600).contains(&expires_in), "{expires_in}");
    assert!(goa.tokens().accepts("_adalovelace@gmail.com", &first));
    assert_eq!(token(&connection, &ada.path()).await.unwrap().0, first);

    goa.set_attention_needed("account_1", true);
    assert!(flag(&ada_properties, "AttentionNeeded").await);
    assert_eq!(
        error_name(token(&connection, &ada.path()).await),
        "org.gnome.OnlineAccounts.Error.NotAuthorized"
    );
    goa.sign_in_again("account_1");
    assert!(!flag(&ada_properties, "AttentionNeeded").await);
    let (second, _) = token(&connection, &ada.path()).await.unwrap();
    assert_ne!(second, first, "a new token once signed in again");

    goa.set_mail_disabled("account_1", true);
    assert!(flag(&ada_properties, "MailDisabled").await);

    goa.remove("account_1");
    let mut gone = Err(zbus::Error::Failure(String::new()));
    for _ in 0..100 {
        gone = token(&connection, &ada.path()).await;
        if gone.is_err() {
            break;
        }
        tokio::time::sleep(Duration::from_millis(10)).await;
    }
    assert!(gone.is_err(), "{gone:?}");
    assert_eq!(accounts(&manager.get_managed_objects().await.unwrap()), 1);
}

/// A token that expires: GOA gives a new one, Gmail refuses the old.
#[tokio::test]
async fn an_expired_token_is_replaced() {
    let sandbox = Sandbox::new();
    let bus = sandbox.bus();
    let mut short = GoaAccount::google("account_1", "ada@example.com");
    short.token_lifetime = Duration::from_secs(1);
    let goa = FakeGoa::start(&bus, [short.clone()]);
    let connection = bus.connection().await;

    let (first, _) = token(&connection, &short.path()).await.unwrap();
    assert!(goa.tokens().accepts("ada@example.com", &first));
    tokio::time::sleep(Duration::from_millis(1100)).await;
    assert!(!goa.tokens().accepts("ada@example.com", &first));
    let (second, _) = token(&connection, &short.path()).await.unwrap();
    assert_ne!(second, first);
    assert!(goa.tokens().accepts("ada@example.com", &second));
}

/// SYNC-70's pieces: GOA's token signs in through the layer; revoked, it is
/// refused; signed in again, a new one is taken.
#[tokio::test]
async fn goa_s_token_signs_in_through_the_gmail_layer() {
    let sandbox = Sandbox::new();
    let bus = sandbox.bus();
    let dovecot = sandbox.gmail_dovecot();
    let ada = GoaAccount::google("account_1", "_Ada.Lovelace@gmail.com");
    let goa = FakeGoa::start(&bus, [ada.clone()]);
    let proxy = Proxy::gmail(
        dovecot.addr(),
        Gmail::new(Locale::French).tokens(goa.tokens()),
    );
    let connection = bus.connection().await;
    let sign_in = |token: &str| {
        let mut raw = Raw::connect(proxy.addr());
        raw.line();
        let ir = base64_encode(
            format!("user=_adalovelace@gmail.com\x01auth=Bearer {token}\x01\x01").as_bytes(),
        );
        raw.send(&format!("a1 AUTHENTICATE XOAUTH2 {ir}"));
        let first = raw.line();
        if first.starts_with('+') {
            raw.send("");
            return raw.line();
        }
        first
    };

    let (token1, _) = token(&connection, &ada.path()).await.unwrap();
    assert!(sign_in(&token1).starts_with("a1 OK"));
    goa.revoke("account_1");
    let (same, _) = token(&connection, &ada.path()).await.unwrap();
    assert_eq!(same, token1, "GOA cannot know");
    assert!(sign_in(&same).starts_with("a1 NO [AUTHENTICATIONFAILED]"));
    goa.sign_in_again("account_1");
    let (token2, _) = token(&connection, &ada.path()).await.unwrap();
    assert!(sign_in(&token2).starts_with("a1 OK"));
}
