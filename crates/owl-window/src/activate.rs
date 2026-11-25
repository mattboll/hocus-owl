//! The focus a click elsewhere gave the window (daily-use.md, section
//! 1.4): a Wayland compositor lets a window take the focus only with the
//! token of the user's gesture (xdg-activation), which the notification
//! server gave the background process, and the background process hands
//! on: in `XDG_ACTIVATION_TOKEN` to a window it starts, in `show` to one
//! connected. iced asks winit for no token of its own, so the window
//! activates its surface itself, on the display winit already holds: a
//! queue of its own there, `xdg_activation_v1.activate`, and nothing else.
//! Off Wayland, iced's own request for the focus does what it can.

use std::ffi::c_void;
use std::ptr::NonNull;

use raw_window_handle::{RawDisplayHandle, RawWindowHandle};
use wayland_client::backend::{Backend, ObjectId};
use wayland_client::globals::{GlobalListContents, registry_queue_init};
use wayland_client::protocol::wl_registry::{self, WlRegistry};
use wayland_client::protocol::wl_surface::WlSurface;
use wayland_client::{Connection, Dispatch, Proxy, QueueHandle};
use wayland_protocols::xdg::activation::v1::client::xdg_activation_v1::{self, XdgActivationV1};

/// The variable a compositor's token reaches a program by.
const VARIABLE: &str = "XDG_ACTIVATION_TOKEN";

/// The token this program was started with, if any.
pub fn from_env() -> Option<String> {
    std::env::var(VARIABLE).ok().filter(|t| !t.is_empty())
}

/// Activates `window` with `token`, when it is a Wayland surface; what
/// went wrong, else.
pub fn activate(window: &dyn iced::window::Window, token: &str) -> Result<(), String> {
    let surface = match window.window_handle().map_err(|e| e.to_string())?.as_raw() {
        RawWindowHandle::Wayland(handle) => handle.surface,
        _ => return Err("not a Wayland window".to_owned()),
    };
    let display = match window.display_handle().map_err(|e| e.to_string())?.as_raw() {
        RawDisplayHandle::Wayland(handle) => handle.display,
        _ => return Err("not a Wayland display".to_owned()),
    };
    on_wayland(display, surface, token)
}

/// No events are read: the activation is one request.
struct Quiet;

impl Dispatch<WlRegistry, GlobalListContents> for Quiet {
    fn event(
        _: &mut Self,
        _: &WlRegistry,
        _: wl_registry::Event,
        _: &GlobalListContents,
        _: &Connection,
        _: &QueueHandle<Self>,
    ) {
    }
}

impl Dispatch<XdgActivationV1, ()> for Quiet {
    fn event(
        _: &mut Self,
        _: &XdgActivationV1,
        _: xdg_activation_v1::Event,
        _: &(),
        _: &Connection,
        _: &QueueHandle<Self>,
    ) {
    }
}

fn on_wayland(
    display: NonNull<c_void>,
    surface: NonNull<c_void>,
    token: &str,
) -> Result<(), String> {
    // SAFETY: `display` is winit's `wl_display`, alive while its window
    // is, which iced holds for the length of this call; a foreign display
    // is never closed by the backend made of it.
    let backend = unsafe { Backend::from_foreign_display(display.as_ptr().cast()) };
    let connection = Connection::from_backend(backend);
    let (globals, mut queue) =
        registry_queue_init::<Quiet>(&connection).map_err(|e| e.to_string())?;
    let activation: XdgActivationV1 = globals
        .bind(&queue.handle(), 1..=1, ())
        .map_err(|e| format!("the compositor has no xdg-activation: {e}"))?;
    // SAFETY: `surface` is the window's `wl_surface`, a proxy of that
    // display, alive as long as the display here.
    let id = unsafe { ObjectId::from_ptr(WlSurface::interface(), surface.as_ptr().cast()) }
        .map_err(|e| e.to_string())?;
    let surface = WlSurface::from_id(&connection, id).map_err(|e| e.to_string())?;
    activation.activate(token.to_owned(), &surface);
    activation.destroy();
    queue.roundtrip(&mut Quiet).map_err(|e| e.to_string())?;
    Ok(())
}
