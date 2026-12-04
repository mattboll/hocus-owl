//! One mail in Blitz: laid out at the pane's width (a wider one scaled to
//! fit, down to 0.6, then wider than the pane), painted in tiles, hit and
//! selected under the pointer.
//!
//! Spike 5's `blitz.rs` and reader, reread and ported: the provider that
//! answers `data:` alone, and every refused fetch at once with nothing (an
//! unanswered stylesheet stalls layout); a base URL that leads nowhere (a
//! relative URL without one panics Blitz); hit testing up to the `<a>`;
//! Blitz's text selection. New: tiles, fitting, the focus ring.

use std::collections::{BTreeSet, HashMap};
use std::sync::Arc;

use anyrender::{AntiAliasing, PaintScene as _, render_to_buffer};
use anyrender_vello_cpu::VelloCpuImageRenderer;
use base64::Engine as _;
use blitz_dom::{BaseDocument, CopyStyleGetters as _, DocumentConfig, FontContext, Point};
use blitz_html::HtmlDocument;
use blitz_paint::paint_scene;
use blitz_traits::net::{Bytes, NetHandler, NetProvider, Request};
use blitz_traits::node_id::NodeId;
use blitz_traits::shell::{ColorScheme, Viewport};
use peniko::kurbo::{Affine, Rect, Stroke};
use peniko::{Color, Fill};

use super::inspect::{Inspection, Numbering, inspect};
use crate::protocol::{self, DESIGN, MEASURE, TILE_HEIGHT, Theme};

/// Where relative URLs resolve: nowhere our provider answers.
const BASE_URL: &str = "hocus-owl-reader://mail/";
/// The fit's floor (CONT-60).
const MIN_ZOOM: f32 = 0.6;
/// The widest page, in CSS pixels: wider content is clipped.
const MAX_CSS_WIDTH: f32 = 4000.0;
/// The viewport's height, in CSS pixels, for `vh` units.
const VIEW_HEIGHT: f32 = 900.0;
/// A press and release this close is a click, not a drag.
const DRAG_SLOP: f32 = 3.0;

/// Blitz's resources: `data:` URLs (the cleaning step's), nothing else.
#[derive(Default)]
struct LocalOnly;

fn decode_data_url(url: &str) -> Option<Vec<u8>> {
    let (meta, data) = url.strip_prefix("data:")?.split_once(',')?;
    if meta.ends_with(";base64") {
        base64::engine::general_purpose::STANDARD
            .decode(data.trim())
            .ok()
    } else {
        Some(data.as_bytes().to_vec())
    }
}

impl NetProvider for LocalOnly {
    fn fetch(&self, _doc_id: usize, request: Request, handler: Box<dyn NetHandler>) {
        let url = request.url.to_string();
        let bytes = if request.url.scheme() == "data" {
            decode_data_url(&url).unwrap_or_default()
        } else {
            Vec::new()
        };
        // Answered at once either way: a refused fetch left unanswered
        // keeps a stylesheet pending, and the page is never laid out.
        handler.bytes(url, Bytes::from(bytes));
    }
}

/// The pointer's state over a mail.
#[derive(Clone, Copy, PartialEq)]
enum Pointer {
    Up,
    Pressed { x: f32, y: f32 },
    Dragging { x: f32, y: f32 },
}

pub struct Doc {
    id: u64,
    html: HtmlDocument,
    scale: f32,
    zoom: f32,
    /// The page's size, in the window's logical pixels.
    width: f32,
    height: f32,
    background: Color,
    link_of: HashMap<NodeId, usize>,
    anchors: Vec<Vec<NodeId>>,
    focus: Option<usize>,
    hover: Option<usize>,
    pointer: Pointer,
    /// The selection's vertical extent, logical pixels.
    selected: Option<(f32, f32)>,
    /// The boxes holding visible text and their border boxes, CSS pixels.
    text_boxes: Vec<(NodeId, Rect)>,
    /// The tiles the window was sent, by index.
    sent: BTreeSet<u32>,
}

