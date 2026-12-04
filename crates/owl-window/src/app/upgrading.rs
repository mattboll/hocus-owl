//! The window after an upgrade (daily-use.md, section 3.6): on the
//! background process's `upgrading`, it saves its draft as its close does,
//! asks the compositor for a token when it has the focus, and runs its new
//! program in its place, on the same account and place, its conversation
//! and its draft. No banner, nothing to click. A sheet open (an account's
//! settings, adding one, the composer's file chooser) is let be: the
//! window relaunches once it closes, or at once when the new background
//! process speaks another protocol. A window that missed `upgrading`
//! relaunches when the background process it meets is the version its own
//! program on disk now answers.

use iced::Task;
use owl_link::Problem;

use super::{CLOSE_WAIT, Message, Window};
use crate::composer;

/// Where the window stands with an upgrade.
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq)]
pub enum Upgrade {
    #[default]
    None,
    /// Told while a sheet is open: once it closes.
    Pending,
    /// Saving its draft, then running the new program.
    Relaunching,
}

/// Why the window asked its program on disk for its version.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum Asked {
    /// A background process of this version welcomed it.
    Welcome(String),
    /// The background process refused it: another protocol.
    Refused,
}

impl Window {
    /// The background process said `upgrading`, or is the version this
    /// window's program now answers (`why`).
    pub(super) fn upgrade(&mut self, why: &'static str) -> Task<Message> {
        match self.upgrade {
            Upgrade::Relaunching => Task::none(),
            _ if self.sheet_open() => {
                tracing::info!(
                    why,
                    "upgrading: the window relaunches once its sheet closes"
                );
                self.upgrade = Upgrade::Pending;
                Task::none()
            }
            _ => self.relaunch(why),
        }
    }

    /// A sheet open, which an upgrade lets be.
    fn sheet_open(&self) -> bool {
        self.sheets.is_open() || self.composing.choosing()
    }

    /// The relaunch asked while a sheet was open, now that it closed.
    pub(super) fn upgrade_due(&mut self) -> Task<Message> {
        if self.upgrade == Upgrade::Pending && !self.sheet_open() {
            self.relaunch("upgrading, its sheet closed")
        } else {
            Task::none()
        }
    }

    /// Another protocol refused the window: with an upgrade pending, it
    /// relaunches at once (what the sheet held unsaved is lost); else
    /// when its program on disk is another version now.
    pub(super) fn refused_upgrade(&mut self, problem: &Problem) -> Task<Message> {
        if problem.code != owl_link::code::PROTOCOL {
            return Task::none();
        }
        if self.upgrade == Upgrade::Pending {
            return self.relaunch("upgrading, and refused by another protocol");
        }
        self.ask_disk(Asked::Refused)
    }

    /// Connected to a background process of `version`: one other than this
    /// window's is looked into.
    pub(super) fn welcomed(&mut self, version: &str) -> Task<Message> {
        if version == owl_link::version() || self.upgrade != Upgrade::None {
            return Task::none();
        }
        self.ask_disk(Asked::Welcome(version.to_owned()))
    }

    fn ask_disk(&self, asked: Asked) -> Task<Message> {
        let relaunch = self.desktop.relaunch.clone();
        Task::perform(relaunch.version_on_disk(), move |disk| {
            Message::OnDisk(asked.clone(), disk)
        })
    }

    /// What its program on disk answered.
    pub(super) fn on_disk(&mut self, asked: Asked, disk: Option<String>) -> Task<Message> {
        let Some(disk) = disk else {
            return Task::none();
        };
        match asked {
            // Its own program is that version now: it missed `upgrading`.
            Asked::Welcome(version) if disk == version => {
                tracing::info!(version = %version, "the window's program was upgraded");
                self.upgrade("its program on disk is the background process's version")
            }
            // A background process of another build: nothing changes
            // while the protocol agrees.
            Asked::Welcome(_) => Task::none(),
            Asked::Refused if disk != owl_link::version() => {
                tracing::info!(version = %disk, "another protocol, and a new program");
                self.relaunch("refused by another protocol, its program on disk new")
            }
            Asked::Refused => Task::none(),
        }
    }

    /// The draft saved and closed (as the window's close does, 5 s at
    /// most), the token asked when it has the focus, then the new program
    /// run in its place. `why` is logged (#172).
    fn relaunch(&mut self, why: &'static str) -> Task<Message> {
        tracing::info!(why, "the window relaunches");
        self.upgrade = Upgrade::Relaunching;
        let args = self.relaunch_args();
        let cx = composer::Ctx {
            account: None,
            lang: self.lang,
            client: self.link.client(),
            store: None,
            desktop: &self.desktop,
        };
        let closing = self.composing.closing(&cx);
        let saved = Task::future(async move {
            let Some(closing) = closing else {
                return;
            };
            match tokio::time::timeout(CLOSE_WAIT, closing).await {
                Ok(Ok(())) => {}
                Ok(Err(e)) => tracing::warn!(error = %e, "a draft did not close"),
                Err(_) => {
                    tracing::warn!("a draft not saved in time: the window relaunches all the same")
                }
            }
        });
        // A test's relaunch has no compositor to ask.
        if !self.desktop.relaunch.is_real() {
            return saved.map(move |()| Message::Relaunch(args.clone(), None));
        }
        let focused = self.focused;
        saved.then(move |()| {
            let args = args.clone();
            iced::window::latest().then(move |id| {
                let args = args.clone();
                let Some(id) = id else {
                    return Task::done(Message::Relaunch(args, None));
                };
                let maximized = iced::window::is_maximized(id);
                maximized.then(move |maximized| {
                    let mut args = args.clone();
                    if maximized {
                        args.push("--maximized".to_owned());
                    }
                    if !focused {
                        return Task::done(Message::Relaunch(args, None));
                    }
                    iced::window::run(id, |window| crate::activate::token(window)).map(
                        move |token| {
                            if let Err(e) = &token {
                                tracing::info!(error = %e, "no token for the new window");
                            }
                            Message::Relaunch(args.clone(), token.ok())
                        },
                    )
                })
            })
        })
    }

    /// Runs the new program; only comes back when it could not.
    pub(super) fn run_new(&self, args: &[String], token: Option<&str>) -> Task<Message> {
        if let Err(e) = self.desktop.relaunch.run(args, token) {
            tracing::error!(error = %e, "the new window does not run: this one stays");
        }
        Task::none()
    }

    /// `--account ID --place PLACE [--conversation ID] [--draft ID]
    /// [--size W×H]`: what the new window opens on. A search typed, the
    /// list's scroll and the reader's selection are not kept.
    fn relaunch_args(&self) -> Vec<String> {
        let mut args = Vec::new();
        if let Some(account) = &self.current {
            args.extend(["--account".to_owned(), account.to_string()]);
            args.extend(["--place".to_owned(), self.list.place().name().to_owned()]);
            if let Some((shown, opened)) = self.opened()
                && &shown == account
            {
                args.extend(["--conversation".to_owned(), opened.conversation.to_string()]);
            }
            if let Some(composer) = self.composing.get()
                && &composer.account == account
                && let Some(draft) = &composer.draft
            {
                args.extend(["--draft".to_owned(), draft.id.0.to_string()]);
            }
        }
        args.extend([
            "--size".to_owned(),
            format!("{}x{}", self.size.width.round(), self.size.height.round()),
        ]);
        args
    }
}
