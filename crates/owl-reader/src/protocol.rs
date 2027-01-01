//! The reader's protocol (docs/spec/window-reading.md, section 6), on its
//! standard input and output: frames of a length, a kind and a payload.
//!
//! A frame is its length (`u32`, little-endian, of what follows), its kind
//! (one byte), then its payload. A [`MESSAGE`] frame's payload is a JSON
//! object; a [`WITH_BYTES`] frame's is the JSON object's length (`u32`), the
//! object, then raw bytes whose lengths the object gives: a tile's pixels,
//! a load's body, parts and images. Coordinates are the window's logical
//! pixels on the page (the mail laid out and fitted), its top at 0; a
//! tile's pixels are the device's (`scale` times as many).

use std::io::{self, Read, Write};

use serde::{Deserialize, Serialize};
use tokio::io::{AsyncRead, AsyncReadExt};

/// A frame holding a JSON object.
pub const MESSAGE: u8 = 1;
/// A frame holding a JSON object, then raw bytes.
pub const WITH_BYTES: u8 = 2;

/// No frame is longer: a load's parts and images included.
pub const MAX_FRAME: usize = 256 << 20;

/// A tile's height, in the window's logical pixels.
pub const TILE_HEIGHT: u32 = 512;

/// Text's measure (section 6, "The body's width"): plain mail, the `t`
/// view and text mail are laid out on a page this wide at most, in
/// logical pixels; what is wider in a text mail widens it, up to the
/// body's width. The window's fallback text keeps it too. 840 px of
/// 16 px Literata is about 95 characters a line, the long end of a
/// readable measure (opening.md, section 6.4.1).
pub const MEASURE: u32 = 840;

/// An HTML mail's page at most, in logical pixels: what a designed mail
/// is drawn for (600 to 700 px), with room for its card; a wider body
/// leaves it at this width rather than stretching it (section 6.4.1).
pub const DESIGN: u32 = 800;

/// No print is longer (gmail-misses.md section 4.3): a conversation is a
/// few MB at most.
pub const MAX_PDF: usize = 64 << 20;

/// What the window asks of the reader.
#[derive(Debug, Clone, PartialEq)]
pub enum Request {
    /// Lays a mail out; answered with `laid_out`, or `error`.
    Load(Load),
    /// The tiles covering `y..y + height`.
    Paint { doc: u64, y: f32, height: f32 },
    /// The pointer over the page: a link under it (`hover`), a drag or a
    /// double or triple click selecting (new tiles, then `selection` when
    /// the button is released).
    Pointer {
        doc: u64,
        x: f32,
        y: f32,
        kind: PointerKind,
    },
    /// A link focused from the keyboard: its ring drawn, `hover` with its
    /// box.
    FocusLink { doc: u64, index: usize },
    /// Forgets a mail.
    Drop { doc: u64 },
    /// Find in the open mail (gmail-misses.md, section 3.3): every place
    /// `text` is in the mail's visible text marked, the `current`th
    /// stronger; answered with `found`. Empty text clears the marks. The
    /// same text again only moves the current mark.
    FindIn {
        doc: u64,
        generation: u64,
        text: String,
        current: Option<usize>,
    },
    /// A print (gmail-misses.md section 4.3): our heads and each mail's
    /// body laid out on the paper, in the light theme, made a vector PDF;
    /// answered with `printed`, or `error`.
    Print(Box<Print>),
}

/// What to print: the paper, the first page's top and the mails.
#[derive(Debug, Clone, PartialEq)]
pub struct Print {
    /// The window's number for it, from the mails' run: an error names it.
    pub job: u64,
    pub paper: Paper,
    /// The first page's top: the account's address, the subject, and
    /// how many mails ("3 mails", "mail 2 sur 3"), the window's words.
    pub account: String,
    pub subject: String,
    pub count: String,
    pub mails: Vec<PrintMail>,
}

