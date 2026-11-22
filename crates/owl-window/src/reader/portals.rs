//! What the reader hands to the desktop (window-reading.md, section 6):
//! a link to the browser through the OpenURI portal (`xdg-open` without
//! one), an attachment's private copy to its application through the same
//! portal, a place to save through the FileChooser portal (Downloads
//! without one). A test gives [`Portals::Fake`]: it notes each call and
//! starts nothing.

use std::collections::HashMap;
use std::fmt;
use std::path::{Path, PathBuf};
use std::sync::{Arc, Mutex, PoisonError};

use iced::futures::StreamExt;
use zbus::{Fd, OwnedObjectPath, OwnedVariant, Variant};

use crate::desktop::Program;

#[zbus::proxy(
    interface = "org.freedesktop.portal.OpenURI",
    default_service = "org.freedesktop.portal.Desktop",
    default_path = "/org/freedesktop/portal/desktop"
)]
trait OpenUri {
    #[zbus(name = "OpenURI")]
    fn open_uri(
        &self,
        parent_window: &str,
        uri: &str,
        options: HashMap<&str, Variant<'_>>,
    ) -> zbus::Result<OwnedObjectPath>;

    fn open_file(
        &self,
        parent_window: &str,
        fd: Fd<'_>,
        options: HashMap<&str, Variant<'_>>,
    ) -> zbus::Result<OwnedObjectPath>;
}

#[zbus::proxy(
    interface = "org.freedesktop.portal.FileChooser",
    default_service = "org.freedesktop.portal.Desktop",
    default_path = "/org/freedesktop/portal/desktop"
)]
trait FileChooser {
    fn save_file(
        &self,
        parent_window: &str,
        title: &str,
        options: HashMap<&str, Variant<'_>>,
    ) -> zbus::Result<OwnedObjectPath>;
}

#[zbus::proxy(
    interface = "org.freedesktop.portal.Request",
    default_service = "org.freedesktop.portal.Desktop"
)]
trait PortalRequest {
    #[zbus(signal)]
    fn response(&self, response: u32, results: HashMap<String, OwnedVariant>) -> zbus::Result<()>;
}

/// What a test's portals were asked, in order.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum Call {
    OpenUri(String),
    OpenFile(PathBuf),
    SaveFile { name: String, folder: Option<PathBuf> },
}

/// A test's portals: they note each call; the file chooser answers
/// `save_as` (none: the user cancelled).
pub struct FakePortals {
    calls: Mutex<Vec<Call>>,
    save_as: Mutex<Option<PathBuf>>,
}

impl FakePortals {
    pub fn new() -> Arc<FakePortals> {
        Arc::new(FakePortals {
            calls: Mutex::new(Vec::new()),
            save_as: Mutex::new(None),
        })
    }

    /// What the file chooser answers next.
    pub fn save_as(&self, path: Option<PathBuf>) {
        *self.save_as.lock().unwrap_or_else(PoisonError::into_inner) = path;
    }

    pub fn calls(&self) -> Vec<Call> {
        self.calls
            .lock()
            .unwrap_or_else(PoisonError::into_inner)
            .clone()
    }

    fn note(&self, call: Call) {
        self.calls
            .lock()
            .unwrap_or_else(PoisonError::into_inner)
            .push(call);
    }
}

/// The desktop's portals, or a test's.
#[derive(Clone)]
pub enum Portals {
    /// On the session's bus at `bus`; `fallback` (`xdg-open`) opens what
    /// they cannot.
    Session {
        bus: Option<String>,
        fallback: Program,
    },
    Fake(Arc<FakePortals>),
}

impl fmt::Debug for Portals {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            Portals::Session { .. } => f.write_str("Session"),
            Portals::Fake(_) => f.write_str("Fake"),
        }
    }
}

impl PartialEq for Portals {
    fn eq(&self, other: &Portals) -> bool {
        match (self, other) {
            (Portals::Session { bus: a, .. }, Portals::Session { bus: b, .. }) => a == b,
            (Portals::Fake(a), Portals::Fake(b)) => Arc::ptr_eq(a, b),
            _ => false,
        }
    }
}

impl Eq for Portals {}

impl std::hash::Hash for Portals {
    fn hash<H: std::hash::Hasher>(&self, state: &mut H) {
        std::mem::discriminant(self).hash(state);
    }
}

/// Why the desktop did not do it.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Refused(pub String);

impl fmt::Display for Refused {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.write_str(&self.0)
    }
}

fn refused(e: impl fmt::Display) -> Refused {
    Refused(e.to_string())
}