fn scheme(theme: Theme) -> ColorScheme {
    match theme {
        Theme::Light => ColorScheme::Light,
        Theme::Dark => ColorScheme::Dark,
    }
}

fn viewport(css_width: f32, dpr: f32, theme: Theme) -> Viewport {
    Viewport::new(
        (css_width * dpr).round().max(1.0) as u32,
        (VIEW_HEIGHT * dpr).round() as u32,
        dpr,
        scheme(theme),
    )
}

/// Styles, then lays out, until nothing changes (images decoded from
/// `data:` URLs lay out again).
fn settle(doc: &mut BaseDocument) {
    for _ in 0..4 {
        doc.resolve(0.0);
        if !doc.has_changes() {
            break;
        }
    }
}

/// How far right the content reaches, in CSS pixels: what the card would
/// clip. A box that clips its own content caps it.
fn extent(doc: &BaseDocument, id: NodeId, cap: f64) -> f64 {
    let Some(node) = doc.get_node(id) else {
        return 0.0;
    };
    let mut right: f64 = 0.0;
    let mut cap = cap;
    if node.is_element()
        && let Some(r) = doc.get_client_bounding_rect(id)
    {
        right = (r.x + r.width).min(cap);
        let clips = node.primary_styles().is_some_and(|s| {
            !matches!(
                s.clone_overflow_x(),
                style::computed_values::overflow_x::T::Visible
            )
        });
        if clips {
            cap = cap.min(r.x + r.width);
        }
    }
    for child in node.children.iter() {
        right = right.max(extent(doc, *child, cap));
    }
    right
}

/// Where pages are laid out.
pub struct Pane<'a> {
    pub fonts: &'a FontContext,
    /// Logical pixels.
    pub width: u32,
    pub scale: f32,
}

/// Whose page it is, and how wide.
#[derive(Clone, Copy, PartialEq, Eq)]
pub enum Source {
    /// A mail on its card (designed, or with dark styles): at the body's
    /// width, a wider one scaled to fit; its links are those seen.
    Mail,
    /// A text mail: at text's measure, widened by what is wider in it up
    /// to the body's width, then as a mail on its card.
    TextMail,
    /// One we generated: at text's measure, which it wraps to; its links
    /// are marked.
    Generated,
}

/// Room right of a text mail's content: its page's margin
/// (`clean::page`'s, plain mail's).
const TEXT_MARGIN: f32 = 20.0;

