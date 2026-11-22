//! A reader as the window runs it, driven from a test: requests sent,
//! events gathered up to a barrier.

use std::path::PathBuf;
use std::time::Duration;

use accesskit::{Node, Role, TreeUpdate};
use owl_reader::{Body, ErrorCode, Event, LaidOut, Load, Reader, Request, Theme, Tile};

/// A mail no request names: painting it answers `unknown_doc`, which ends
/// a request's events.
const BARRIER: u64 = u64::MAX;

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
