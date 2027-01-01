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

use super::breaks;
use super::inspect::{Inspection, Numbering, inspect};
use super::marks::{self, Finding};
use super::quirks::{self, Mode};
use super::select::{self, Place, Span, Unit};
use super::{fold, normal, tables};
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
    // A placeholder's mark (`clean::REMOTE_MARK`) is not its data.
    let url = url.split_once('#').map_or(url, |(url, _)| url);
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
    /// Pressed once: a drag begins past the slop.
    Pressed {
        x: f32,
        y: f32,
    },
    /// Selecting by `unit` from what the press selected: a drag, a double
    /// or triple click, a Shift+click.
    Selecting {
        unit: Unit,
        anchor: Span,
    },
}

/// Where a point falls in the text: the box holding the lines, the point
/// in its content box (CSS pixels), the place between characters nearest.
struct Spot {
    root: NodeId,
    x: f32,
    y: f32,
    caret: usize,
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
    /// What the last press selected, and by what unit: where Shift+click
    /// grows the selection from.
    anchor: Option<(Unit, Span)>,
    /// The selection's vertical extent, logical pixels.
    selected: Option<(f32, f32)>,
    /// The boxes holding visible text and their border boxes, CSS pixels.
    text_boxes: Vec<(NodeId, Rect)>,
    /// The tiles the window was sent, by index.
    sent: BTreeSet<u32>,
    /// The line the quoted history folds to.
    fold: Option<Fold>,
    /// The elements whose own text is hidden.
    hidden_in: std::collections::HashSet<NodeId>,
    /// The page's colour scheme: the find's marks are drawn for it.
    paper: Theme,
    /// The find in the open mail: what it found, and the current place.
    finding: Option<Finding>,
    /// What its layout's passes cost (#229).
    #[cfg_attr(not(test), expect(dead_code, reason = "the tests count them"))]
    relayouts: Relayouts,
}

struct Fold {
    line: NodeId,
    open: bool,
    /// The remote images only a folded history has, by their places in
    /// the cleaning's list.
    hidden: Vec<usize>,
    /// The links before it.
    after: usize,
    /// Its lines while folded.
    text: String,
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

/// The layouts the passes cost on top of each round's own (#229): all of
/// them, as Blitz counts them (whoever ran them), and the whole ones
/// among them.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct Relayouts {
    pub all: u32,
    pub whole: u32,
}

impl std::ops::AddAssign for Relayouts {
    fn add_assign(&mut self, other: Relayouts) {
        self.all += other.all;
        self.whole += other.whole;
    }
}

/// Styles, then lays out, until nothing changes (images decoded from
/// `data:` URLs lay out again). What Blitz would lose of a table is put
/// back in each round (`tables`), at each width: `@media` rules change
/// with it. A `normal` line gets a browser's height at each scale
/// (`normal`).
///
/// A whole layout of a 300 KB newsletter costs about as much as its
/// styles and first layout together. What the computed styles alone
/// decide (a table part's display, a `<br>` off its baseline, the quirk's
/// line heights) is given between the round's styles and its layout,
/// where it costs no layout of its own. Only what is measured on the
/// laid-out page (a cell's widest word, a face's line height) lays it out
/// again.
pub(super) fn settle(doc: &mut BaseDocument, mode: Mode) -> Relayouts {
    let card = doc.query_selector(".hm").ok().flatten();
    let layouts = doc.tree().geometry_generation();
    let (mut rounds, mut whole_ones) = (0, 0);
    for _ in 0..4 {
        rounds += 1;
        style(doc);
        let mut changed = tables::give(doc, tables::parts(doc));
        changed |= breaks::hold(doc);
        if let Some(card) = card.filter(|_| mode != Mode::Standards) {
            // The quirk reads the parts' table displays and the holders.
            if changed {
                style(doc);
            }
            changed |= tables::give(doc, quirks::line_heights(doc, card));
        }
        if changed {
            whole(doc);
        } else {
            doc.resolve(0.0);
        }
        // Widths are measured on the parts laid out as tables.
        if tables::give(doc, tables::widths(doc)) {
            whole(doc);
            whole_ones += 1;
        }
        normal::settle(doc);
        if !doc.has_changes() {
            break;
        }
    }
    Relayouts {
        all: (doc.tree().geometry_generation() - layouts) as u32 - rounds,
        whole: whole_ones,
    }
}

