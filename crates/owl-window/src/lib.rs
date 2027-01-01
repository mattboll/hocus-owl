//! hocus-owl's window (window-reading.md): iced, its kit in [`ui`]. It
//! only reads: the stores open read-only, every change asked of the
//! background process over the link; its loop never blocks (SQLite and
//! files on blocking threads, the link on tokio, results as messages).

// The portals and AT-SPI are Linux's only (docs/spikes/14-macos.md):
// elsewhere, what only they use is left unused until their port.
#![cfg_attr(not(target_os = "linux"), allow(dead_code, unused_imports))]

pub mod a11y;
// `activate` and `dropped` are Wayland's on Linux; elsewhere, stand-ins
// that answer as off Wayland (docs/spikes/14-macos.md).
#[cfg_attr(not(target_os = "linux"), path = "elsewhere/activate.rs")]
pub mod activate;
pub mod app;
pub mod clock;
pub mod composer;
pub mod desktop;
#[cfg_attr(not(target_os = "linux"), path = "elsewhere/dropped.rs")]
pub mod dropped;
pub mod fonts;
pub mod later;
pub mod link;
pub mod list;
pub mod portal;
pub mod printing;
pub mod reader;
pub mod search;
pub mod sending;
pub mod sheets;
pub mod shortcut;
pub mod sidebar;
pub mod signed;
pub mod states;
pub mod stores;
pub mod theme;
pub mod triage;
pub mod ui;
pub mod words;

/// The tests' keyboard, which the tests of `tests/` share.
#[cfg(test)]
#[path = "../tests/keyboard.rs"]
mod keyboard;

pub use app::{Boot, Message, Restart, Window, Write};

/// The window's application id, as the desktop file names it
/// (`hocus-owl.desktop`): the desktop ties the window to its launcher by
/// it. Its title is the name people read (`Window::title`).
pub const APP_ID: &str = "hocus-owl";
/// The window's program, beside the others.
pub const PROGRAM: &str = "hocus-owl-window";

/// Runs the window until it is closed: the background process, the copy
/// and the tray go on.
pub fn run(boot: Boot) -> iced::Result {
    // After an upgrade, the size the window before had.
    let size = boot
        .restart
        .size
        .map_or(iced::Size::new(1280.0, 800.0), |(w, h)| {
            iced::Size::new(w as f32, h as f32)
        });
    let window = iced::window::Settings {
        size,
        maximized: boot.restart.maximized,
        min_size: Some(iced::Size::new(480.0, 360.0)),
        // Its close goes through the window's own (`Message::Close`): the
        // draft saved first.
        exit_on_close_request: false,
        platform_specific: platform_specific(),
        ..iced::window::Settings::default()
    };
    let mut application = iced::application(
        move || {
            let (window, task) = Window::new(boot.clone());
            (window.describing(), task)
        },
        Window::update,
        Window::view,
    )
    .title(Window::title)
    .subscription(Window::subscription)
    .theme(Window::theme)
    .window(window)
    .default_font(fonts::MANROPE);
    for font in fonts::all() {
        application = application.font(font);
    }
    application.run()
}

/// The application id is Wayland's and X11's; macOS takes the bundle's
/// identifier instead (docs/spikes/14-macos.md).
#[cfg(target_os = "linux")]
fn platform_specific() -> iced::window::settings::PlatformSpecific {
    iced::window::settings::PlatformSpecific {
        application_id: APP_ID.to_owned(),
        ..iced::window::settings::PlatformSpecific::default()
    }
}

#[cfg(not(target_os = "linux"))]
fn platform_specific() -> iced::window::settings::PlatformSpecific {
    iced::window::settings::PlatformSpecific::default()
}
