//! Files dropped on the window, off Linux: winit tells them there, as off
//! Wayland on Linux (docs/spikes/14-macos.md).

use std::path::PathBuf;

use iced::futures::channel::mpsc;

pub fn watch(
    _window: &dyn iced::window::Window,
) -> Result<mpsc::UnboundedReceiver<PathBuf>, String> {
    Err("not a Wayland display: winit tells the drops".to_owned())
}