impl Portals {
    async fn connection(bus: &Option<String>) -> Option<zbus::Connection> {
        let address = bus.as_deref()?;
        zbus::connection::Builder::address(address)
            .build()
            .await
            .ok()
    }

    /// A web page in the browser.
    pub async fn open_uri(&self, uri: &str) -> Result<(), Refused> {
        match self {
            Portals::Fake(fake) => {
                fake.note(Call::OpenUri(uri.to_owned()));
                Ok(())
            }
            Portals::Session { bus, fallback } => {
                if let Some(connection) = Self::connection(bus).await {
                    let asked = async {
                        OpenUriProxy::new(&connection)
                            .await?
                            .open_uri("", uri, HashMap::new())
                            .await
                    };
                    match asked.await {
                        Ok(_) => return Ok(()),
                        Err(e) => tracing::info!(error = %e, "no OpenURI portal: xdg-open"),
                    }
                }
                fallback.start(&[uri]).map_err(refused)
            }
        }
    }

    /// A file of this computer in its application.
    pub async fn open_file(&self, path: &Path) -> Result<(), Refused> {
        match self {
            Portals::Fake(fake) => {
                fake.note(Call::OpenFile(path.to_owned()));
                Ok(())
            }
            Portals::Session { bus, fallback } => {
                if let Some(connection) = Self::connection(bus).await {
                    let file = std::fs::File::open(path).map_err(refused)?;
                    let asked = async {
                        OpenUriProxy::new(&connection)
                            .await?
                            .open_file("", Fd::from(&file), HashMap::new())
                            .await
                    };
                    match asked.await {
                        Ok(_) => return Ok(()),
                        Err(e) => tracing::info!(error = %e, "no OpenURI portal: xdg-open"),
                    }
                }
                let path = path.to_string_lossy();
                fallback.start(&[path.as_ref()]).map_err(refused)
            }
        }
    }

    /// Where the user saves `name`, from `folder`: none when they did not
    /// choose. Without a portal, `folder` itself.
    pub async fn save_file(
        &self,
        title: &str,
        name: &str,
        folder: Option<&Path>,
    ) -> Result<Option<PathBuf>, Refused> {
        match self {
            Portals::Fake(fake) => {
                fake.note(Call::SaveFile {
                    name: name.to_owned(),
                    folder: folder.map(Path::to_owned),
                });
                Ok(fake
                    .save_as
                    .lock()
                    .unwrap_or_else(PoisonError::into_inner)
                    .clone())
            }
            Portals::Session { bus, .. } => {
                if let Some(connection) = Self::connection(bus).await {
                    match chosen(&connection, title, name, folder).await {
                        Ok(path) => return Ok(path),
                        Err(e) => {
                            tracing::info!(error = %e, "no FileChooser portal: saved in Downloads")
                        }
                    }
                }
                match folder {
                    Some(folder) => Ok(Some(folder.join(name))),
                    None => Err(Refused("no folder to save in".to_owned())),
                }
            }
        }
    }
}

/// The FileChooser's answer: its Request's `Response`, followed before
/// asking (the portal's documented way), on the path its token gives.
async fn chosen(
    connection: &zbus::Connection,
    title: &str,
    name: &str,
    folder: Option<&Path>,
) -> zbus::Result<Option<PathBuf>> {
    let token = format!("owl{}", std::process::id());
    let sender = connection
        .unique_name()
        .map(|n| n.trim_start_matches(':').replace('.', "_"))
        .unwrap_or_default();
    let path = format!("/org/freedesktop/portal/desktop/request/{sender}/{token}");
    let request = PortalRequestProxy::builder(connection)
        .path(path)
        .build()
        .await?;
    let mut responses = request.receive_response().await?;
    let mut options: HashMap<&str, Variant<'_>> = HashMap::new();
    options.insert("handle_token", Variant::from(token.as_str()));
    options.insert("current_name", Variant::from(name));
    let mut folder_bytes;
    if let Some(folder) = folder {
        folder_bytes = folder.as_os_str().as_encoded_bytes().to_vec();
        folder_bytes.push(0);
        options.insert("current_folder", Variant::from(folder_bytes.clone()));
    }
    FileChooserProxy::new(connection)
        .await?
        .save_file("", title, options)
        .await?;
    let Some(response) = responses.next().await else {
        return Ok(None);
    };
    let args = response.args()?;
    if args.response != 0 {
        return Ok(None);
    }
    let uris: Vec<String> = args
        .results
        .get("uris")
        .and_then(|v| Vec::<String>::try_from(v.clone()).ok())
        .unwrap_or_default();
    Ok(uris
        .first()
        .and_then(|uri| url::Url::parse(uri).ok())
        .and_then(|url| url.to_file_path().ok()))
}
