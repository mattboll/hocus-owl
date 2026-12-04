//! Files dropped on the window (writing.md, section 2: "a file dropped on
//! the composer too"). Off Wayland, winit tells them. On Wayland, winit
//! 0.30 tells none (its drag and drop is X11's, Windows' and macOS's), so
//! the window takes them itself, on the display winit already holds, as
//! `activate` does: a queue of its own on a thread of its own, a
//! `wl_data_device` for each seat, the `text/uri-list` of a drop read
//! whole, its local files' paths handed to the window. A drop is taken
//! whatever is under it; the window attaches it only while a composer is
//! open.

use std::ffi::{OsString, c_void};
use std::io::Read;
use std::os::fd::AsFd;
use std::os::unix::ffi::OsStringExt;
use std::path::PathBuf;
use std::ptr::NonNull;
use std::sync::Mutex;

use iced::futures::channel::mpsc;
use raw_window_handle::RawDisplayHandle;
use wayland_client::backend::Backend;
use wayland_client::globals::{GlobalListContents, registry_queue_init};
use wayland_client::protocol::wl_data_device::{self, WlDataDevice};
use wayland_client::protocol::wl_data_device_manager::{self, DndAction, WlDataDeviceManager};
use wayland_client::protocol::wl_data_offer::{self, WlDataOffer};
use wayland_client::protocol::wl_registry::{self, WlRegistry};
use wayland_client::protocol::wl_seat::{self, WlSeat};
use wayland_client::{Connection, Dispatch, Proxy, QueueHandle, event_created_child};

/// What a file manager drops: one URI a line (RFC 2483).
const URI_LIST: &str = "text/uri-list";

/// The files dropped on `window`, as they come; what went wrong, else
/// (not a Wayland window: winit tells them there).
pub fn watch(
    window: &dyn iced::window::Window,
) -> Result<mpsc::UnboundedReceiver<PathBuf>, String> {
    let display = match window.display_handle().map_err(|e| e.to_string())?.as_raw() {
        RawDisplayHandle::Wayland(handle) => handle.display,
        _ => return Err("not a Wayland display".to_owned()),
    };
    let (sender, receiver) = mpsc::unbounded();
    let started = Display(display);
    let (ready, ready_rx) = std::sync::mpsc::channel();
    std::thread::Builder::new()
        .name("dropped files".to_owned())
        .spawn(move || {
            let display = started;
            if let Err(e) = on_wayland(display.0, sender, &ready) {
                let _ = ready.send(Err(e));
            }
        })
        .map_err(|e| e.to_string())?;
    match ready_rx.recv() {
        Ok(Ok(())) => Ok(receiver),
        Ok(Err(e)) => Err(e),
        Err(_) => Err("the thread for dropped files stopped".to_owned()),
    }
}

/// winit's `wl_display`, handed to the thread that reads its drops.
struct Display(NonNull<c_void>);

// SAFETY: a `wl_display` is made to be used from several threads
// (libwayland locks it); the pointer is only handed over, and the display
// lives as long as the program: iced exits when its window closes.
unsafe impl Send for Display {}

fn on_wayland(
    display: NonNull<c_void>,
    sender: mpsc::UnboundedSender<PathBuf>,
    ready: &std::sync::mpsc::Sender<Result<(), String>>,
) -> Result<(), String> {
    // SAFETY: `display` is winit's `wl_display`, alive as long as the
    // program (see `Display`); a foreign display is never closed by the
    // backend made of it.
    let backend = unsafe { Backend::from_foreign_display(display.as_ptr().cast()) };
    let connection = Connection::from_backend(backend);
    let (globals, mut queue) =
        registry_queue_init::<Drops>(&connection).map_err(|e| e.to_string())?;
    let handle = queue.handle();
    let manager: WlDataDeviceManager = globals
        .bind(&handle, 1..=3, ())
        .map_err(|e| format!("the compositor has no data device manager: {e}"))?;
    let seats: Vec<WlSeat> = globals.contents().with_list(|list| {
        list.iter()
            .filter(|g| g.interface == WlSeat::interface().name)
            .map(|g| globals.registry().bind(g.name, 1, &handle, ()))
            .collect()
    });
    if seats.is_empty() {
        return Err("the compositor has no seat".to_owned());
    }
    let _devices: Vec<WlDataDevice> = seats
        .iter()
        .map(|seat| manager.get_data_device(seat, &handle, ()))
        .collect();
    let mut drops = Drops {
        sender,
        connection: connection.clone(),
        over: None,
    };
    queue.roundtrip(&mut drops).map_err(|e| e.to_string())?;
    let _ = ready.send(Ok(()));
    tracing::info!(seats = seats.len(), "dropped files are taken");
    while !drops.sender.is_closed() {
        if let Err(e) = queue.blocking_dispatch(&mut drops) {
            tracing::warn!(error = %e, "dropped files are no longer taken");
            break;
        }
    }
    Ok(())
}

/// The drops' state: where the paths go, the offer being dragged over.
struct Drops {
    sender: mpsc::UnboundedSender<PathBuf>,
    connection: Connection,
    over: Option<WlDataOffer>,
}

/// An offer's types, as the compositor lists them.
#[derive(Default)]
struct Offered(Mutex<Vec<String>>);

impl Offered {
    fn has(&self, mime: &str) -> bool {
        self.0
            .lock()
            .is_ok_and(|types| types.iter().any(|t| t == mime))
    }
}