/// The paper as the print dialog set it up, in points.
#[derive(Debug, Clone, Copy, PartialEq, Serialize, Deserialize)]
pub struct Paper {
    pub width: f32,
    pub height: f32,
    /// Top, right, bottom, left.
    pub margins: [f32; 4],
}

impl Paper {
    /// A4, with GTK's default margins (a quarter of an inch).
    pub const A4: Paper = Paper {
        width: 595.28,
        height: 841.89,
        margins: [18.0; 4],
    };
}

/// One mail of a print: its head, in the window's words, then its body
/// as the reader draws it.
#[derive(Debug, Clone, PartialEq)]
pub struct PrintMail {
    /// The sender's name, its address, the day and time.
    pub from: String,
    pub address: String,
    pub date: String,
    /// The head's other lines, a word and what follows it: "À", "Cc",
    /// the attachments' names.
    pub lines: Vec<(String, String)>,
    pub body: Body,
    pub parts: Vec<(String, Vec<u8>)>,
    /// The remote images the window had for it: those shown.
    pub images: Vec<(String, Vec<u8>)>,
}

/// A mail to lay out.
#[derive(Debug, Clone, PartialEq)]
pub struct Load {
    /// The window's number for it, used by every later request and event.
    pub doc: u64,
    pub body: Body,
    /// The message's own parts a `cid:` URL may name, by Content-ID
    /// (without its angle brackets).
    pub parts: Vec<(String, Vec<u8>)>,
    /// Remote images the user allowed, fetched by the window, by URL as the
    /// mail wrote it. Never sent before the user's gesture.
    pub images: Vec<(String, Vec<u8>)>,
    /// The pane's width, in logical pixels.
    pub width: u32,
    /// Device pixels per logical pixel.
    pub scale: f32,
    pub theme: Theme,
    /// The `t` view of an HTML mail: its text, links numbered and listed.
    pub plain: bool,
    /// The plain view's words after a deceptive link's number, `{domain}`
    /// standing for the domain its text names; the window's catalogue.
    pub text_says: String,
    /// How the quoted history under the mail's own words shows
    /// (smoothness.md, section 6); none where it never folds (a forward,
    /// a page that is not a conversation's).
    pub history: Option<Box<History>>,
}

/// A mail's quoted history: folded to one line unless the user unfolded
/// it, the line's words from the window's catalogue.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct History {
    pub open: bool,
    /// "Historique : 1 message".
    pub one: String,
    /// "Historique : {n} messages".
    pub many: String,
    /// "Historique cité": no attribution line to count.
    pub uncounted: String,
    /// "depuis {name}, {day}".
    pub from_day: String,
    /// "depuis {name}".
    pub from: String,
    /// The line's chevron: the account's colour, sRGB.
    pub accent: [u8; 3],
    /// A search's words, when the mail is the hit it opened on: found in
    /// the history, it unfolds (section 6.3).
    #[serde(default)]
    pub find: Option<Find>,
}

/// A search's words as the index folds them (`owl_store::fold`): whole
/// words, and the words a query's `*` ends.
#[derive(Debug, Clone, Default, PartialEq, Eq, Serialize, Deserialize)]
pub struct Find {
    pub whole: Vec<String>,
    pub prefixes: Vec<String>,
}