impl Doc {
    /// Lays `page` out in `pane`, its colour scheme `theme`, on
    /// `background`.
    pub fn new(
        id: u64,
        page: &str,
        source: Source,
        pane: &Pane,
        theme: Theme,
        background: Color,
    ) -> (Doc, Inspection) {
        let (scale, width) = (pane.scale, pane.width as f32);
        // A designed mail keeps its page whatever the body's width.
        let width = match source {
            Source::Mail => width.min(DESIGN as f32),
            Source::TextMail | Source::Generated => width,
        };
        let mut css_width = match source {
            Source::Mail => width,
            Source::TextMail | Source::Generated => width.min(MEASURE as f32),
        };
        let mut html = HtmlDocument::from_html(
            page,
            DocumentConfig {
                base_url: Some(BASE_URL.to_owned()),
                net_provider: Some(Arc::new(LocalOnly)),
                viewport: Some(viewport(css_width, scale, theme)),
                font_ctx: Some(pane.fonts.clone()),
                ..Default::default()
            },
        );
        settle(&mut html);

        let mut zoom = 1.0;
        let card = html.query_selector(".hm").ok().flatten();
        let reach = |doc: &BaseDocument| -> f32 {
            let Some(card) = card.and_then(|c| doc.get_node(c)) else {
                return 0.0;
            };
            card.children
                .iter()
                .map(|c| extent(doc, *c, f64::INFINITY))
                .fold(0.0, f64::max) as f32
        };
        // A table or an image wider than text's measure widens the page,
        // up to the body's width, before anything is scaled.
        if source == Source::TextMail && css_width < width {
            let natural = reach(&html);
            if natural > css_width + 0.5 {
                css_width = (natural + TEXT_MARGIN).min(width);
                html.set_viewport(viewport(css_width, scale, theme));
                settle(&mut html);
            }
        }
        if source != Source::Generated && css_width >= width {
            let natural = reach(&html);
            if natural > width + 0.5 {
                zoom = (width / natural).max(MIN_ZOOM);
                css_width = width / zoom;
                html.set_viewport(viewport(css_width, scale * zoom, theme));
                settle(&mut html);
                let wider = reach(&html).min(MAX_CSS_WIDTH);
                if wider > css_width + 0.5 {
                    css_width = wider;
                    html.set_viewport(viewport(css_width, scale * zoom, theme));
                    settle(&mut html);
                }
            }
        }
        let css_height = html
            .try_root_element()
            .map(|r| r.final_layout().size.height)
            .unwrap_or(0.0)
            .max(1.0);
        let tree_id = accesskit::TreeId(accesskit::Uuid::from_u64_pair(OWL_READER, id));
        let numbering = match source {
            Source::Mail | Source::TextMail => Numbering::Seen,
            Source::Generated => Numbering::Marked,
        };
        let inspection = inspect(&html, numbering, zoom, tree_id);
        let text_boxes = inspection
            .text_roots
            .iter()
            .filter_map(|&id| {
                let r = html.get_client_bounding_rect(id)?;
                Some((id, Rect::new(r.x, r.y, r.x + r.width, r.y + r.height)))
            })
            .collect();
        let doc = Doc {
            id,
            html,
            scale,
            zoom,
            width: (css_width * zoom).ceil(),
            height: (css_height * zoom).ceil(),
            background,
            link_of: inspection.link_of.clone(),
            anchors: inspection.anchors.clone(),
            focus: None,
            hover: None,
            pointer: Pointer::Up,
            selected: None,
            text_boxes,
            sent: BTreeSet::new(),
        };
        (doc, inspection)
    }

    pub fn size(&self) -> (f32, f32) {
        (self.width, self.height)
    }

    pub fn zoom(&self) -> f32 {
        self.zoom
    }

    fn tiles(&self) -> u32 {
        (self.height / TILE_HEIGHT as f32).ceil().max(1.0) as u32
    }

    /// The tiles covering `y..y + height`.
    pub fn paint(&mut self, y: f32, height: f32) -> Vec<protocol::Tile> {
        let first = (y.max(0.0) / TILE_HEIGHT as f32).floor() as u32;
        let last = ((y + height).max(0.0) / TILE_HEIGHT as f32).ceil() as u32;
        (first..last.min(self.tiles()))
            .map(|i| self.tile(i))
            .collect()
    }

    fn tile(&mut self, index: u32) -> protocol::Tile {
        let top = (index * TILE_HEIGHT) as f32;
        let h = (self.height - top).min(TILE_HEIGHT as f32).max(1.0);
        let (w_dev, h_dev) = (
            (self.width * self.scale).ceil() as u32,
            (h * self.scale).ceil() as u32,
        );
        let dpr = f64::from(self.scale * self.zoom);
        let css_top = f64::from(top / self.zoom);
        let ring: Vec<Rect> = self
            .focus
            .and_then(|f| self.anchors.get(f))
            .map(|anchors| {
                anchors
                    .iter()
                    .flat_map(|a| self.html.node_client_rects(*a))
                    .map(|r| {
                        Rect::new(r.x, r.y - css_top, r.x + r.width, r.y + r.height - css_top)
                            .scale_from_origin(dpr)
                            .inflate(2.0 * f64::from(self.scale), 2.0 * f64::from(self.scale))
                    })
                    .collect()
            })
            .unwrap_or_default();
        let background = self.background;
        let scale = self.scale;
        let doc: &mut BaseDocument = &mut self.html;
        doc.set_viewport_scroll(Point { x: 0.0, y: css_top });
        let rgba = render_to_buffer::<VelloCpuImageRenderer, _>(
            |scene| {
                scene.fill(
                    Fill::NonZero,
                    Affine::IDENTITY,
                    background,
                    None,
                    &Rect::new(0.0, 0.0, f64::from(w_dev), f64::from(h_dev)),
                    AntiAliasing::Enabled,
                );
                paint_scene(scene, doc, dpr, w_dev, h_dev, 0, 0);
                let stroke = Stroke::new(2.0 * f64::from(scale));
                for r in &ring {
                    scene.stroke(
                        &stroke,
                        Affine::IDENTITY,
                        FOCUS,
                        None,
                        r,
                        AntiAliasing::Enabled,
                    );
                }
            },
            w_dev,
            h_dev,
        );
        doc.set_viewport_scroll(Point { x: 0.0, y: 0.0 });
        self.sent.insert(index);
        protocol::Tile {
            doc: self.id,
            y: index * TILE_HEIGHT,
            w: w_dev,
            h: h_dev,
            rgba,
        }
    }

