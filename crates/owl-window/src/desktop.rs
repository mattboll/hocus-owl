//! What the window starts outside itself, and what it knows of the
//! desktop (window-reading.md, sections 4, 6, 8 and 10): GNOME's Settings
//! on their online accounts; a page in the browser (Gmail, its settings,
//! Google's app passwords, a mail's link), a copy's folder in the file
//! manager and an attachment's private copy in its application, through
//! the OpenURI portal, `xdg-open` without one; where to save, through the
//! FileChooser portal, Downloads without one, and the files a draft
//! attaches through it; the reader process, and the
//! web remote images come from; the home folder paths are shown from. A
//! test replaces the programs and the web, and has no portal: it never
//! starts the real GNOME Settings, a browser or a file manager, and
//! fetches nothing.

use std::collections::HashMap;
use std::ffi::OsString;
use std::io;
use std::os::unix::process::CommandExt;
use std::path::{Path, PathBuf};
use std::process::Stdio;
use std::sync::{Arc, Mutex};

use iced::futures::StreamExt;
#[cfg(target_os = "linux")]
use zbus::{OwnedObjectPath, OwnedVariant, Variant};

use crate::reader::web::{FakeWeb, Web};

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
    /// it outlives the window, and is waited for while the window runs.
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
        let child = command.spawn()?;
        tokio::spawn(waited(child));
        Ok(())
    }
}

/// A child waited for once it ends, so that none stays a zombie (#232).
pub(crate) async fn waited(mut child: tokio::process::Child) {
    let pid = child.id();
    if let Err(e) = child.wait().await {
        tracing::warn!(pid, error = %e, "waiting for a program started");
    }
}

/// Google's page for app passwords, opened in the browser.
pub const APP_PASSWORDS: &str = "https://myaccount.google.com/apppasswords";
/// Fastmail's: "Privacy & Security", where its app passwords are made
/// (fastmail.help, "App passwords").
pub const FASTMAIL_APP_PASSWORDS: &str = "https://app.fastmail.com/settings/security";
/// Apple's: "Sign-In and Security", "App-Specific Passwords" (Apple's
/// support article 102654).
pub const ICLOUD_APP_PASSWORDS: &str = "https://account.apple.com";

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
    /// A file's application, the file after its arguments.
    pub opener: Program,
    /// Where "Enregistrer…" starts, and saves without a file chooser.
    pub downloads: Option<PathBuf>,
    /// `hocus-owl-reader`.
    pub reader: PathBuf,
    /// Its variables, for the user's fonts (`owl_reader::font_env`).
    pub reader_env: Vec<(String, std::ffi::OsString)>,
    /// Where remote images come from, after the user's gesture.
    pub web: Web,
    /// What the file chooser answers, for a test: `None` asks the
    /// FileChooser portal.
    pub chosen: Option<Vec<PathBuf>>,
    /// The window's own program, run again in its place after an upgrade
    /// (daily-use.md, section 3.6).
    pub relaunch: Relaunch,
}

/// How the window runs its new program in its place.
#[derive(Clone)]
pub enum Relaunch {
    /// `execve` of its program, the path read at its start: never
    /// `current_exe()` then, which names a file dpkg replaced.
    Exec(PathBuf),
    /// A test's: notes each relaunch asked, and says the version its
    /// program on disk answers.
    Fake(Arc<FakeRelaunch>),
}

/// What a test's relaunch keeps.
#[derive(Debug, Default)]
pub struct FakeRelaunch {
    asked: Mutex<Vec<Relaunched>>,
    on_disk: Mutex<Option<String>>,
}

/// A relaunch asked: the arguments and the compositor's token.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Relaunched {
    pub args: Vec<String>,
    pub token: Option<String>,
}

impl FakeRelaunch {
    /// Its program on disk answers `version` from now on.
    pub fn on_disk(&self, version: &str) {
        *lock(&self.on_disk) = Some(version.to_owned());
    }

    /// Every relaunch asked so far.
    pub fn asked(&self) -> Vec<Relaunched> {
        lock(&self.asked).clone()
    }
}

fn lock<T>(mutex: &Mutex<T>) -> std::sync::MutexGuard<'_, T> {
    mutex
        .lock()
        .unwrap_or_else(std::sync::PoisonError::into_inner)
}

impl std::fmt::Debug for Relaunch {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        match self {
            Relaunch::Exec(path) => write!(f, "Exec({})", path.display()),
            Relaunch::Fake(_) => f.write_str("Fake"),
        }
    }
}

