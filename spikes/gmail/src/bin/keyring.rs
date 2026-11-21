//! Spike 12: an app password or a refresh token kept in the Secret Service
//! through oo7: store, read back, replace, delete. Run it only on a private
//! D-Bus session with its own Secret Service (see the report), never the
//! maintainer's keyring.

use std::collections::HashMap;

#[tokio::main(flavor = "current_thread")]
async fn main() -> Result<(), Box<dyn std::error::Error>> {
    let bus = std::env::var("DBUS_SESSION_BUS_ADDRESS").unwrap_or_default();
    if std::env::var("OWL_PRIVATE_BUS").ok().as_deref() != Some(bus.as_str()) {
        return Err("refusing: run on a private bus (set OWL_PRIVATE_BUS to the private DBUS_SESSION_BUS_ADDRESS)".into());
    }
    let keyring = oo7::Keyring::new().await?;
    keyring.unlock().await?;
    let attrs = HashMap::from([("application", "hocus-owl"), ("account", "spike-account"), ("kind", "imap-app-password")]);
    let t = std::time::Instant::now();
    keyring.create_item("hocus-owl: spike-account (IMAP)", &attrs, "not-a-real-secret-1", true).await?;
    let found = keyring.search_items(&attrs).await?;
    let first = found.first().ok_or("item not found after create")?;
    let s1 = first.secret().await?;
    keyring.create_item("hocus-owl: spike-account (IMAP)", &attrs, "not-a-real-secret-2", true).await?;
    let found2 = keyring.search_items(&attrs).await?;
    let s2 = found2.first().ok_or("item gone after replace")?.secret().await?;
    let count_after_replace = found2.len();
    for it in found2 {
        it.delete().await?;
    }
    let left = keyring.search_items(&attrs).await?.len();
    println!(
        "{{\"read_back\":{},\"replaced\":{},\"items_after_replace\":{count_after_replace},\"left_after_delete\":{left},\"ms\":{}}}",
        &*s1 == b"not-a-real-secret-1",
        &*s2 == b"not-a-real-secret-2",
        t.elapsed().as_millis()
    );
    Ok(())
}