    /// Paints again the tiles the window holds that `range` touches.
    fn repaint(&mut self, range: Option<(f32, f32)>) -> Vec<protocol::Tile> {
        let Some((y0, y1)) = range else {
            return Vec::new();
        };
        let tile = TILE_HEIGHT as f32;
        let touched: Vec<u32> = self
            .sent
            .iter()
            .copied()
            .filter(|i| {
                let top = *i as f32 * tile;
                top < y1 && top + tile > y0
            })
            .collect();
        touched.into_iter().map(|i| self.tile(i)).collect()
    }

    /// The link under a point, in logical pixels.
    fn link_at(&self, x: f32, y: f32) -> Option<usize> {
        let hit = self.html.hit(x / self.zoom, y / self.zoom)?;
        let mut id = Some(hit.node_id);
        while let Some(node) = id.and_then(|i| self.html.get_node(i)) {
            if let Some(link) = self.link_of.get(&node.id) {
                return Some(*link);
            }
            id = node.parent;
        }
        None
    }

    /// The vertical extent of the selection, logical pixels.
    fn selection_extent(&self) -> Option<(f32, f32)> {
        let mut extent: Option<(f32, f32)> = None;
        for (node, _, _) in self.html.get_text_selection_ranges() {
            if let Some(r) = self.html.get_client_bounding_rect(node) {
                let (y0, y1) = (r.y as f32 * self.zoom, (r.y + r.height) as f32 * self.zoom);
                extent = Some(extent.map_or((y0, y1), |(a, b)| (a.min(y0), b.max(y1))));
            }
        }
        extent
    }

    fn union(a: Option<(f32, f32)>, b: Option<(f32, f32)>) -> Option<(f32, f32)> {
        match (a, b) {
            (Some((a0, a1)), Some((b0, b1))) => Some((a0.min(b0), a1.max(b1))),
            (a, None) => a,
            (None, b) => b,
        }
    }

    /// The place in the text under a point, in logical pixels; off the
    /// text (a margin, a cell's padding, between paragraphs), the nearest
    /// place in the nearest box of visible text, as a browser does: a drag
    /// begun beside the words selects them.
    fn text_at(&self, x: f32, y: f32) -> Option<(NodeId, usize)> {
        let (x, y) = (x / self.zoom, y / self.zoom);
        if let Some(found) = self.html.find_text_position(x, y) {
            return Some(found);
        }
        let away = |r: &Rect| {
            let (px, py) = (f64::from(x), f64::from(y));
            let dx = (r.x0 - px).max(px - r.x1).max(0.0);
            let dy = (r.y0 - py).max(py - r.y1).max(0.0);
            dx * dx + dy * dy
        };
        let (id, r) = self
            .text_boxes
            .iter()
            .min_by(|a, b| away(&a.1).total_cmp(&away(&b.1)))?;
        let node = self.html.get_node(*id)?;
        // Lines are measured from the content box.
        let layout = node.final_layout();
        let left = r.x0 as f32 + layout.border.left + layout.padding.left;
        let top = r.y0 as f32 + layout.border.top + layout.padding.top;
        let offset = node.text_offset_at_point(x - left, y - top)?;
        Some((*id, offset))
    }