impl PartialEq for Relaunch {
    fn eq(&self, other: &Relaunch) -> bool {
        match (self, other) {
            (Relaunch::Exec(a), Relaunch::Exec(b)) => a == b,
            (Relaunch::Fake(a), Relaunch::Fake(b)) => Arc::ptr_eq(a, b),
            _ => false,
        }
    }
}

impl Eq for Relaunch {}

impl std::hash::Hash for Relaunch {
    fn hash<H: std::hash::Hasher>(&self, state: &mut H) {
        std::mem::discriminant(self).hash(state);
    }
}

/// The variable a compositor's token reaches a program by.
const ACTIVATION_TOKEN: &str = "XDG_ACTIVATION_TOKEN";

impl Relaunch {
    /// The window's program as it was at its start.
    pub fn mine() -> Relaunch {
        Relaunch::Exec(owl_config::program::beside(crate::PROGRAM))
    }

    /// Whether it runs a real program: the window then asks its own
    /// facts of the compositor (the token, maximized).
    pub fn is_real(&self) -> bool {
        matches!(self, Relaunch::Exec(_))
    }

    /// The version the window's program on disk answers now; `None` when
    /// it does not answer.
    pub async fn version_on_disk(self) -> Option<String> {
        match self {
            Relaunch::Fake(fake) => lock(&fake.on_disk).clone(),
            Relaunch::Exec(program) => {
                let mut command = tokio::process::Command::new(&program);
                command
                    .arg("--version")
                    .stdin(Stdio::null())
                    .stderr(Stdio::null())
                    .kill_on_drop(true);
                // A test's switch, which only a debug build has.
                if cfg!(debug_assertions) {
                    command.env_remove(owl_link::TEST_VERSION);
                }
                let output =
                    tokio::time::timeout(std::time::Duration::from_secs(5), command.output())
                        .await
                        .ok()?
                        .ok()?;
                let said = String::from_utf8_lossy(&output.stdout);
                let (_, version) = said.trim().split_once(' ')?;
                Some(version.to_owned())
            }
        }
    }

    /// Runs the new program in this one's place: only returns when it
    /// could not.
    pub fn run(&self, args: &[String], token: Option<&str>) -> Result<(), String> {
        match self {
            Relaunch::Fake(fake) => {
                lock(&fake.asked).push(Relaunched {
                    args: args.to_vec(),
                    token: token.map(str::to_owned),
                });
                Ok(())
            }
            Relaunch::Exec(program) => {
                tracing::info!(program = %program.display(), "running the new window in this one's place");
                let mut command = std::process::Command::new(program);
                command.args(args);
                if cfg!(debug_assertions) {
                    command.env_remove(owl_link::TEST_VERSION);
                }
                match token {
                    Some(token) => command.env(ACTIVATION_TOKEN, token),
                    None => command.env_remove(ACTIVATION_TOKEN),
                };
                Err(command.exec().to_string())
            }
        }
    }
}