/// A mail's body, as the window decoded it.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum Body {
    /// HTML as sent: the reader cleans it.
    Html(String),
    /// Plain text: the reader draws it as HTML it generates.
    Text(String),
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum Theme {
    Light,
    Dark,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum PointerKind {
    Move,
    /// A press of the main button: `clicks` counts the presses in a row
    /// (1, a place; 2, a word; 3 or more, a block), as the desktop's
    /// double-click time and distance count them; `extend`, Shift held:
    /// what is selected grows to here.
    Down {
        clicks: u8,
        extend: bool,
    },
    Up,
    Leave,
}

/// What the reader tells the window.
#[derive(Debug, Clone, PartialEq)]
pub enum Event {
    /// First, once: what confines it.
    Ready {
        isolation: Isolation,
    },
    LaidOut(Box<LaidOut>),
    Tile(Tile),
    /// The link under the pointer or focused, by its index in `links`;
    /// `rect` for a focused one, to scroll it into view.
    Hover {
        doc: u64,
        link: Option<usize>,
        rect: Option<Rect>,
    },
    /// What is selected, when the button is released after a drag, a
    /// double or triple click or a Shift+click; empty when a click
    /// cleared it.
    Selection {
        doc: u64,
        text: String,
    },
    /// A request that failed; `doc` is none when it could not be read.
    Error {
        doc: Option<u64>,
        code: ErrorCode,
    },
    /// What `find_in` found: how many places, the current one's box, and
    /// whether the folded quoted history holds the text too (the window
    /// unfolds it).
    Found {
        doc: u64,
        generation: u64,
        count: usize,
        current: Option<Rect>,
        folded: bool,
    },
    /// A print's PDF.
    Printed {
        job: u64,
        pdf: Vec<u8>,
    },
}

/// What confines the reader (owl-confine, decision 0003): no file but its
/// fonts, no socket, no network.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(tag = "isolation", rename_all = "snake_case")]
pub enum Isolation {
    /// User, network and mount namespaces of its own, an empty root.
    Namespaces,
    /// The namespaces refused (`errno`): Landlock at ABI `abi` holds the
    /// files, a seccomp filter the sockets and the network.
    Landlock { errno: i32, abi: u32 },
    /// Neither holds: it sees what the user sees; no network code and the
    /// cleaning step remain (section 6).
    Refused { errno: i32 },
}

/// A laid-out mail.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct LaidOut {
    pub doc: u64,
    /// The page's size, in logical pixels: wider than the pane when a mail
    /// fitted at 0.6 is still wider (scrolled sideways, CONT-60).
    pub width: f32,
    pub height: f32,
    /// How much a wider mail was scaled down to fit, 0.6 to 1.
    pub zoom: f32,
    /// The remote images left out, by URL as the mail wrote them.
    pub remote: Vec<String>,
    /// Characters the layout hides from the reader (CONT-18), for display
    /// only.
    pub hidden_chars: usize,
    /// Every link the reader sees, in the page's order.
    pub links: Vec<Link>,
    /// The body's AccessKit subtree, its own tree id per mail.
    pub tree: accesskit::TreeUpdate,
    /// The line the quoted history folds to, when the mail has one.
    #[serde(default)]
    pub fold: Option<FoldLine>,
}

/// The line a mail's quoted history folds to. It is a stop after the
/// links: hovered, focused (`FocusLink` with `stop`) and pressed as one.
#[derive(Debug, Clone, Copy, PartialEq, Serialize, Deserialize)]
pub struct FoldLine {
    /// Its number among the links' (`links.len()`).
    pub stop: usize,
    /// The links before it in the page's order: its place for Tab.
    pub after: usize,
    pub open: bool,
    /// Its box, logical pixels.
    pub rect: Rect,
}

/// A link as the reader sees it.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct Link {
    /// Its visible text.
    pub text: String,
    /// Its real target.
    pub target: String,
    /// Its text names a domain other than its target's (CONT-13).
    pub deceptive: bool,
}

/// A tile of the page, `y` its top, `w` by `h` device pixels, RGBA.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Tile {
    pub doc: u64,
    pub y: u32,
    pub w: u32,
    pub h: u32,
    pub rgba: Vec<u8>,
}

