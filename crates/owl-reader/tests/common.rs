//! A reader as the window runs it, driven from a test: requests sent,
//! events gathered up to a barrier.

use std::path::PathBuf;
use std::time::Duration;

use accesskit::{Node, Role, TreeUpdate};
use owl_reader::{Body, ErrorCode, Event, LaidOut, Load, Reader, Request, Theme, Tile};

/// A mail no request names: painting it answers `unknown_doc`, which ends
/// a request's events.
const BARRIER: u64 = u64::MAX;

/// A single press, Shift up.
pub const DOWN: owl_reader::PointerKind = owl_reader::PointerKind::Down {
    clicks: 1,
    extend: false,
};

pub fn fixture(name: &str) -> String {
    let path = PathBuf::from(env!("CARGO_MANIFEST_DIR"))
        .join("tests/fixtures")
        .join(name);
    std::fs::read_to_string(&path).unwrap_or_else(|e| panic!("{}: {e}", path.display()))
}

/// The HTML body of one of the bench's secretary mails.
pub fn secretary_body(name: &str) -> String {
    let path = PathBuf::from(env!("CARGO_MANIFEST_DIR"))
        .join("../owl-bench/fixtures/secretary")
        .join(name);
    let raw = std::fs::read_to_string(&path).unwrap_or_else(|e| panic!("{}: {e}", path.display()));
    let (_, body) = raw.split_once("\r\n\r\n").expect("a head and a body");
    body.to_owned()
}

pub fn html(doc: u64, html: &str) -> Load {
    Load {
        doc,
        body: Body::Html(html.to_owned()),
        parts: Vec::new(),
        images: Vec::new(),
        width: 656,
        scale: 1.0,
        theme: Theme::Light,
        plain: false,
        text_says: "le texte dit {domain}".to_owned(),
        history: None,
    }
}

pub struct Session {
    pub runtime: tokio::runtime::Runtime,
    pub reader: Reader,
}

impl Session {
    pub fn start() -> Session {
        let runtime = tokio::runtime::Builder::new_current_thread()
            .enable_all()
            .build()
            .unwrap();
        let program = owl_bench::ours(owl_reader::PROGRAM);
        let reader = runtime
            .block_on(Reader::start(&program))
            .unwrap_or_else(|e| panic!("the reader did not start: {e}"));
        Session { runtime, reader }
    }

    pub fn next(&mut self) -> Event {
        let reader = &mut self.reader;
        self.runtime
            .block_on(async { tokio::time::timeout(Duration::from_secs(20), reader.next()).await })
            .expect("the reader answered in time")
            .expect("the reader is running")
    }

    /// Sends `request`, and returns every event up to the barrier's.
    pub fn ask(&mut self, request: Request) -> Vec<Event> {
        let reader = &mut self.reader;
        self.runtime.block_on(async {
            reader.send(&request).await.unwrap();
            reader
                .send(&Request::Paint {
                    doc: BARRIER,
                    y: 0.0,
                    height: 1.0,
                })
                .await
                .unwrap();
        });
        let mut events = Vec::new();
        loop {
            match self.next() {
                Event::Error {
                    doc: Some(BARRIER),
                    code: ErrorCode::UnknownDoc,
                } => return events,
                event => events.push(event),
            }
        }
    }

    pub fn load(&mut self, load: Load) -> LaidOut {
        let events = self.ask(Request::Load(load));
        match events.as_slice() {
            [Event::LaidOut(laid_out)] => (**laid_out).clone(),
            other => panic!("not laid out: {other:?}"),
        }
    }

    /// Every tile of a laid-out mail.
    pub fn paint_all(&mut self, laid_out: &LaidOut) -> Vec<Tile> {
        self.ask(Request::Paint {
            doc: laid_out.doc,
            y: 0.0,
            height: laid_out.height,
        })
        .into_iter()
        .map(|e| match e {
            Event::Tile(tile) => tile,
            other => panic!("not a tile: {other:?}"),
        })
        .collect()
    }
}

/// A page's tiles as one picture, at a scale of 1: its pixels by their
/// logical place.
pub struct Picture {
    pub w: u32,
    pub h: u32,
    rgb: Vec<[u8; 3]>,
}

impl Picture {
    pub fn of(tiles: &[Tile]) -> Picture {
        let w = tiles.first().map_or(0, |t| t.w);
        let mut rgb = Vec::new();
        for tile in tiles {
            assert_eq!((tile.w, tile.y as usize), (w, rgb.len() / w as usize));
            rgb.extend(
                tile.rgba
                    .as_chunks::<4>()
                    .0
                    .iter()
                    .map(|p| [p[0], p[1], p[2]]),
            );
        }
        let h = (rgb.len() / w.max(1) as usize) as u32;
        Picture { w, h, rgb }
    }

    pub fn at(&self, x: u32, y: u32) -> [u8; 3] {
        self.rgb[(y * self.w + x) as usize]
    }

    /// The pixels of a box (logical pixels, clipped to the picture).
    pub fn inside(&self, b: &accesskit::Rect) -> Vec<[u8; 3]> {
        let (x0, y0) = (b.x0.max(0.0).ceil() as u32, b.y0.max(0.0).ceil() as u32);
        let x1 = (b.x1.floor() as u32).min(self.w);
        let y1 = (b.y1.floor() as u32).min(self.h);
        (y0..y1)
            .flat_map(|y| (x0..x1).map(move |x| (x, y)))
            .map(|(x, y)| self.at(x, y))
            .collect()
    }

    /// The colour most of a box's pixels have, `except` (the background)
    /// left out: a big glyph's ink.
    pub fn ink(&self, b: &accesskit::Rect, except: [u8; 3]) -> [u8; 3] {
        let mut counts = std::collections::HashMap::<[u8; 3], usize>::new();
        for p in self.inside(b) {
            if p != except {
                *counts.entry(p).or_default() += 1;
            }
        }
        counts
            .into_iter()
            .max_by_key(|(_, n)| *n)
            .map(|(p, _)| p)
            .expect("ink in the box")
    }
}

/// The box of the first node with `role` whose label or value starts
/// with `text`.
pub fn box_of(tree: &TreeUpdate, role: Role, text: &str) -> accesskit::Rect {
    nodes(tree, role)
        .into_iter()
        .find(|n| {
            text.is_empty()
                || n.label().is_some_and(|l| l.starts_with(text))
                || n.value().is_some_and(|v| v.starts_with(text))
        })
        .and_then(|n| n.bounds())
        .unwrap_or_else(|| panic!("no {role:?} {text:?}"))
}

/// The tree's nodes with `role`.
pub fn nodes(tree: &TreeUpdate, role: Role) -> Vec<&Node> {
    tree.nodes
        .iter()
        .map(|(_, n)| n)
        .filter(|n| n.role() == role)
        .collect()
}

/// The text a person sees, from the tree: its text runs in order.
pub fn seen_text(tree: &TreeUpdate) -> String {
    nodes(tree, Role::TextRun)
        .iter()
        .filter_map(|n| n.value())
        .collect::<Vec<_>>()
        .join(" ")
}