impl Dispatch<WlRegistry, GlobalListContents> for Drops {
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

impl Dispatch<WlSeat, ()> for Drops {
    fn event(
        _: &mut Self,
        _: &WlSeat,
        _: wl_seat::Event,
        _: &(),
        _: &Connection,
        _: &QueueHandle<Self>,
    ) {
    }
}

impl Dispatch<WlDataDeviceManager, ()> for Drops {
    fn event(
        _: &mut Self,
        _: &WlDataDeviceManager,
        _: wl_data_device_manager::Event,
        _: &(),
        _: &Connection,
        _: &QueueHandle<Self>,
    ) {
    }
}

impl Dispatch<WlDataOffer, Offered> for Drops {
    fn event(
        _: &mut Self,
        _: &WlDataOffer,
        event: wl_data_offer::Event,
        offered: &Offered,
        _: &Connection,
        _: &QueueHandle<Self>,
    ) {
        if let wl_data_offer::Event::Offer { mime_type } = event
            && let Ok(mut types) = offered.0.lock()
        {
            types.push(mime_type);
        }
    }
}

impl Dispatch<WlDataDevice, ()> for Drops {
    fn event(
        drops: &mut Self,
        _: &WlDataDevice,
        event: wl_data_device::Event,
        _: &(),
        _: &Connection,
        _: &QueueHandle<Self>,
    ) {
        match event {
            wl_data_device::Event::Enter { serial, id, .. } => {
                if let Some(old) = drops.over.take() {
                    old.destroy();
                }
                let Some(offer) = id else { return };
                let files = offer.data::<Offered>().is_some_and(|o| o.has(URI_LIST));
                offer.accept(serial, files.then(|| URI_LIST.to_owned()));
                if offer.version() >= 3 {
                    let action = if files {
                        DndAction::Copy
                    } else {
                        DndAction::empty()
                    };
                    offer.set_actions(action, action);
                }
                drops.over = Some(offer);
            }
            wl_data_device::Event::Leave => {
                if let Some(offer) = drops.over.take() {
                    offer.destroy();
                }
            }
            wl_data_device::Event::Drop => {
                if let Some(offer) = drops.over.take() {
                    receive(offer, drops.sender.clone(), drops.connection.clone());
                }
            }
            // The clipboard's offer: iced's own device reads it.
            wl_data_device::Event::Selection { id: Some(offer) } => offer.destroy(),
            _ => {}
        }
    }

    event_created_child!(Drops, WlDataDevice, [
        wl_data_device::EVT_DATA_OFFER_OPCODE => (WlDataOffer, Offered::default()),
    ]);
}

/// The dropped list read on a thread of its own, so that a source slow to
/// write holds no other drop; its paths sent, the offer finished.
fn receive(offer: WlDataOffer, sender: mpsc::UnboundedSender<PathBuf>, connection: Connection) {
    let (mut reader, writer) = match std::io::pipe() {
        Ok(pipe) => pipe,
        Err(e) => {
            tracing::warn!(error = %e, "a drop not read: no pipe");
            offer.destroy();
            return;
        }
    };
    offer.receive(URI_LIST.to_owned(), writer.as_fd());
    let _ = connection.flush();
    // The source holds its own end: ours closed, the read ends with its.
    drop(writer);
    let spawned = std::thread::Builder::new()
        .name("a drop".to_owned())
        .spawn(move || {
            let mut list = Vec::new();
            match reader.read_to_end(&mut list) {
                Ok(_) => {
                    let paths = paths(&list);
                    tracing::info!(files = paths.len(), "files dropped");
                    for path in paths {
                        let _ = sender.unbounded_send(path);
                    }
                }
                Err(e) => tracing::warn!(error = %e, "a drop not read"),
            }
            if offer.version() >= 3 {
                offer.finish();
            }
            offer.destroy();
            let _ = connection.flush();
        });
    if let Err(e) = spawned {
        tracing::warn!(error = %e, "a drop not read: no thread");
    }
}

/// The local files of a `text/uri-list`: `file:` URIs with no host or
/// `localhost`, decoded; comments and other schemes left out.
fn paths(list: &[u8]) -> Vec<PathBuf> {
    list.split(|b| *b == b'\n')
        .map(|line| line.strip_suffix(b"\r").unwrap_or(line))
        .filter(|line| !line.is_empty() && !line.starts_with(b"#"))
        .filter_map(|line| {
            let rest = line.strip_prefix(b"file://")?;
            let slash = rest.iter().position(|b| *b == b'/')?;
            let (host, path) = rest.split_at(slash);
            (host.is_empty() || host.eq_ignore_ascii_case(b"localhost"))
                .then(|| PathBuf::from(OsString::from_vec(decoded(path))))
        })
        .collect()
}

/// `%XX` escapes decoded; a broken one kept as it is.
fn decoded(s: &[u8]) -> Vec<u8> {
    let hex = |b: u8| (b as char).to_digit(16).map(|d| d as u8);
    let mut out = Vec::with_capacity(s.len());
    let mut i = 0;
    while i < s.len() {
        if s[i] == b'%'
            && let (Some(hi), Some(lo)) = (
                s.get(i + 1).copied().and_then(hex),
                s.get(i + 2).copied().and_then(hex),
            )
        {
            out.push(hi << 4 | lo);
            i += 3;
        } else {
            out.push(s[i]);
            i += 1;
        }
    }
    out
}

#[cfg(test)]
mod tests {
    use super::paths;
    use std::path::PathBuf;

    #[test]
    fn a_uri_list_gives_its_local_files() {
        let list = b"# from a file manager\r\n\
            file:///home/ana/Devis%20v3.pdf\r\n\
            file://localhost/tmp/caf%C3%A9.txt\r\n\
            file://elsewhere.example/share/x.pdf\r\n\
            https://example.com/y.pdf\r\n\
            file:///tmp/100%25\n";
        assert_eq!(
            paths(list),
            [
                PathBuf::from("/home/ana/Devis v3.pdf"),
                PathBuf::from("/tmp/café.txt"),
                PathBuf::from("/tmp/100%"),
            ]
        );
    }
}