#[derive(Debug, Clone, Copy, PartialEq, Serialize, Deserialize)]
pub struct Rect {
    pub x: f32,
    pub y: f32,
    pub w: f32,
    pub h: f32,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum ErrorCode {
    /// A frame that does not parse.
    BadRequest,
    /// A mail the reader does not hold.
    UnknownDoc,
    /// The engine failed on this mail: the window shows its text.
    Render,
    /// A print's PDF would pass [`MAX_PDF`].
    TooLarge,
}

// The JSON heads of frames; bytes follow those that carry `len`s.

#[derive(Serialize, Deserialize)]
#[serde(tag = "type", rename_all = "snake_case")]
enum RequestHead {
    Load {
        doc: u64,
        body: BodyKind,
        body_len: usize,
        parts: Vec<Named>,
        images: Vec<Named>,
        width: u32,
        scale: f32,
        theme: Theme,
        plain: bool,
        text_says: String,
        #[serde(default)]
        history: Option<Box<History>>,
    },
    Paint {
        doc: u64,
        y: f32,
        height: f32,
    },
    Pointer {
        doc: u64,
        x: f32,
        y: f32,
        kind: PointerKind,
    },
    FocusLink {
        doc: u64,
        index: usize,
    },
    Drop {
        doc: u64,
    },
    FindIn {
        doc: u64,
        generation: u64,
        text: String,
        current: Option<usize>,
    },
    Print {
        job: u64,
        paper: Paper,
        account: String,
        subject: String,
        count: String,
        mails: Vec<PrintMailHead>,
    },
}

#[derive(Serialize, Deserialize)]
struct PrintMailHead {
    from: String,
    address: String,
    date: String,
    lines: Vec<(String, String)>,
    body: BodyKind,
    body_len: usize,
    parts: Vec<Named>,
    images: Vec<Named>,
}

#[derive(Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
enum BodyKind {
    Html,
    Text,
}

#[derive(Serialize, Deserialize)]
struct Named {
    name: String,
    len: usize,
}

#[derive(Serialize, Deserialize)]
#[serde(tag = "type", rename_all = "snake_case")]
enum EventHead {
    Ready {
        #[serde(flatten)]
        isolation: Isolation,
    },
    LaidOut(Box<LaidOut>),
    Tile {
        doc: u64,
        y: u32,
        w: u32,
        h: u32,
    },
    Hover {
        doc: u64,
        link: Option<usize>,
        rect: Option<Rect>,
    },
    Selection {
        doc: u64,
        text: String,
    },
    Error {
        doc: Option<u64>,
        code: ErrorCode,
    },
    Found {
        doc: u64,
        generation: u64,
        count: usize,
        current: Option<Rect>,
        folded: bool,
    },
    Printed {
        job: u64,
        len: usize,
    },
}

fn bad(why: &str) -> io::Error {
    io::Error::new(io::ErrorKind::InvalidData, why.to_owned())
}

/// One frame of `head` and the `bytes` after it.
fn frame(head: &impl Serialize, bytes: &[&[u8]]) -> io::Result<Vec<u8>> {
    let json = serde_json::to_vec(head).map_err(io::Error::other)?;
    let raw: usize = bytes.iter().map(|b| b.len()).sum();
    let (kind, payload_len) = if bytes.is_empty() {
        (MESSAGE, json.len())
    } else {
        (WITH_BYTES, 4 + json.len() + raw)
    };
    let len = 1 + payload_len;
    if len > MAX_FRAME {
        return Err(bad("frame too long"));
    }
    let mut out = Vec::with_capacity(4 + len);
    out.extend_from_slice(&(len as u32).to_le_bytes());
    out.push(kind);
    if kind == WITH_BYTES {
        out.extend_from_slice(&(json.len() as u32).to_le_bytes());
    }
    out.extend_from_slice(&json);
    for b in bytes {
        out.extend_from_slice(b);
    }
    Ok(out)
}

/// A frame's JSON head and its raw bytes.
fn split<T: serde::de::DeserializeOwned>(kind: u8, payload: &[u8]) -> io::Result<(T, &[u8])> {
    let (json, raw) = match kind {
        MESSAGE => (payload, &[][..]),
        WITH_BYTES => {
            let len = payload
                .get(..4)
                .map(|b| u32::from_le_bytes([b[0], b[1], b[2], b[3]]) as usize)
                .ok_or_else(|| bad("short frame"))?;
            let json = payload.get(4..4 + len).ok_or_else(|| bad("short frame"))?;
            (json, &payload[4 + len..])
        }
        _ => return Err(bad("unknown frame kind")),
    };
    let head = serde_json::from_slice(json).map_err(|e| bad(&e.to_string()))?;
    Ok((head, raw))
}

/// Takes `len` bytes from the front of `raw`.
fn take<'a>(raw: &mut &'a [u8], len: usize) -> io::Result<&'a [u8]> {
    if raw.len() < len {
        return Err(bad("short frame"));
    }
    let (taken, rest) = raw.split_at(len);
    *raw = rest;
    Ok(taken)
}

