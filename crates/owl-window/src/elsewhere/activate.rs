//! The focus a click elsewhere gave the window, off Linux: no
//! xdg-activation there, and none needed on macOS, where the system raises
//! the application it activates (docs/spikes/14-macos.md). Answered as off
//! Wayland on Linux: iced's own request for the focus does what it can.

const NOT_HERE: &str = "no xdg-activation on this system";

/// No token is handed on here.
pub fn from_env() -> Option<String> {
    None
}

pub fn activate(_window: &dyn iced::window::Window, _token: &str) -> Result<(), String> {
    Err(NOT_HERE.to_owned())
}

pub fn token(_window: &dyn iced::window::Window) -> Result<String, String> {
    Err(NOT_HERE.to_owned())
}
