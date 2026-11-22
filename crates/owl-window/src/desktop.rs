//! What the window starts outside itself, and what it knows of the
//! desktop (window-reading.md, sections 6, 8 and 10): GNOME's Settings on
//! their online accounts, a page in the browser, the home folder paths
//! are shown from; the reader process, the portals a mail's links and
//! attachments go through, the web remote images come from, the
//! Downloads folder. A test replaces the programs, the portals and the
//! web: it never starts the real GNOME Settings nor a browser, and
//! fetches nothing.

use std::ffi::OsString;
use std::io;
use std::path::{Path, PathBuf};
use std::process::Stdio;

use crate::reader::portals::Portals;
use crate::reader::web::Web;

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
    /// GNOME's Settings, on their online accounts.
    pub online_accounts: Program,
    /// The browser, the page's address after its arguments.
    pub browser: Program,
    /// `hocus-owl-reader`.
    pub reader: PathBuf,
    pub portals: Portals,
    pub web: Web,
    /// Where "Enregistrer…" starts.
    pub downloads: Option<PathBuf>,
}

impl Desktop {
    /// The session's: GNOME's Settings start outside GNOME only as GNOME's
    /// (spike 12), so they are told they are.
    pub fn session() -> Desktop {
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
        let browser = Program::named("xdg-open", &[]);
        Desktop {
            home,
            online_accounts,
            portals: Portals::Session {
                bus: std::env::var("DBUS_SESSION_BUS_ADDRESS").ok(),
                fallback: browser.clone(),
            },
            browser,
            reader: crate::reader::process::beside_me(),
            web: Web::Http,
            downloads,
        }
    }

    /// Nothing to start: a program that is not there.
    pub fn none() -> Desktop {
        let browser = Program::named("/nonexistent/xdg-open", &[]);
        Desktop {
            home: None,
            online_accounts: Program::named("/nonexistent/gnome-control-center", &[]),
            portals: Portals::Session {
                bus: None,
                fallback: browser.clone(),
            },
            browser,
            reader: PathBuf::from("/nonexistent/hocus-owl-reader"),
            web: Web::Fake(crate::reader::web::FakeWeb::new(|_| None)),
            downloads: None,
        }
    }

    /// `path` as people read it: `~/.local/share/hocus-owl/perso`.
    pub fn show(&self, path: &Path) -> String {
        match self.home.as_deref().and_then(|h| path.strip_prefix(h).ok()) {
            Some(under) => format!("~/{}", under.display()),
            None => path.display().to_string(),
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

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
}