fn named(list: &[(String, Vec<u8>)]) -> Vec<Named> {
    list.iter()
        .map(|(name, bytes)| Named {
            name: name.clone(),
            len: bytes.len(),
        })
        .collect()
}

fn body_parts(body: &Body) -> (BodyKind, &str) {
    match body {
        Body::Html(html) => (BodyKind::Html, html),
        Body::Text(text) => (BodyKind::Text, text),
    }
}

/// A body of `kind` from the next `len` bytes of `raw`.
fn body_of(raw: &mut &[u8], kind: BodyKind, len: usize) -> io::Result<Body> {
    let text = std::str::from_utf8(take(raw, len)?)
        .map_err(|_| bad("a body that is not UTF-8"))?
        .to_owned();
    Ok(match kind {
        BodyKind::Html => Body::Html(text),
        BodyKind::Text => Body::Text(text),
    })
}

fn named_bytes(raw: &mut &[u8], list: Vec<Named>) -> io::Result<Vec<(String, Vec<u8>)>> {
    list.into_iter()
        .map(|n| Ok((n.name, take(raw, n.len)?.to_vec())))
        .collect()
}

impl Request {
    pub fn encode(&self) -> io::Result<Vec<u8>> {
        match self {
            Request::Load(load) => {
                let (kind, body) = match &load.body {
                    Body::Html(html) => (BodyKind::Html, html),
                    Body::Text(text) => (BodyKind::Text, text),
                };
                let named = |list: &[(String, Vec<u8>)]| {
                    list.iter()
                        .map(|(name, bytes)| Named {
                            name: name.clone(),
                            len: bytes.len(),
                        })
                        .collect()
                };
                let head = RequestHead::Load {
                    doc: load.doc,
                    body: kind,
                    body_len: body.len(),
                    parts: named(&load.parts),
                    images: named(&load.images),
                    width: load.width,
                    scale: load.scale,
                    theme: load.theme,
                    plain: load.plain,
                    text_says: load.text_says.clone(),
                    history: load.history.clone(),
                };
                let mut bytes: Vec<&[u8]> = vec![body.as_bytes()];
                bytes.extend(load.parts.iter().map(|(_, b)| b.as_slice()));
                bytes.extend(load.images.iter().map(|(_, b)| b.as_slice()));
                frame(&head, &bytes)
            }
            Request::Paint { doc, y, height } => frame(
                &RequestHead::Paint {
                    doc: *doc,
                    y: *y,
                    height: *height,
                },
                &[],
            ),
            Request::Pointer { doc, x, y, kind } => frame(
                &RequestHead::Pointer {
                    doc: *doc,
                    x: *x,
                    y: *y,
                    kind: *kind,
                },
                &[],
            ),
            Request::FocusLink { doc, index } => frame(
                &RequestHead::FocusLink {
                    doc: *doc,
                    index: *index,
                },
                &[],
            ),
            Request::Drop { doc } => frame(&RequestHead::Drop { doc: *doc }, &[]),
            Request::FindIn {
                doc,
                generation,
                text,
                current,
            } => frame(
                &RequestHead::FindIn {
                    doc: *doc,
                    generation: *generation,
                    text: text.clone(),
                    current: *current,
                },
                &[],
            ),
            Request::Print(print) => {
                let mails = print
                    .mails
                    .iter()
                    .map(|m| {
                        let (kind, body) = body_parts(&m.body);
                        PrintMailHead {
                            from: m.from.clone(),
                            address: m.address.clone(),
                            date: m.date.clone(),
                            lines: m.lines.clone(),
                            body: kind,
                            body_len: body.len(),
                            parts: named(&m.parts),
                            images: named(&m.images),
                        }
                    })
                    .collect();
                let head = RequestHead::Print {
                    job: print.job,
                    paper: print.paper,
                    account: print.account.clone(),
                    subject: print.subject.clone(),
                    count: print.count.clone(),
                    mails,
                };
                let mut bytes: Vec<&[u8]> = Vec::new();
                for m in &print.mails {
                    bytes.push(body_parts(&m.body).1.as_bytes());
                    bytes.extend(m.parts.iter().map(|(_, b)| b.as_slice()));
                    bytes.extend(m.images.iter().map(|(_, b)| b.as_slice()));
                }
                frame(&head, &bytes)
            }
        }
    }