impl Desktop {
    /// The session's, the portal on the bus at `session_bus`: GNOME's
    /// Settings start outside GNOME only as GNOME's (spike 12), so they
    /// are told they are.
    pub fn session(session_bus: Option<String>) -> Desktop {
        let mut online_accounts = Program::named("gnome-control-center", &["online-accounts"]);
        online_accounts.set = vec![("XDG_CURRENT_DESKTOP".into(), "GNOME".into())];
        let home = std::env::var_os("HOME").map(PathBuf::from);
        let config_home = std::env::var_os("XDG_CONFIG_HOME")
            .map(PathBuf::from)
            .filter(|p| p.is_absolute())
            .or_else(|| home.as_ref().map(|h| h.join(".config")));
        let downloads = home
            .as_deref()
            .zip(config_home.as_deref())
            .and_then(|(home, config)| crate::reader::files::downloads(home, config));
        Desktop {
            home,
            portal: session_bus,
            online_accounts,
            browser: Program::named("xdg-open", &[]),
            files: Program::named("xdg-open", &[]),
            opener: Program::named("xdg-open", &[]),
            downloads,
            reader: crate::reader::process::beside_me(),
            reader_env: owl_reader::font_env(|name| std::env::var_os(name)),
            web: Web::Http,
            chosen: None,
            relaunch: Relaunch::mine(),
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
            opener: Program::named("/nonexistent/xdg-open", &[]),
            downloads: None,
            reader: PathBuf::from("/nonexistent/hocus-owl-reader"),
            reader_env: Vec::new(),
            web: Web::Fake(FakeWeb::new(|_| None)),
            chosen: Some(Vec::new()),
            relaunch: Relaunch::Fake(Arc::default()),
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

    /// `file` in its application: through the portal, else the program.
    pub async fn open_file(self, file: PathBuf) -> Result<(), String> {
        match portal(self.portal.clone(), Asked::File(file.clone())).await {
            Ok(()) => Ok(()),
            Err(e) => {
                tracing::info!(error = %e, "no OpenURI portal: the opener program");
                let file = file.to_string_lossy().into_owned();
                self.opener.start(&[&file]).map_err(|e| e.to_string())
            }
        }
    }

    /// Where the user saves `name`, from Downloads: through the
    /// FileChooser portal; without one, in Downloads. `None` when they
    /// did not choose.
    pub async fn save_as(self, title: String, name: String) -> Result<Option<PathBuf>, String> {
        match chosen(
            self.portal.clone(),
            &title,
            &name,
            self.downloads.as_deref(),
        )
        .await
        {
            Ok(path) => Ok(path),
            Err(e) => {
                tracing::info!(error = %e, "no FileChooser portal: saved in Downloads");
                match &self.downloads {
                    Some(folder) => Ok(Some(folder.join(&name))),
                    None => Err("no Downloads folder".to_owned()),
                }
            }
        }
    }

    /// The files the user chooses to attach, through the FileChooser
    /// portal (several at once); none when they chose none, or when
    /// there is no portal.
    pub async fn choose_files(self, title: String) -> Result<Vec<PathBuf>, String> {
        if let Some(chosen) = self.chosen {
            return Ok(chosen);
        }
        opened_files(self.portal.clone(), &title).await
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

#[cfg(target_os = "linux")]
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

    fn open_file(
        &self,
        parent_window: &str,
        fd: zbus::Fd<'_>,
        options: HashMap<&str, Variant<'_>>,
    ) -> zbus::Result<OwnedObjectPath>;
}

#[cfg(target_os = "linux")]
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

    fn open_file(
        &self,
        parent_window: &str,
        title: &str,
        options: HashMap<&str, Variant<'_>>,
    ) -> zbus::Result<OwnedObjectPath>;
}

#[cfg(target_os = "linux")]
#[zbus::proxy(
    interface = "org.freedesktop.portal.Request",
    default_service = "org.freedesktop.portal.Desktop"
)]
trait PortalRequest {
    #[zbus(signal)]
    fn response(&self, response: u32, results: HashMap<String, OwnedVariant>) -> zbus::Result<()>;
}

/// A new connection to the session bus at `bus`, for one portal call.
#[cfg(target_os = "linux")]
pub(crate) async fn connect(bus: Option<String>) -> Result<zbus::Connection, String> {
    let bus = bus.ok_or("no session bus")?;
    zbus::connection::Builder::address(bus.as_str())
        .build()
        .await
        .map_err(|e| e.to_string())
}

#[cfg(target_os = "linux")]
static TOKENS: std::sync::atomic::AtomicU64 = std::sync::atomic::AtomicU64::new(0);

/// A portal call that answers through a Request: its `Response` is
/// followed before `ask` runs (the portal's documented way, else the
/// answer can come first), on the path the `handle_token` given to `ask`
/// names. `None` when the Request ended without one.
#[cfg(target_os = "linux")]
pub(crate) async fn portal_request<F>(
    connection: &zbus::Connection,
    ask: impl FnOnce(String) -> F,
) -> zbus::Result<Option<(u32, HashMap<String, OwnedVariant>)>>
where
    F: std::future::Future<Output = zbus::Result<()>>,
{
    let token = format!(
        "owl{}_{}",
        std::process::id(),
        TOKENS.fetch_add(1, std::sync::atomic::Ordering::Relaxed)
    );
    let sender = connection
        .unique_name()
        .map(|n| n.trim_start_matches(':').replace('.', "_"))
        .unwrap_or_default();
    let request = PortalRequestProxy::builder(connection)
        .path(format!(
            "/org/freedesktop/portal/desktop/request/{sender}/{token}"
        ))
        .build()
        .await?;
    let mut responses = request.receive_response().await?;
    ask(token).await?;
    let Some(response) = responses.next().await else {
        return Ok(None);
    };
    let args = response.args()?;
    Ok(Some((args.response, args.results.clone())))
}

enum Asked {
    Uri(String),
    /// A file in its application.
    File(PathBuf),
    /// The folder shown: the portal opens the one holding the file given,
    /// so a file of it is given.
    Folder(PathBuf),
}

