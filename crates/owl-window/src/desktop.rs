//! What the window asks of the desktop, outside hocus-owl (window-reading.md,
//! sections 4, 8 and 10): a page in the browser (Gmail, its settings,
//! Google's app passwords) through the OpenURI portal, `xdg-open` without
//! one; GNOME's Settings on its online accounts; a copy's folder in the
//! file manager. All behind [`Desktop`], which the tests replace with
//! their own: a test never starts a real program.

use std::collections::HashMap;
use std::fmt;
use std::future::Future;
use std::path::PathBuf;
use std::pin::Pin;
use std::process::Stdio;
use std::sync::Arc;

use zbus::{OwnedObjectPath, Variant};

/// Something outside the window.
#[derive(Debug, Clone, PartialEq, Eq, Hash)]
pub enum Outside {
    /// A web page, in the browser.
    Page(String),
    /// GNOME's Settings, on its online accounts.
    OnlineAccounts,
    /// A folder, in the file manager.
    Folder(PathBuf),
}

/// Why it did not open: for the log.
pub type Failure = String;

/// What opens [`Outside`] things. Its futures run on the window's runtime
/// and never block it.
pub trait Opener: Send + Sync + 'static {
    fn open(&self, what: Outside) -> Pin<Box<dyn Future<Output = Result<(), Failure>> + Send>>;
}

/// The window's opener: the session's, or a test's.
#[derive(Clone)]
pub struct Desktop(Arc<dyn Opener>);

impl fmt::Debug for Desktop {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.write_str("Desktop")
    }
}

impl Desktop {
    pub fn new(opener: impl Opener) -> Desktop {
        Desktop(Arc::new(opener))
    }

    /// The session's: the portal on the bus at `session_bus`.
    pub fn session(session_bus: Option<String>) -> Desktop {
        Desktop::new(Session { bus: session_bus })
    }

    pub fn open(&self, what: Outside) -> impl Future<Output = Result<(), Failure>> + use<> {
        self.0.open(what)
    }
}

/// The session's desktop.
struct Session {
    bus: Option<String>,
}

impl Opener for Session {
    fn open(&self, what: Outside) -> Pin<Box<dyn Future<Output = Result<(), Failure>> + Send>> {
        let bus = self.bus.clone();
        Box::pin(async move {
            match what {
                Outside::Page(uri) => match portal(bus, Asked::Uri(uri.clone())).await {
                    Ok(()) => Ok(()),
                    Err(e) => {
                        tracing::info!(error = %e, "no OpenURI portal: xdg-open");
                        spawn("xdg-open", &[uri.as_str()], &[])
                    }
                },
                Outside::Folder(dir) => match portal(bus, Asked::Folder(dir.clone())).await {
                    Ok(()) => Ok(()),
                    Err(e) => {
                        tracing::info!(error = %e, "no OpenURI portal: xdg-open");
                        let dir = dir.to_string_lossy().into_owned();
                        spawn("xdg-open", &[dir.as_str()], &[])
                    }
                },
                // GNOME's Settings shows the online accounts only on a
                // desktop it takes for GNOME (spike 12).
                Outside::OnlineAccounts => spawn(
                    "gnome-control-center",
                    &["online-accounts"],
                    &[("XDG_CURRENT_DESKTOP", "GNOME")],
                ),
            }
        })
    }
}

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

    fn open_directory(
        &self,
        parent_window: &str,
        fd: zbus::Fd<'_>,
        options: HashMap<&str, Variant<'_>>,
    ) -> zbus::Result<OwnedObjectPath>;
}

enum Asked {
    Uri(String),
    /// The folder shown: the portal opens the one holding the file
    /// given, so a file of it is given (the store's database).
    Folder(PathBuf),
}

/// Asks the portal; its request's answer is the desktop's, not awaited.
async fn portal(bus: Option<String>, asked: Asked) -> Result<(), Failure> {
    let bus = bus.ok_or("no session bus")?;
    let connection = zbus::connection::Builder::address(bus.as_str())
        .build()
        .await
        .map_err(|e| e.to_string())?;
    let portal = OpenUriProxy::new(&connection)
        .await
        .map_err(|e| e.to_string())?;
    match asked {
        Asked::Uri(uri) => portal
            .open_uri("", &uri, HashMap::new())
            .await
            .map(drop)
            .map_err(|e| e.to_string()),
        Asked::Folder(dir) => {
            // Read on a blocking thread: the loop never waits on the disk.
            let file = tokio::task::spawn_blocking(move || {
                let inside = std::fs::read_dir(&dir)
                    .map_err(|e| e.to_string())?
                    .filter_map(Result::ok)
                    .map(|entry| entry.path())
                    .find(|path| path.is_file())
                    .ok_or("an empty folder")?;
                std::fs::File::open(&inside).map_err(|e| e.to_string())
            })
            .await
            .map_err(|e| e.to_string())??;
            portal
                .open_directory("", zbus::Fd::from(&file), HashMap::new())
                .await
                .map(drop)
                .map_err(|e| e.to_string())
        }
    }
}

/// Starts `program`, detached: its own process group, nothing of the
/// window's input or output.
fn spawn(program: &str, args: &[&str], env: &[(&str, &str)]) -> Result<(), Failure> {
    let mut command = tokio::process::Command::new(program);
    command
        .args(args)
        .envs(env.iter().copied())
        .stdin(Stdio::null())
        .stdout(Stdio::null())
        .stderr(Stdio::null())
        .process_group(0);
    // Dropped, the child is not killed; tokio reaps it when it ends.
    command
        .spawn()
        .map(drop)
        .map_err(|e| format!("{program}: {e}"))
}

/// Google's pages for an account: `authuser` picks the account among
/// those the browser is signed in to.
pub mod google {
    use url::Url;

    use crate::states::GmailPage;

    fn with_account(base: &str, address: &str, fragment: Option<&str>) -> String {
        match Url::parse(base) {
            Ok(mut url) => {
                url.query_pairs_mut().append_pair("authuser", address);
                url.set_fragment(fragment);
                url.into()
            }
            Err(_) => base.to_owned(),
        }
    }

    /// Gmail, on the web.
    pub fn gmail(address: &str) -> String {
        with_account("https://mail.google.com/mail/", address, None)
    }

    /// One of Gmail's settings.
    pub fn settings(address: &str, page: GmailPage) -> String {
        let fragment = match page {
            GmailPage::Imap => "settings/fwdandpop",
            GmailPage::Labels => "settings/labels",
            GmailPage::General => "settings/general",
        };
        with_account("https://mail.google.com/mail/", address, Some(fragment))
    }

    /// Google's app passwords.
    pub fn app_passwords(address: &str) -> String {
        with_account("https://myaccount.google.com/apppasswords", address, None)
    }
}

#[cfg(test)]
mod tests {
    use super::google;
    use crate::states::GmailPage;

    #[test]
    fn google_s_pages_name_the_account() {
        assert_eq!(
            google::settings("a+b@example.com", GmailPage::Imap),
            "https://mail.google.com/mail/?authuser=a%2Bb%40example.com#settings/fwdandpop"
        );
        assert_eq!(
            google::app_passwords("ada@example.com"),
            "https://myaccount.google.com/apppasswords?authuser=ada%40example.com"
        );
    }
}