    pub fn decode(kind: u8, payload: &[u8]) -> io::Result<Request> {
        let (head, mut raw) = split::<RequestHead>(kind, payload)?;
        Ok(match head {
            RequestHead::Load {
                doc,
                body,
                body_len,
                parts,
                images,
                width,
                scale,
                theme,
                plain,
                text_says,
                history,
            } => {
                let text = std::str::from_utf8(take(&mut raw, body_len)?)
                    .map_err(|_| bad("a body that is not UTF-8"))?
                    .to_owned();
                let body = match body {
                    BodyKind::Html => Body::Html(text),
                    BodyKind::Text => Body::Text(text),
                };
                let mut named = |list: Vec<Named>| -> io::Result<Vec<(String, Vec<u8>)>> {
                    list.into_iter()
                        .map(|n| Ok((n.name, take(&mut raw, n.len)?.to_vec())))
                        .collect()
                };
                let parts = named(parts)?;
                let images = named(images)?;
                if !(0.5..=8.0).contains(&scale) || !(1..=10_000).contains(&width) {
                    return Err(bad("a width or a scale out of range"));
                }
                Request::Load(Load {
                    doc,
                    body,
                    parts,
                    images,
                    width,
                    scale,
                    theme,
                    plain,
                    text_says,
                    history,
                })
            }
            RequestHead::Paint { doc, y, height } => Request::Paint { doc, y, height },
            RequestHead::Pointer { doc, x, y, kind } => Request::Pointer { doc, x, y, kind },
            RequestHead::FocusLink { doc, index } => Request::FocusLink { doc, index },
            RequestHead::Drop { doc } => Request::Drop { doc },
            RequestHead::FindIn {
                doc,
                generation,
                text,
                current,
            } => Request::FindIn {
                doc,
                generation,
                text,
                current,
            },
            RequestHead::Print {
                job,
                paper,
                account,
                subject,
                count,
                mails,
            } => {
                let sane = |v: f32| v.is_finite() && (0.0..=10_000.0).contains(&v);
                if !(sane(paper.width)
                    && sane(paper.height)
                    && paper.margins.iter().all(|m| sane(*m)))
                {
                    return Err(bad("a paper out of range"));
                }
                let mails = mails
                    .into_iter()
                    .map(|m| {
                        Ok(PrintMail {
                            body: body_of(&mut raw, m.body, m.body_len)?,
                            parts: named_bytes(&mut raw, m.parts)?,
                            images: named_bytes(&mut raw, m.images)?,
                            from: m.from,
                            address: m.address,
                            date: m.date,
                            lines: m.lines,
                        })
                    })
                    .collect::<io::Result<Vec<_>>>()?;
                Request::Print(Box::new(Print {
                    job,
                    paper,
                    account,
                    subject,
                    count,
                    mails,
                }))
            }
        })
    }
}

