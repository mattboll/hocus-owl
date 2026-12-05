//! A signature drawn by the reader beside the mails (richer-writing.md
//! sections 2.5 and 2.6): the writing settings' preview and the
//! composer's block, laid out by the same process, with the same rules,
//! as a recipient's mail is, so that what is seen is what is sent. Each
//! place holds one document; asking again with something else drops it.

use std::collections::{BTreeMap, HashMap};

use iced::widget::{column, image};
use iced::{Element, Length};
use owl_reader::{Body, Event, Load, Request, Theme};

use super::page::Tile;
use super::{Process, Reader};

/// Where a signature is drawn.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub enum Where {
    /// The writing settings' preview.
    Settings,
    /// The composer's block.
    Composer,
}

/// What to draw: cleaned HTML, its `cid:` images by Content-ID.
#[derive(Debug, Clone)]
pub struct Aside {
    pub html: String,
    pub parts: Vec<(String, Vec<u8>)>,
    /// Changes when the HTML or its images do: drawn again then only.
    pub stamp: u64,
    pub theme: Theme,
    /// Logical pixels.
    pub width: f32,
}

impl Aside {
    fn same(&self, other: &Aside) -> bool {
        self.stamp == other.stamp
            && self.theme == other.theme
            && (self.width - other.width).abs() < 1.0
    }
}

struct Drawn {
    asked: Aside,
    /// The reader's document; `None` until a reader is there.
    doc: Option<u64>,
    height: Option<f32>,
    tiles: BTreeMap<u32, Tile>,
}

/// The signatures drawn, for the views.
#[derive(Default)]
pub struct Asides {
    drawn: HashMap<Where, Drawn>,
    scale: f32,
}

impl Asides {
    /// Whether `at` is drawn, its tiles all there.
    pub fn ready(&self, at: Where) -> bool {
        self.drawn
            .get(&at)
            .is_some_and(|d| d.height.is_some() && !d.tiles.is_empty())
    }

    /// The signature drawn at `at`, its tiles one under the other; `None`
    /// while the reader lays it out (or has none to lay out).
    pub fn view<'a, M: 'a>(&'a self, at: Where) -> Option<Element<'a, M>> {
        let drawn = self.drawn.get(&at)?;
        let height = drawn.height?;
        if drawn.tiles.is_empty() {
            return None;
        }
        let scale = if self.scale > 0.0 { self.scale } else { 1.0 };
        let mut c = column![];
        let mut left = height;
        for tile in drawn.tiles.values() {
            let h = (tile.h as f32 / scale).min(left);
            if h <= 0.0 {
                break;
            }
            left -= h;
            c = c.push(
                image(tile.handle.clone())
                    .width(Length::Fixed(tile.w as f32 / scale))
                    .height(Length::Fixed(tile.h as f32 / scale)),
            );
        }
        Some(
            iced::widget::container(c)
                .height(Length::Fixed(height))
                .clip(true)
                .into(),
        )
    }
}

impl Reader {
    /// The signatures drawn, for the views.
    pub fn asides(&self) -> &Asides {
        &self.asides
    }

    /// The width a mail's body takes in the pane.
    pub fn body_width(&self) -> f32 {
        self.width
    }

    /// Draws `wanted` at `at`, unless it is drawn already; `None` forgets
    /// what was there.
    pub fn draw_aside(&mut self, at: Where, wanted: Option<Aside>) {
        self.asides.scale = self.scale;
        let Some(wanted) = wanted else {
            if let Some(Drawn { doc: Some(doc), .. }) = self.asides.drawn.remove(&at) {
                self.send(Request::Drop { doc });
            }
            return;
        };
        if let Some(drawn) = self.asides.drawn.get(&at)
            && drawn.asked.same(&wanted)
        {
            return;
        }
        let old = self.asides.drawn.insert(
            at,
            Drawn {
                asked: wanted,
                doc: None,
                height: None,
                tiles: BTreeMap::new(),
            },
        );
        if let Some(Drawn { doc: Some(doc), .. }) = old {
            self.send(Request::Drop { doc });
        }
        self.load_aside(at);
    }

    fn load_aside(&mut self, at: Where) {
        if !matches!(self.process, Process::Ready { .. }) {
            return;
        }
        let doc = self.next_doc;
        let Some(drawn) = self.asides.drawn.get_mut(&at) else {
            return;
        };
        self.next_doc += 1;
        drawn.doc = Some(doc);
        drawn.height = None;
        drawn.tiles.clear();
        let load = Load {
            doc,
            body: Body::Html(drawn.asked.html.clone()),
            parts: drawn.asked.parts.clone(),
            images: Vec::new(),
            width: drawn.asked.width.round().max(1.0) as u32,
            scale: self.scale,
            theme: drawn.asked.theme,
            plain: false,
            text_says: String::new(),
            history: None,
        };
        self.send(Request::Load(load));
    }

    /// A reader started: what waited for it is laid out.
    pub(super) fn asides_ready(&mut self) {
        let waiting: Vec<Where> = self.asides.drawn.keys().copied().collect();
        for at in waiting {
            self.load_aside(at);
        }
    }

    /// The reader died: what it drew is gone.
    pub(super) fn asides_gone(&mut self) {
        for drawn in self.asides.drawn.values_mut() {
            drawn.doc = None;
            drawn.height = None;
            drawn.tiles.clear();
        }
    }

    /// The reader's event, given back unless it is about a signature.
    pub(super) fn aside_event(&mut self, event: Event) -> Option<Event> {
        let doc = match &event {
            Event::LaidOut(laid) => laid.doc,
            Event::Tile(tile) => tile.doc,
            _ => return Some(event),
        };
        let Some(drawn) = self.asides.drawn.values_mut().find(|d| d.doc == Some(doc)) else {
            return Some(event);
        };
        match event {
            Event::LaidOut(laid) => {
                drawn.height = Some(laid.height);
                self.send(Request::Paint {
                    doc,
                    y: 0.0,
                    height: laid.height,
                });
            }
            Event::Tile(tile) => {
                let handle = iced::advanced::image::Handle::from_rgba(tile.w, tile.h, tile.rgba);
                drawn.tiles.insert(
                    tile.y,
                    Tile {
                        handle,
                        w: tile.w,
                        h: tile.h,
                    },
                );
            }
            _ => {}
        }
        None
    }
}
