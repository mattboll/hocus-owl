//! CONT-06: opening a mail fetches nothing. Every known vector points at a
//! listener of the test's; the reader draws the mail raw, painted, hovered,
//! dragged, its links focused, in both themes and as text: the listener
//! sees no connection, the reader holds no socket, and its network
//! namespace is not the test's whenever it says it has one.

use std::net::TcpListener;
use std::time::Duration;

use owl_reader::{Isolation, PointerKind, Request, Theme};

use crate::common::{Session, fixture, html};

fn namespace(pid: &str) -> String {
    std::fs::read_link(format!("/proc/{pid}/ns/net"))
        .unwrap_or_else(|e| panic!("the network namespace of {pid}: {e}"))
        .to_string_lossy()
        .into_owned()
}

/// The reader's open files that are sockets.
fn sockets(pid: u32) -> Vec<String> {
    std::fs::read_dir(format!("/proc/{pid}/fd"))
        .unwrap_or_else(|e| panic!("the reader's files: {e}"))
        .filter_map(|entry| std::fs::read_link(entry.ok()?.path()).ok())
        .map(|target| target.to_string_lossy().into_owned())
        .filter(|target| target.starts_with("socket:"))
        .collect()
}

#[test]
fn the_remote_vectors_fetch_nothing() {
    let listener = TcpListener::bind("127.0.0.1:0").unwrap();
    listener.set_nonblocking(true).unwrap();
    let port = listener.local_addr().unwrap().port();
    let mail = fixture("remote-vectors.html").replace("PORT", &port.to_string());

    let mut session = Session::start();
    let pid = session.reader.id().expect("the reader runs");
    if session.reader.isolation() == Isolation::Namespaces {
        assert_ne!(namespace(&pid.to_string()), namespace("self"));
    }

    let laid_out = session.load(html(1, &mail));
    assert!(
        laid_out
            .remote
            .iter()
            .any(|url| url.ends_with("/img-src.png")),
        "{:?}",
        laid_out.remote
    );
    session.paint_all(&laid_out);
    // Hover everywhere, then a drag, then each link focused.
    for y in (0..laid_out.height as u32).step_by(12) {
        for x in (0..laid_out.width as u32).step_by(40) {
            session.ask(Request::Pointer {
                doc: 1,
                x: x as f32,
                y: y as f32,
                kind: PointerKind::Move,
            });
        }
    }
    for (x, y, kind) in [
        (20.0, 20.0, PointerKind::Down),
        (300.0, 200.0, PointerKind::Move),
        (300.0, 200.0, PointerKind::Up),
    ] {
        session.ask(Request::Pointer { doc: 1, x, y, kind });
    }
    for index in 0..laid_out.links.len() {
        session.ask(Request::FocusLink { doc: 1, index });
    }
    // The theme switched, the text view, a narrower pane.
    let mut dark = html(1, &mail);
    dark.theme = Theme::Dark;
    let laid_out = session.load(dark);
    session.paint_all(&laid_out);
    let mut text = html(1, &mail);
    text.plain = true;
    let laid_out = session.load(text);
    session.paint_all(&laid_out);
    let mut narrow = html(1, &mail);
    narrow.width = 320;
    let laid_out = session.load(narrow);
    session.paint_all(&laid_out);

    assert_eq!(sockets(pid), Vec::<String>::new());
    std::thread::sleep(Duration::from_millis(200));
    match listener.accept() {
        Err(e) if e.kind() == std::io::ErrorKind::WouldBlock => {}
        Ok((_, from)) => panic!("the reader connected to the listener, from {from}"),
        Err(e) => panic!("the listener: {e}"),
    }
    // Still answering: none of it broke the reader.
    assert!(matches!(
        session.ask(Request::Drop { doc: 1 }).as_slice(),
        []
    ));
}