impl Event {
    pub fn encode(&self) -> io::Result<Vec<u8>> {
        match self {
            Event::Ready { isolation } => frame(
                &EventHead::Ready {
                    isolation: *isolation,
                },
                &[],
            ),
            Event::LaidOut(laid_out) => frame(&EventHead::LaidOut(laid_out.clone()), &[]),
            Event::Tile(tile) => frame(
                &EventHead::Tile {
                    doc: tile.doc,
                    y: tile.y,
                    w: tile.w,
                    h: tile.h,
                },
                &[&tile.rgba],
            ),
            Event::Hover { doc, link, rect } => frame(
                &EventHead::Hover {
                    doc: *doc,
                    link: *link,
                    rect: *rect,
                },
                &[],
            ),
            Event::Selection { doc, text } => frame(
                &EventHead::Selection {
                    doc: *doc,
                    text: text.clone(),
                },
                &[],
            ),
            Event::Error { doc, code } => frame(
                &EventHead::Error {
                    doc: *doc,
                    code: *code,
                },
                &[],
            ),
            Event::Found {
                doc,
                generation,
                count,
                current,
                folded,
            } => frame(
                &EventHead::Found {
                    doc: *doc,
                    generation: *generation,
                    count: *count,
                    current: *current,
                    folded: *folded,
                },
                &[],
            ),
            Event::Printed { job, pdf } => frame(
                &EventHead::Printed {
                    job: *job,
                    len: pdf.len(),
                },
                &[pdf],
            ),
        }
    }

    pub fn decode(kind: u8, payload: &[u8]) -> io::Result<Event> {
        let (head, raw) = split::<EventHead>(kind, payload)?;
        Ok(match head {
            EventHead::Ready { isolation } => Event::Ready { isolation },
            EventHead::LaidOut(laid_out) => Event::LaidOut(laid_out),
            EventHead::Tile { doc, y, w, h } => {
                if raw.len() as u64 != u64::from(w) * u64::from(h) * 4 {
                    return Err(bad("a tile's pixels do not match its size"));
                }
                Event::Tile(Tile {
                    doc,
                    y,
                    w,
                    h,
                    rgba: raw.to_vec(),
                })
            }
            EventHead::Hover { doc, link, rect } => Event::Hover { doc, link, rect },
            EventHead::Selection { doc, text } => Event::Selection { doc, text },
            EventHead::Error { doc, code } => Event::Error { doc, code },
            EventHead::Found {
                doc,
                generation,
                count,
                current,
                folded,
            } => Event::Found {
                doc,
                generation,
                count,
                current,
                folded,
            },
            EventHead::Printed { job, len } => {
                if raw.len() != len {
                    return Err(bad("a PDF that does not match its length"));
                }
                Event::Printed {
                    job,
                    pdf: raw.to_vec(),
                }
            }
        })
    }
}

/// The next frame's kind and payload; none at the end of the stream.
pub fn read_frame(input: &mut impl Read) -> io::Result<Option<(u8, Vec<u8>)>> {
    let mut len = [0u8; 4];
    match input.read_exact(&mut len) {
        Ok(()) => {}
        Err(e) if e.kind() == io::ErrorKind::UnexpectedEof => return Ok(None),
        Err(e) => return Err(e),
    }
    let len = checked_len(len)?;
    let mut kind = [0u8; 1];
    input.read_exact(&mut kind)?;
    let mut payload = vec![0u8; len - 1];
    input.read_exact(&mut payload)?;
    Ok(Some((kind[0], payload)))
}

/// The same, read without blocking a thread.
pub async fn read_frame_async(
    input: &mut (impl AsyncRead + Unpin),
) -> io::Result<Option<(u8, Vec<u8>)>> {
    let mut len = [0u8; 4];
    match input.read_exact(&mut len).await {
        Ok(_) => {}
        Err(e) if e.kind() == io::ErrorKind::UnexpectedEof => return Ok(None),
        Err(e) => return Err(e),
    }
    let len = checked_len(len)?;
    let mut kind = [0u8; 1];
    input.read_exact(&mut kind).await?;
    let mut payload = vec![0u8; len - 1];
    input.read_exact(&mut payload).await?;
    Ok(Some((kind[0], payload)))
}