/// Computes the document's styles without laying it out, as `resolve`
/// first does: a new viewport first (`@media` rules change with it).
fn style(doc: &mut BaseDocument) {
    if doc.root_node().first_element_child().is_none() {
        return;
    }
    doc.handle_messages();
    if doc.has_pending_critical_resources() {
        return;
    }
    doc.stylist_device();
    doc.resolve_stylist(0.0);
}

/// Lays the document out whole: Blitz's incremental layout keeps a
/// table's parts as it first found them.
fn whole(doc: &mut BaseDocument) {
    let incremental = doc.incremental_layout();
    doc.set_incremental_layout(false);
    doc.resolve(0.0);
    doc.set_incremental_layout(incremental);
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

/// A page to lay out: its HTML, whose it is, and the mode its mail was
/// written for (ours are in the standards mode).
pub struct Page<'a> {
    pub html: &'a str,
    pub source: Source,
    pub mode: Mode,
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
    /// What its layout's passes cost.
    #[cfg(test)]
    pub fn relayouts(&self) -> Relayouts {
        self.relayouts
    }

    /// Lays `page` out in `pane`, its colour scheme `theme`, on
    /// `background`.
    pub fn new(
        id: u64,
        page: Page,
        pane: &Pane,
        theme: Theme,
        background: Color,
        history: Option<&protocol::History>,
    ) -> (Doc, Inspection) {
        let Page {
            html: page,
            source,
            mode,
        } = page;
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
        // The history folds before anything is laid out: the page's size
        // is the folded one's.
        let folded = history.and_then(|h| fold::fold(&mut html, h, theme));
        let mut relayouts = settle(&mut html, mode);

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
                relayouts += settle(&mut html, mode);
            }
        }
        if source != Source::Generated && css_width >= width {
            let natural = reach(&html);
            if natural > width + 0.5 {
                zoom = (width / natural).max(MIN_ZOOM);
                css_width = width / zoom;
                html.set_viewport(viewport(css_width, scale * zoom, theme));
                relayouts += settle(&mut html, mode);
                let wider = reach(&html).min(MAX_CSS_WIDTH);
                if wider > css_width + 0.5 {
                    css_width = wider;
                    html.set_viewport(viewport(css_width, scale * zoom, theme));
                    relayouts += settle(&mut html, mode);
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
        let inspection = inspect(&html, numbering, zoom, tree_id, folded.as_ref());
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
            anchor: None,
            selected: None,
            text_boxes,
            sent: BTreeSet::new(),
            fold: folded.map(|f| Fold {
                line: f.line,
                open: f.open,
                hidden: f.hidden,
                after: inspection.fold_after,
                text: f.text,
            }),
            hidden_in: inspection.hidden_in.clone(),
            paper: theme,
            finding: None,
            relayouts,
        };
        (doc, inspection)
    }

    /// The fold's line as the window gets it: a stop after the `links`
    /// links, hovered and focused as one.
    pub fn fold_line(&mut self, links: usize) -> Option<protocol::FoldLine> {
        let fold = self.fold.as_ref()?;
        self.anchors.resize(links, Vec::new());
        self.anchors.push(vec![fold.line]);
        self.link_of.insert(fold.line, links);
        let (open, after) = (fold.open, fold.after.min(links));
        Some(protocol::FoldLine {
            stop: links,
            after,
            open,
            rect: self.link_box(links)?,
        })
    }

    /// The cleaning's `remote` images but those of a folded history: not
    /// fetched until it unfolds (smoothness.md, section 6.3).
    pub fn unfolded(&self, remote: Vec<String>) -> Vec<String> {
        let Some(fold) = self.fold.as_ref().filter(|f| !f.hidden.is_empty()) else {
            return remote;
        };
        remote
            .into_iter()
            .enumerate()
            .filter(|(n, _)| !fold.hidden.contains(n))
            .map(|(_, url)| url)
            .collect()
    }

    pub fn size(&self) -> (f32, f32) {
        (self.width, self.height)
    }

    pub fn zoom(&self) -> f32 {
        self.zoom
    }

    /// What a print's page may not cut through (gmail-misses.md section
    /// 4.3): each line of text and each image, top and bottom, logical
    /// pixels.
    pub fn keep_whole(&self) -> Vec<(f32, f32)> {
        let zoom = f64::from(self.zoom);
        let mut whole = Vec::new();
        for (root, border_box) in &self.text_boxes {
            let Some((layout, _, y, _)) = marks::lines(&self.html, *root, *border_box) else {
                continue;
            };
            let scale = f64::from(layout.scale());
            for line in layout.lines() {
                let m = line.metrics();
                let top = y + f64::from(m.block_min_coord) / scale;
                let bottom = y + f64::from(m.block_max_coord) / scale;
                whole.push(((top * zoom) as f32, (bottom * zoom) as f32));
            }
        }
        for image in self.html.query_selector_all("img").unwrap_or_default() {
            if let Some(r) = self.html.get_client_bounding_rect(image) {
                whole.push(((r.y * zoom) as f32, ((r.y + r.height) * zoom) as f32));
            }
        }
        whole
    }

    /// The paint commands of `y..y + height`, logical pixels, the page's
    /// top at `y`: what a print draws as vectors.
    pub fn record(&mut self, y: f32, height: f32) -> anyrender::Scene {
        let dpr = f64::from(self.scale * self.zoom);
        let css_top = f64::from(y / self.zoom);
        let (w_dev, h_dev) = (
            (self.width * self.scale).ceil() as u32,
            (height * self.scale).ceil().max(1.0) as u32,
        );
        let mut scene = anyrender::Scene::new();
        let doc: &mut BaseDocument = &mut self.html;
        doc.set_viewport_scroll(Point { x: 0.0, y: css_top });
        paint_scene(&mut scene, doc, dpr, w_dev, h_dev, 0, 0);
        doc.set_viewport_scroll(Point { x: 0.0, y: 0.0 });
        scene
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
        let (finding, paper, roots) = (self.finding.as_ref(), self.paper, &self.text_boxes);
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
                if let Some(finding) = finding {
                    let at = marks::TileAt {
                        css_top,
                        dpr,
                        height: f64::from(h_dev),
                    };
                    marks::paint(scene, doc, roots, finding, paper, &at);
                }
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

    /// Where a point falls in the text, in logical pixels; off the text (a
    /// margin, a cell's padding, between paragraphs), the nearest place in
    /// the nearest box of visible text, as a browser does: a drag begun
    /// beside the words selects them.
    fn spot(&self, x: f32, y: f32) -> Option<Spot> {
        let (x, y) = (x / self.zoom, y / self.zoom);
        // As Blitz's `find_text_position`, the point kept.
        if let Some(hit) = self.html.hit(x, y)
            && let Some(root) = self
                .html
                .get_node(hit.node_id)
                .and_then(|n| n.inline_root_ancestor())
            && let Some(caret) = root.text_offset_at_point(hit.x, hit.y)
        {
            return Some(Spot {
                root: root.id,
                x: hit.x,
                y: hit.y,
                caret,
            });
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
        let (x, y) = (x - left, y - top);
        let caret = node.text_offset_at_point(x, y)?;
        Some(Spot {
            root: *id,
            x,
            y,
            caret,
        })
    }

    /// The text of a box holding lines.
    fn text_of(&self, root: NodeId) -> Option<&str> {
        let data = self.html.get_node(root)?.element_data()?;
        Some(data.inline_layout_data.as_ref()?.text.as_str())
    }

    /// The first byte of the character under a spot: a double click on a
    /// word's last letter takes that word, whichever half of it is hit.
    fn under(&self, spot: &Spot) -> Option<usize> {
        let data = self.html.get_node(spot.root)?.element_data()?;
        let lines = data.inline_layout_data.as_ref()?;
        let scale = lines.layout.scale();
        let y = spot.y - lines.block_offset;
        let (cluster, _) = parley::Cluster::from_point(&lines.layout, spot.x * scale, y * scale)?;
        Some(cluster.text_range().start)
    }

    /// What a press at a point selects by `unit`: the place; the word
    /// under it, else the place (punctuation alone is no word); the
    /// block's whole text.
    fn span_at(&self, unit: Unit, x: f32, y: f32) -> Option<Span> {
        let spot = self.spot(x, y)?;
        let place = Span::at((spot.root, spot.caret));
        Some(match unit {
            Unit::Place => place,
            Unit::Word => {
                let text = self.text_of(spot.root)?;
                self.under(&spot)
                    .and_then(|at| select::word(text, at))
                    .map_or(place, |w| Span {
                        start: (spot.root, w.start),
                        end: (spot.root, w.end),
                    })
            }
            Unit::Block => Span {
                start: (spot.root, 0),
                end: (spot.root, self.text_of(spot.root)?.len()),
            },
        })
    }

    /// Whether place `a` comes before place `b`, in reading order.
    fn before(&self, a: Place, b: Place) -> bool {
        if a.0 == b.0 {
            return a.1 < b.1;
        }
        let order = |id: NodeId| self.text_boxes.iter().position(|(n, _)| *n == id);
        match (order(a.0), order(b.0)) {
            (Some(i), Some(j)) => i < j,
            _ => a.0 < b.0,
        }
    }

    /// Selects from `from` to `to`, and repaints what changed.
    fn show(&mut self, from: Place, to: Place) -> Vec<protocol::Tile> {
        self.html.set_text_selection(from.0, from.1, to.0, to.1);
        let now = self.selection_extent();
        let changed = Self::union(self.selected, now);
        self.selected = now;
        self.repaint(changed)
    }

    /// Grows what `anchor` selected, by `unit`, to the pointer.
    fn grow(&mut self, unit: Unit, anchor: Span, x: f32, y: f32) -> Vec<protocol::Tile> {
        let Some(here) = self.span_at(unit, x, y) else {
            return Vec::new();
        };
        let (from, to) = Span::grown(anchor, here, |a, b| self.before(a, b));
        self.show(from, to)
    }

    fn clear_selection(&mut self) -> Vec<protocol::Tile> {
        if !self.html.has_text_selection() {
            return Vec::new();
        }
        self.html.clear_text_selection();
        let was = self.selected.take();
        self.repaint(was)
    }

    fn selection_event(&self) -> protocol::Event {
        protocol::Event::Selection {
            doc: self.id,
            text: self.html.get_selected_text().unwrap_or_default(),
        }
    }

    /// A press: one click clears the selection (said, when there was one)
    /// and a drag may follow; two select the word, three the block. Shift
    /// grows what is selected to here, by the last press's unit.
    fn press(&mut self, x: f32, y: f32, clicks: u8, extend: bool) -> Vec<protocol::Event> {
        let tile = |tiles: Vec<protocol::Tile>| tiles.into_iter().map(protocol::Event::Tile);
        if extend && let Some((unit, anchor)) = self.anchor {
            self.pointer = Pointer::Selecting { unit, anchor };
            return tile(self.grow(unit, anchor, x, y)).collect();
        }
        let unit = Unit::of_clicks(clicks);
        let span = self.span_at(unit, x, y);
        self.anchor = span.map(|s| (unit, s));
        match (unit, span) {
            (Unit::Word | Unit::Block, Some(anchor)) => {
                self.pointer = Pointer::Selecting { unit, anchor };
                tile(self.show(anchor.start, anchor.end)).collect()
            }
            _ => {
                self.pointer = Pointer::Pressed { x, y };
                let had = self.html.has_text_selection();
                let mut events: Vec<protocol::Event> = tile(self.clear_selection()).collect();
                // The window forgets it too: Ctrl+C copies nothing stale.
                if had {
                    events.push(self.selection_event());
                }
                events
            }
        }
    }

    /// A pointer event: the hover's link when it changes, a selection's
    /// tiles, and its text when the button is released.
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
            (Kind::Down { clicks, extend }, _) => {
                events.extend(self.press(x, y, clicks, extend));
                return events;
            }
            (Kind::Move, Pointer::Pressed { x: px, y: py })
                if (x - px).abs() + (y - py).abs() >= DRAG_SLOP =>
            {
                match self.anchor {
                    Some((unit, anchor)) => {
                        self.pointer = Pointer::Selecting { unit, anchor };
                        self.grow(unit, anchor, x, y)
                    }
                    None => Vec::new(),
                }
            }
            (Kind::Move, Pointer::Selecting { unit, anchor }) => self.grow(unit, anchor, x, y),
            (Kind::Up, Pointer::Selecting { unit, anchor }) => {
                let tiles = self.grow(unit, anchor, x, y);
                self.pointer = Pointer::Up;
                events.extend(tiles.into_iter().map(protocol::Event::Tile));
                events.push(self.selection_event());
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

    /// Find in the open mail: every place `text` is marked, the
    /// `current`th stronger; what changed painted again. The same text
    /// again only moves the current mark.
    pub fn find_in(
        &mut self,
        generation: u64,
        text: &str,
        current: Option<usize>,
    ) -> Vec<protocol::Event> {
        let needle = crate::find::needle(text);
        let extent = |f: &Finding, only: Option<Option<usize>>| {
            f.hits
                .iter()
                .enumerate()
                .filter(|(n, _)| only.is_none_or(|c| c == Some(*n)))
                .filter_map(|(_, h)| h.extent())
                .reduce(|(a0, a1), (b0, b1)| (a0.min(b0), a1.max(b1)))
        };
        let same = self.finding.as_ref().is_some_and(|f| f.text == text);
        let changed = if same {
            let Some(f) = self.finding.as_mut() else {
                return Vec::new();
            };
            let old = extent(f, Some(f.current));
            f.current = current.filter(|c| *c < f.hits.len());
            Self::union(old, extent(f, Some(f.current)))
        } else {
            let old = self.finding.as_ref().and_then(|f| extent(f, None));
            self.finding = needle.as_ref().map(|needle| {
                let hits = marks::hits(
                    &self.html,
                    &self.text_boxes,
                    &self.hidden_in,
                    self.fold.as_ref().map(|f| f.line),
                    needle,
                );
                Finding {
                    text: text.to_owned(),
                    current: current.filter(|c| *c < hits.len()),
                    hits,
                }
            });
            Self::union(old, self.finding.as_ref().and_then(|f| extent(f, None)))
        };
        let z = self.zoom;
        let mut events: Vec<protocol::Event> = self
            .repaint(changed.map(|(a, b)| (a * z, b * z)))
            .into_iter()
            .map(protocol::Event::Tile)
            .collect();
        let finding = self.finding.as_ref();
        let current = finding
            .and_then(|f| f.hits.get(f.current?))
            .and_then(marks::Hit::bounds)
            .map(|b| protocol::Rect {
                x: b.x0 as f32 * z,
                y: b.y0 as f32 * z,
                w: b.width() as f32 * z,
                h: b.height() as f32 * z,
            });
        let folded = match (&needle, &self.fold) {
            (Some(needle), Some(fold)) => !fold.open && crate::find::holds(&fold.text, needle),
            _ => false,
        };
        events.push(protocol::Event::Found {
            doc: self.id,
            generation,
            count: finding.map_or(0, |f| f.hits.len()),
            current,
            folded,
        });
        events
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