/// Asks the portal on the bus at `bus`; its request's answer is the
/// desktop's, not awaited.
#[cfg(target_os = "linux")]
async fn portal(bus: Option<String>, asked: Asked) -> Result<(), String> {
    let connection = connect(bus).await?;
    let portal = OpenUriProxy::new(&connection)
        .await
        .map_err(|e| e.to_string())?;
    match asked {
        Asked::Uri(uri) => portal
            .open_uri("", &uri, HashMap::new())
            .await
            .map(drop)
            .map_err(|e| e.to_string()),
        Asked::File(path) => {
            let file = tokio::task::spawn_blocking(move || std::fs::File::open(path))
                .await
                .map_err(|e| e.to_string())?
                .map_err(|e| e.to_string())?;
            portal
                .open_file("", zbus::Fd::from(&file), HashMap::new())
                .await
                .map(drop)
                .map_err(|e| e.to_string())
        }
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

/// What the FileChooser asks.
enum Choose<'a> {
    /// Where to save `name`, from `folder`.
    Save {
        name: &'a str,
        folder: Option<&'a Path>,
    },
    /// Files to open, several at once.
    Open,
}

/// Where the user saves: the FileChooser's first answer.
async fn chosen(
    bus: Option<String>,
    title: &str,
    name: &str,
    folder: Option<&Path>,
) -> Result<Option<PathBuf>, String> {
    let files = file_chooser(bus, title, Choose::Save { name, folder }).await?;
    Ok(files.into_iter().next())
}

/// The files the user opens.
async fn opened_files(bus: Option<String>, title: &str) -> Result<Vec<PathBuf>, String> {
    file_chooser(bus, title, Choose::Open).await
}

/// The FileChooser's answer: its Request's `Response`, followed before
/// asking (the portal's documented way), on the path its token gives.
/// Nothing chosen: no file.
#[cfg(target_os = "linux")]
async fn file_chooser(
    bus: Option<String>,
    title: &str,
    choose: Choose<'_>,
) -> Result<Vec<PathBuf>, String> {
    let connection = connect(bus).await?;
    let asked = async {
        let portal = FileChooserProxy::new(&connection).await?;
        let answer = portal_request(&connection, |token| async move {
            let mut options: HashMap<&str, Variant<'_>> = HashMap::new();
            options.insert("handle_token", Variant::from(token.as_str()));
            match choose {
                Choose::Save { name, folder } => {
                    options.insert("current_name", Variant::from(name));
                    if let Some(folder) = folder {
                        let mut bytes = folder.as_os_str().as_encoded_bytes().to_vec();
                        bytes.push(0);
                        options.insert("current_folder", Variant::from(bytes));
                    }
                    portal.save_file("", title, options).await.map(drop)
                }
                Choose::Open => {
                    options.insert("multiple", Variant::from(true));
                    portal.open_file("", title, options).await.map(drop)
                }
            }
        })
        .await?;
        let Some((0, results)) = answer else {
            return Ok(Vec::new());
        };
        let uris: Vec<String> = results
            .get("uris")
            .and_then(|v| Vec::<String>::try_from(v.clone()).ok())
            .unwrap_or_default();
        Ok::<_, zbus::Error>(
            uris.iter()
                .filter_map(|uri| url::Url::parse(uri).ok())
                .filter_map(|url| url.to_file_path().ok())
                .collect(),
        )
    };
    asked.await.map_err(|e| e.to_string())
}

/// No portals off Linux yet (`open` and the system's panels on macOS,
/// docs/spikes/14-macos.md): what the desktop has no portal for is done
/// as without a session bus.
#[cfg(not(target_os = "linux"))]
async fn portal(_bus: Option<String>, _asked: Asked) -> Result<(), String> {
    Err("no portal on this system".to_owned())
}

#[cfg(not(target_os = "linux"))]
async fn file_chooser(
    _bus: Option<String>,
    _title: &str,
    _choose: Choose<'_>,
) -> Result<Vec<PathBuf>, String> {
    Err("no portal on this system".to_owned())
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

    /// A day of the account's Google Calendar, where an invitation is
    /// answered (gmail-misses.md section 6.2): the account chosen by
    /// `authuser`, as Gmail's pages are.
    pub fn calendar_day(address: &str, year: i32, month: u8, day: u8) -> String {
        with_account(
            &format!("https://calendar.google.com/calendar/r/day/{year}/{month}/{day}"),
            address,
            None,
        )
    }

    /// A conversation in Gmail, by its `X-GM-THRID`.
    pub fn conversation(address: &str, thrid: u64) -> String {
        with_account(
            "https://mail.google.com/mail/",
            address,
            Some(&format!("all/{thrid:x}")),
        )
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