fn checked_len(len: [u8; 4]) -> io::Result<usize> {
    let len = u32::from_le_bytes(len) as usize;
    if len == 0 || len > MAX_FRAME {
        return Err(bad("a frame's length out of range"));
    }
    Ok(len)
}

/// Writes one encoded frame.
pub fn write_frame(output: &mut impl Write, frame: &[u8]) -> io::Result<()> {
    output.write_all(frame)
}

#[cfg(test)]
mod tests {
    use super::*;

    fn round_trip_request(request: Request) {
        let bytes = request.encode().unwrap();
        let (kind, payload) = read_frame(&mut bytes.as_slice()).unwrap().unwrap();
        assert_eq!(Request::decode(kind, &payload).unwrap(), request);
    }

    #[test]
    fn requests_and_events_survive_their_frames() {
        round_trip_request(Request::Load(Load {
            doc: 7,
            body: Body::Html("<p>Lunch at noon?</p>".into()),
            parts: vec![("logo@x".into(), vec![1, 2, 3])],
            images: vec![("https://x.example/a.png".into(), vec![9; 10])],
            width: 656,
            scale: 2.0,
            theme: Theme::Dark,
            plain: true,
            text_says: "le texte dit {domain}".into(),
            history: None,
        }));
        round_trip_request(Request::Pointer {
            doc: 7,
            x: 1.5,
            y: 2.0,
            kind: PointerKind::Down {
                clicks: 2,
                extend: true,
            },
        });
        round_trip_request(Request::Drop { doc: 7 });
        round_trip_request(Request::FindIn {
            doc: 7,
            generation: 3,
            text: "délai".into(),
            current: Some(2),
        });
        let found = Event::Found {
            doc: 7,
            generation: 3,
            count: 4,
            current: Some(Rect {
                x: 1.0,
                y: 2.0,
                w: 3.0,
                h: 4.0,
            }),
            folded: true,
        };
        let bytes = found.encode().unwrap();
        let (kind, payload) = read_frame(&mut bytes.as_slice()).unwrap().unwrap();
        assert_eq!(Event::decode(kind, &payload).unwrap(), found);
        let tile = Event::Tile(Tile {
            doc: 7,
            y: 512,
            w: 2,
            h: 1,
            rgba: vec![1, 2, 3, 4, 5, 6, 7, 8],
        });
        let bytes = tile.encode().unwrap();
        let (kind, payload) = read_frame(&mut bytes.as_slice()).unwrap().unwrap();
        assert_eq!(Event::decode(kind, &payload).unwrap(), tile);
        let ready = Event::Ready {
            isolation: Isolation::Refused { errno: 1 },
        };
        let bytes = ready.encode().unwrap();
        let (kind, payload) = read_frame(&mut bytes.as_slice()).unwrap().unwrap();
        assert_eq!(Event::decode(kind, &payload).unwrap(), ready);
    }

    #[test]
    fn a_short_or_lying_frame_is_refused() {
        let bytes = Request::Load(Load {
            doc: 1,
            body: Body::Text("abc".into()),
            parts: vec![("p".into(), vec![0; 100])],
            images: vec![],
            width: 600,
            scale: 1.0,
            theme: Theme::Light,
            plain: false,
            text_says: String::new(),
            history: None,
        })
        .encode()
        .unwrap();
        // The frame's own length cut: the stream ends inside it.
        assert!(read_frame(&mut &bytes[..bytes.len() - 10]).is_err());
        // A tile whose pixels are fewer than its size says.
        let mut tile = Event::Tile(Tile {
            doc: 1,
            y: 0,
            w: 2,
            h: 2,
            rgba: vec![0; 16],
        })
        .encode()
        .unwrap();
        tile.truncate(tile.len() - 4);
        let len = (tile.len() - 4) as u32;
        tile[..4].copy_from_slice(&len.to_le_bytes());
        let (kind, payload) = read_frame(&mut tile.as_slice()).unwrap().unwrap();
        assert!(Event::decode(kind, &payload).is_err());
        assert!(read_frame(&mut [0u8, 0, 0, 0].as_slice()).is_err());
    }
}
