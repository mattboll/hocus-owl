//! The desktop's notification server (freedesktop Notifications 1.2) on
//! the session's bus, followed by its name's owner: with none, nothing
//! goes out; a server that appears is read again (its capabilities, its
//! name). hocus-owl never starts one: it calls only an owner it saw.

use std::collections::HashMap;

use zbus::{Structure, Variant};

use super::said::Note;

/// The name the server owns.
pub const NAME: &str = "org.freedesktop.Notifications";

#[zbus::proxy(
    interface = "org.freedesktop.Notifications",
    default_service = "org.freedesktop.Notifications",
    default_path = "/org/freedesktop/Notifications"
)]
pub trait Server {
    fn get_capabilities(&self) -> zbus::Result<Vec<String>>;

    fn get_server_information(&self) -> zbus::Result<(String, String, String, String)>;

    #[allow(clippy::too_many_arguments)]
    fn notify(
        &self,
        app_name: &str,
        replaces_id: u32,
        app_icon: &str,
        summary: &str,
        body: &str,
        actions: &[&str],
        hints: HashMap<&str, Variant<'_>>,
        expire_timeout: i32,
    ) -> zbus::Result<u32>;

    fn close_notification(&self, id: u32) -> zbus::Result<()>;
}

/// The unique name of the server that owns the name now.
pub async fn owner(connection: &zbus::Connection) -> Option<String> {
    let bus = zbus::fdo::DBusProxy::new(connection).await.ok()?;
    let name = NAME.try_into().ok()?;
    bus.get_name_owner(name).await.ok().map(|o| o.to_string())
}

/// A server that owns the name now.
#[derive(Debug, Clone)]
pub struct Present {
    /// "GNOME Shell 46.0", for `hocus-owl status`.
    pub name: String,
    /// It shows buttons.
    pub actions: bool,
}

/// Reads the server that owns the name now; `None` when nobody does.
pub async fn present(connection: &zbus::Connection, server: &ServerProxy<'_>) -> Option<Present> {
    let owned = match zbus::fdo::DBusProxy::new(connection).await {
        Ok(bus) => match NAME.try_into() {
            Ok(name) => bus.name_has_owner(name).await.unwrap_or(false),
            Err(_) => false,
        },
        Err(_) => false,
    };
    if !owned {
        return None;
    }
    let capabilities = match server.get_capabilities().await {
        Ok(capabilities) => capabilities,
        Err(e) => {
            tracing::warn!(error = %e, "the notification server's capabilities");
            return None;
        }
    };
    let name = match server.get_server_information().await {
        Ok((name, _vendor, version, _spec)) => format!("{name} {version}"),
        Err(e) => {
            tracing::warn!(error = %e, "the notification server's name");
            String::new()
        }
    };
    Some(Present {
        name,
        actions: capabilities.iter().any(|c| c == "actions"),
    })
}

/// What a notification goes with besides its words: the id it replaces,
/// the owl on the account's colour.
pub struct Sending<'a> {
    pub replaces: u32,
    pub icon: &'a Icon,
    /// The click on it opens something.
    pub opens: bool,
}

/// The `image-data` hint: 48 pixels square, RGBA.
#[derive(Debug, Clone)]
pub struct Icon {
    pub side: i32,
    pub rgba: Vec<u8>,
}

/// The launcher's file, `hocus-owl.desktop`, which also names the window
/// (its app id): the desktop ties the notifications to them by it, whatever
/// the name they show.
const DESKTOP_ENTRY: &str = "hocus-owl";

/// Sends `note`: the server's id for it.
pub async fn send(
    server: &ServerProxy<'_>,
    present: &Present,
    note: &Note,
    sending: Sending<'_>,
) -> zbus::Result<u32> {
    let mut actions: Vec<&str> = Vec::new();
    if present.actions {
        if sending.opens {
            actions.extend([super::said::key::OPEN, ""]);
        }
        for (key, label) in &note.buttons {
            actions.extend([*key, label.as_str()]);
        }
    }
    let icon = sending.icon;
    let image = Structure::from((
        icon.side,
        icon.side,
        icon.side * 4,
        true,
        8i32,
        4i32,
        icon.rgba.clone(),
    ));
    let hints: HashMap<&str, Variant<'_>> = HashMap::from([
        ("category", Variant::from(note.category)),
        ("urgency", Variant::U8(1)),
        ("transient", Variant::Bool(note.transient)),
        ("image-data", Variant::Structure(image)),
        ("desktop-entry", Variant::from(DESKTOP_ENTRY)),
    ]);
    server
        .notify(
            owl_types::NAME,
            sending.replaces,
            "",
            &note.summary,
            &note.body,
            &actions,
            hints,
            -1,
        )
        .await
}
