//! What the window starts outside itself, and what it knows of the
//! desktop (window-reading.md, sections 4, 8 and 10): GNOME's Settings on
//! their online accounts; a page in the browser (Gmail, its settings,
//! Google's app passwords) and a copy's folder in the file manager,
//! through the OpenURI portal, `xdg-open` without one; the home folder
//! paths are shown from. A test replaces the programs and has no portal:
//! it never starts the real GNOME Settings, a browser or a file manager.

use std::collections::HashMap;
use std::ffi::OsString;
use std::io;
use std::path::{Path, PathBuf};
use std::process::Stdio;

use zbus::{OwnedObjectPath, Variant};

/// A program the window starts, detached.
#[derive(Debug, Clone, PartialEq, Eq, Hash)]
pub struct Program {
    pub program: OsString,
    pub args: Vec<OsString>,
    /// The whole environment to give it, or `None` for the window's own.
    pub env: Option<Vec<(OsString, OsString)>>,
    /// Set on top of that environment.
    pub set: Vec<(OsString, OsString)>,
}

impl Program {
    fn named(program: &str, args: &[&str]) -> Program {
        Program {
            program: program.into(),
            args: args.iter().map(OsString::from).collect(),
            env: None,
            set: Vec::new(),
        }
    }

    /// Started with `more` after its arguments, in its own process group:
    /// it outlives the window, and tokio reaps it when it ends.
    pub fn start(&self, more: &[&str]) -> io::Result<()> {
        let mut command = tokio::process::Command::new(&self.program);
        if let Some(env) = &self.env {
            command.env_clear().envs(env.iter().map(|(k, v)| (k, v)));
        }
        command
            .envs(self.set.iter().map(|(k, v)| (k, v)))
            .args(&self.args)
            .args(more)
            .stdin(Stdio::null())
            .stdout(Stdio::null())
            .process_group(0);
        command.spawn().map(drop)
    }
}

/// Google's page for app passwords, opened in the browser.
pub const APP_PASSWORDS: &str = "https://myaccount.google.com/apppasswords";

#[derive(Debug, Clone, PartialEq, Eq, Hash)]
pub struct Desktop {
    /// Paths under it are shown from `~`.
    pub home: Option<PathBuf>,
    /// The session bus, where the OpenURI portal is: pages and folders go
    /// through it first.
    pub portal: Option<String>,
    /// GNOME's Settings, on their online accounts.
    pub online_accounts: Program,
    /// The browser, the page's address after its arguments.
    pub browser: Program,
    /// The file manager, the folder after its arguments.
    pub files: Program,
}

impl Desktop {
    /// The session's, the portal on the bus at `session_bus`: GNOME's
    /// Settings start outside GNOME only as GNOME's (spike 12), so they
    /// are told they are.
    pub fn session(session_bus: Option<String>) -> Desktop {
        let mut online_accounts = Program::named("gnome-control-center", &["online-accounts"]);
        online_accounts.set = vec![("XDG_CURRENT_DESKTOP".into(), "GNOME".into())];
        Desktop {
            home: std::env::var_os("HOME").map(PathBuf::from),
            portal: session_bus,
            online_accounts,
            browser: Program::named("xdg-open", &[]),
            files: Program::named("xdg-open", &[]),
        }
    }

    /// Nothing to start: a program that is not there, no portal.
    pub fn none() -> Desktop {
        Desktop {
            home: None,
            portal: None,
            online_accounts: Program::named("/nonexistent/gnome-control-center", &[]),
            browser: Program::named("/nonexistent/xdg-open", &[]),
            files: Program::named("/nonexistent/xdg-open", &[]),
        }
    }

    /// `path` as people read it: `~/.local/share/hocus-owl/perso`.
    pub fn show(&self, path: &Path) -> String {
        match self.home.as_deref().and_then(|h| path.strip_prefix(h).ok()) {
            Some(under) => format!("~/{}", under.display()),
            None => path.display().to_string(),
        }
    }

    /// `uri` in the browser: through the portal, else the browser program.
    pub async fn open_page(self, uri: String) -> Result<(), String> {
        match portal(self.portal.clone(), Asked::Uri(uri.clone())).await {
            Ok(()) => Ok(()),
            Err(e) => {
                tracing::info!(error = %e, "no OpenURI portal: the browser program");
                self.browser.start(&[&uri]).map_err(|e| e.to_string())
            }
        }
    }

    /// `dir` in the file manager: through the portal, else the program.
    pub async fn open_folder(self, dir: PathBuf) -> Result<(), String> {
        match portal(self.portal.clone(), Asked::Folder(dir.clone())).await {
            Ok(()) => Ok(()),
            Err(e) => {
                tracing::info!(error = %e, "no OpenURI portal: the file manager program");
                let dir = dir.to_string_lossy().into_owned();
                self.files.start(&[&dir]).map_err(|e| e.to_string())
            }
        }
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
    /// The folder shown: the portal opens the one holding the file given,
    /// so a file of it is given.
    Folder(PathBuf),
}

/// Asks the portal on the bus at `bus`; its request's answer is the
/// desktop's, not awaited.
async fn portal(bus: Option<String>, asked: Asked) -> Result<(), String> {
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
        };
        with_account("https://mail.google.com/mail/", address, Some(fragment))
    }

    /// Google's storage, for that account.
    pub fn storage(address: &str) -> String {
        with_account("https://one.google.com/storage", address, None)
    }

    /// Google's app passwords, for that account.
    pub fn app_passwords(address: &str) -> String {
        with_account(super::APP_PASSWORDS, address, None)
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::states::GmailPage;

    #[test]
    fn a_path_under_home_is_shown_from_the_tilde() {
        let desktop = Desktop {
            home: Some("/home/alex".into()),
            ..Desktop::none()
        };
        assert_eq!(
            desktop.show(Path::new("/home/alex/.local/share/hocus-owl/perso")),
            "~/.local/share/hocus-owl/perso"
        );
        assert_eq!(desktop.show(Path::new("/srv/mail")), "/srv/mail");
    }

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