    /// Selects from the press to the pointer, and repaints what changed.
    fn select(&mut self, from: (f32, f32), to: (f32, f32)) -> Vec<protocol::Tile> {
        let anchor = self.text_at(from.0, from.1);
        let focus = self.text_at(to.0, to.1);
        if let (Some((an, ao)), Some((fnode, fo))) = (anchor, focus) {
            self.html.set_text_selection(an, ao, fnode, fo);
        }
        let now = self.selection_extent();
        let changed = Self::union(self.selected, now);
        self.selected = now;
        self.repaint(changed)
    }

    fn clear_selection(&mut self) -> Vec<protocol::Tile> {
        if !self.html.has_text_selection() {
            return Vec::new();
        }
        self.html.clear_text_selection();
        let was = self.selected.take();
        self.repaint(was)
    }

    /// A pointer event: the hover's link when it changes, a drag's tiles,
    /// and its text at the end.
    pub fn pointer(&mut self, x: f32, y: f32, kind: protocol::PointerKind) -> Vec<protocol::Event> {
        use protocol::PointerKind as Kind;
        let mut events = Vec::new();
        let link = match kind {
            Kind::Leave => None,
            _ => self.link_at(x, y),
        };
        if link != self.hover {
            self.hover = link;
            events.push(protocol::Event::Hover {
                doc: self.id,
                link,
                rect: None,
            });
        }
        let tiles = match (kind, self.pointer) {
            (Kind::Down, _) => {
                self.pointer = Pointer::Pressed { x, y };
                self.clear_selection()
            }
            (Kind::Move, Pointer::Pressed { x: px, y: py })
                if (x - px).abs() + (y - py).abs() >= DRAG_SLOP =>
            {
                self.pointer = Pointer::Dragging { x: px, y: py };
                self.select((px, py), (x, y))
            }
            (Kind::Move, Pointer::Dragging { x: px, y: py }) => self.select((px, py), (x, y)),
            (Kind::Up, Pointer::Dragging { x: px, y: py }) => {
                let tiles = self.select((px, py), (x, y));
                self.pointer = Pointer::Up;
                events.extend(tiles.into_iter().map(protocol::Event::Tile));
                events.push(protocol::Event::Selection {
                    doc: self.id,
                    text: self.html.get_selected_text().unwrap_or_default(),
                });
                return events;
            }
            (Kind::Up | Kind::Leave, _) => {
                self.pointer = Pointer::Up;
                Vec::new()
            }
            (Kind::Move, _) => Vec::new(),
        };
        events.extend(tiles.into_iter().map(protocol::Event::Tile));
        events
    }

    /// Focuses link `index` from the keyboard: its ring, and its box.
    pub fn focus_link(&mut self, index: usize) -> Option<Vec<protocol::Event>> {
        let rect = self.link_box(index)?;
        // The ring's room around the box, to repaint.
        let ring = |r: protocol::Rect| (r.y - 4.0, r.y + r.h + 4.0);
        let old = self.focus.and_then(|f| self.link_box(f)).map(ring);
        self.focus = Some(index);
        let mut events: Vec<protocol::Event> = self
            .repaint(Self::union(old, Some(ring(rect))))
            .into_iter()
            .map(protocol::Event::Tile)
            .collect();
        events.push(protocol::Event::Hover {
            doc: self.id,
            link: Some(index),
            rect: Some(rect),
        });
        Some(events)
    }

    /// The box around link `index`'s fragments, logical pixels.
    fn link_box(&self, index: usize) -> Option<protocol::Rect> {
        let bounds = self
            .anchors
            .get(index)?
            .iter()
            .flat_map(|a| self.html.node_client_rects(*a))
            .reduce(blitz_dom::BoundingRect::union)?;
        let z = self.zoom;
        Some(protocol::Rect {
            x: bounds.x as f32 * z,
            y: bounds.y as f32 * z,
            w: bounds.width as f32 * z,
            h: bounds.height as f32 * z,
        })
    }
}

/// The focus ring's colour.
const FOCUS: Color = Color::from_rgb8(0x2f, 0x5b, 0xd3);

/// Our trees' namespace (`owl`), each mail's tree id under it.
const OWL_READER: u64 = 0x6f77_6c00_7265_6164;
